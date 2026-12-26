//! Linux/macOS/Android native signal capture.
//!
//! The handlers stay async-signal-safe: they write fixed-size data to
//! pre-opened file descriptors with `libc::write`/`libc::pwrite`, never
//! format/allocate, take no locks and never call the logger. A minidump
//! template is built and written at startup; the handler only patches the
//! exception stream, thread id and register context, then renames it to
//! `minidump.dmp`. The handled signals are blocked while the handler runs, so
//! another fatal signal on the same thread stays pending instead of re-entering
//! it; a re-entrant signal from another thread waits for process termination
//! instead of corrupting the report.

#[cfg(any(target_os = "linux", target_os = "android"))]
use std::collections::BTreeMap;
#[cfg(target_os = "macos")]
use std::ffi::CStr;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(any(target_os = "linux", target_os = "android"))]
use crate::util::crash::minidump::memory_descriptor;
use crate::util::crash::minidump::{
    Architecture, Arm64Registers, DumpModule, X64Registers, arm64_context, build_template,
    exception_stream, x64_context,
};

static SIGNAL_FD: AtomicI32 = AtomicI32::new(-1);
static REPORT_FD: AtomicI32 = AtomicI32::new(-1);
static DUMP_FD: AtomicI32 = AtomicI32::new(-1);
/// `/proc/self/mem`, opened at install time so the signal handler can snapshot
/// stack pages with `pread` without faulting on a guard page.
#[cfg(any(target_os = "linux", target_os = "android"))]
static MEM_FD: AtomicI32 = AtomicI32::new(-1);
static HANDLER_ACTIVE: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "linux")]
static IMAGE_BIAS: AtomicUsize = AtomicUsize::new(0);

/// Everything the signal handler needs to finish the pre-built dump. The
/// template file is kept open on `DUMP_FD`; the C strings and layout offsets
/// never change after install.
struct DumpHandles {
    tmp_path: PathBuf,
    tmp_c: Vec<u8>,
    final_c: Vec<u8>,
    exception_rva: u32,
    thread_entry_rva: u32,
    context_rva: u32,
    context_size: u32,
    architecture: Architecture,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    memory_descriptor_rva: u32,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    memory_data_rva: u32,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    memory_data_size: u32,
}

static DUMP_LAYOUT: OnceLock<DumpHandles> = OnceLock::new();

#[cfg(target_os = "linux")]
unsafe extern "C" fn main_image_bias(
    info: *mut libc::dl_phdr_info,
    _size: libc::size_t,
    data: *mut libc::c_void,
) -> libc::c_int {
    if info.is_null() || data.is_null() {
        return 0;
    }
    let info = unsafe { &*info };
    // The main program is the first loaded object and has an empty name.
    if info.dlpi_name.is_null() || unsafe { *info.dlpi_name } == 0 {
        unsafe { *data.cast::<usize>() = info.dlpi_addr as usize };
        return 1;
    }
    0
}

#[cfg(target_os = "linux")]
fn image_bias() -> usize {
    let mut bias: usize = 0;
    unsafe {
        libc::dl_iterate_phdr(Some(main_image_bias), (&mut bias as *mut usize).cast());
    }
    bias
}

const ALT_STACK_BYTES: usize = 64 * 1024;
const MAX_DUMP_MODULES: usize = 512;
const MAX_MAPS_BYTES: u64 = 4 * 1024 * 1024;

#[repr(align(16))]
struct AltStack([u8; ALT_STACK_BYTES]);

// The signal stack must live for the whole process.
static mut ALT_STACK: AltStack = AltStack([0; ALT_STACK_BYTES]);

pub fn current_tid() -> u64 {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        return unsafe { libc::syscall(libc::SYS_gettid) as u64 };
    }
    #[cfg(target_os = "macos")]
    {
        // `pthread_self` is a pointer on macOS, not the kernel thread id.
        // `pthread_threadid_np` reads the id cached in the pthread structure
        // without allocating or taking locks, so it is safe in a signal handler.
        let mut tid = 0u64;
        if unsafe { libc::pthread_threadid_np(0, &mut tid) } == 0 && tid != 0 {
            return tid;
        }
        return unsafe { libc::pthread_self() as u64 };
    }
    #[allow(unreachable_code)]
    unsafe {
        libc::getpid() as u64
    }
}

fn push_bytes(buffer: &mut [u8; 512], len: &mut usize, bytes: &[u8]) {
    let remaining = buffer.len().saturating_sub(*len);
    let count = bytes.len().min(remaining);
    buffer[*len..*len + count].copy_from_slice(&bytes[..count]);
    *len += count;
}

fn push_u64(buffer: &mut [u8; 512], len: &mut usize, mut value: u64) {
    let mut digits = [0u8; 20];
    let mut count = 0;
    loop {
        digits[count] = b'0' + (value % 10) as u8;
        count += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    while count > 0 {
        count -= 1;
        push_bytes(buffer, len, &digits[count..count + 1]);
    }
}

fn push_i64(buffer: &mut [u8; 512], len: &mut usize, value: i64) {
    if value < 0 {
        push_bytes(buffer, len, b"-");
        push_u64(buffer, len, value.unsigned_abs());
    } else {
        push_u64(buffer, len, value as u64);
    }
}

fn push_hex(buffer: &mut [u8; 512], len: &mut usize, value: u64) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    push_bytes(buffer, len, b"0x");
    let mut started = false;
    for shift in (0..16).rev() {
        let nibble = ((value >> (shift * 4)) & 0xf) as usize;
        if nibble != 0 || started || shift == 0 {
            started = true;
            push_bytes(buffer, len, &HEX[nibble..nibble + 1]);
        }
    }
}

/// Registers captured from the signal's `ucontext_t`, in the same shape the
/// minidump writer stores.
#[allow(dead_code)]
enum CapturedRegisters {
    X64(X64Registers),
    Arm64(Arm64Registers),
}

impl CapturedRegisters {
    fn pc(&self) -> u64 {
        match self {
            Self::X64(registers) => registers.rip,
            Self::Arm64(registers) => registers.pc,
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn sp(&self) -> u64 {
        match self {
            Self::X64(registers) => registers.rsp,
            Self::Arm64(registers) => registers.sp,
        }
    }
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "android")
))]
unsafe fn capture_registers(context: *mut libc::c_void) -> Option<CapturedRegisters> {
    if context.is_null() {
        return None;
    }
    let context = unsafe { &*(context as *const libc::ucontext_t) };
    let gregs = &context.uc_mcontext.gregs;
    macro_rules! greg {
        ($name:ident) => {
            gregs.get(libc::$name as usize).copied().unwrap_or(0) as u64
        };
    }
    Some(CapturedRegisters::X64(X64Registers {
        rax: greg!(REG_RAX),
        rbx: greg!(REG_RBX),
        rcx: greg!(REG_RCX),
        rdx: greg!(REG_RDX),
        rsi: greg!(REG_RSI),
        rdi: greg!(REG_RDI),
        rbp: greg!(REG_RBP),
        rsp: greg!(REG_RSP),
        r8: greg!(REG_R8),
        r9: greg!(REG_R9),
        r10: greg!(REG_R10),
        r11: greg!(REG_R11),
        r12: greg!(REG_R12),
        r13: greg!(REG_R13),
        r14: greg!(REG_R14),
        r15: greg!(REG_R15),
        rip: greg!(REG_RIP),
        eflags: greg!(REG_EFL),
        cs: (greg!(REG_CSGSFS) & 0xffff) as u16,
    }))
}

#[cfg(all(target_arch = "x86_64", target_os = "macos"))]
unsafe fn capture_registers(context: *mut libc::c_void) -> Option<CapturedRegisters> {
    if context.is_null() {
        return None;
    }
    let context = unsafe { &*(context as *const libc::ucontext_t) };
    let mcontext = context.uc_mcontext;
    if mcontext.is_null() {
        return None;
    }
    let state = unsafe { &(*mcontext).__ss };
    Some(CapturedRegisters::X64(X64Registers {
        rax: state.__rax,
        rbx: state.__rbx,
        rcx: state.__rcx,
        rdx: state.__rdx,
        rsi: state.__rsi,
        rdi: state.__rdi,
        rbp: state.__rbp,
        rsp: state.__rsp,
        r8: state.__r8,
        r9: state.__r9,
        r10: state.__r10,
        r11: state.__r11,
        r12: state.__r12,
        r13: state.__r13,
        r14: state.__r14,
        r15: state.__r15,
        rip: state.__rip,
        eflags: state.__rflags,
        cs: state.__cs as u16,
    }))
}

#[cfg(all(
    target_arch = "aarch64",
    any(target_os = "linux", target_os = "android")
))]
unsafe fn capture_registers(context: *mut libc::c_void) -> Option<CapturedRegisters> {
    if context.is_null() {
        return None;
    }
    let context = unsafe { &*(context as *const libc::ucontext_t) };
    let machine = &context.uc_mcontext;
    let mut registers = Arm64Registers::default();
    for (index, value) in registers.x.iter_mut().enumerate() {
        *value = machine.regs[index] as u64;
    }
    registers.fp = machine.regs[29] as u64;
    registers.lr = machine.regs[30] as u64;
    registers.sp = machine.sp as u64;
    registers.pc = machine.pc as u64;
    registers.pstate = machine.pstate as u64;
    Some(CapturedRegisters::Arm64(registers))
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
unsafe fn capture_registers(context: *mut libc::c_void) -> Option<CapturedRegisters> {
    if context.is_null() {
        return None;
    }
    let context = unsafe { &*(context as *const libc::ucontext_t) };
    let mcontext = context.uc_mcontext;
    if mcontext.is_null() {
        return None;
    }
    let state = unsafe { &(*mcontext).__ss };
    Some(CapturedRegisters::Arm64(Arm64Registers {
        x: state.__x,
        fp: state.__fp,
        lr: state.__lr,
        sp: state.__sp,
        pc: state.__pc,
        pstate: u64::from(state.__cpsr),
    }))
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
unsafe fn capture_registers(_context: *mut libc::c_void) -> Option<CapturedRegisters> {
    None
}

fn push_registers(registers: Option<&CapturedRegisters>, buffer: &mut [u8; 512], len: &mut usize) {
    match registers {
        Some(CapturedRegisters::X64(registers)) => {
            for (name, value) in [
                (b"rip=".as_slice(), registers.rip),
                (b" rsp=", registers.rsp),
                (b" rbp=", registers.rbp),
                (b" rax=", registers.rax),
                (b" rdi=", registers.rdi),
                (b" rsi=", registers.rsi),
                (b" rdx=", registers.rdx),
            ] {
                push_bytes(buffer, len, name);
                push_hex(buffer, len, value);
            }
        }
        Some(CapturedRegisters::Arm64(registers)) => {
            for (name, value) in [
                (b"pc=".as_slice(), registers.pc),
                (b" sp=", registers.sp),
                (b" lr=", registers.lr),
                (b" fp=", registers.fp),
            ] {
                push_bytes(buffer, len, name);
                push_hex(buffer, len, value);
            }
        }
        None => {}
    }
}

fn current_architecture() -> Architecture {
    #[cfg(target_arch = "x86_64")]
    {
        Architecture::X64
    }
    #[cfg(target_arch = "aarch64")]
    {
        Architecture::Arm64
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        Architecture::Other
    }
}

fn windows_exception_code(signal: libc::c_int) -> u32 {
    match signal {
        libc::SIGSEGV => 0xC000_0005,
        libc::SIGBUS => 0xC000_0006,
        libc::SIGILL => 0xC000_001D,
        libc::SIGFPE => 0xC000_0094,
        libc::SIGABRT => 0xC000_0409,
        _ => 0xC000_0005,
    }
}

fn c_string(path: &Path) -> Vec<u8> {
    let mut bytes = path.as_os_str().as_bytes().to_vec();
    bytes.push(0);
    bytes
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn collect_modules() -> Vec<DumpModule> {
    use std::io::Read;
    let Ok(file) = std::fs::File::open("/proc/self/maps") else {
        return Vec::new();
    };
    let mut raw = Vec::new();
    if file.take(MAX_MAPS_BYTES + 1).read_to_end(&mut raw).is_err() {
        return Vec::new();
    }
    if raw.len() as u64 > MAX_MAPS_BYTES {
        raw.truncate(MAX_MAPS_BYTES as usize);
    }
    let text = String::from_utf8_lossy(&raw);
    let mut spans: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.splitn(6, ' ').collect();
        if fields.len() < 2 || !fields[1].contains('x') {
            continue;
        }
        let Some((start, end)) = fields[0].split_once('-') else {
            continue;
        };
        let (Ok(start), Ok(end)) = (u64::from_str_radix(start, 16), u64::from_str_radix(end, 16))
        else {
            continue;
        };
        let offset = fields
            .get(2)
            .and_then(|value| u64::from_str_radix(value, 16).ok())
            .unwrap_or(0);
        let Some(path) = fields.get(5).map(|value| value.trim()) else {
            continue;
        };
        if path.is_empty() || path.starts_with('[') {
            continue;
        }
        let base = start.saturating_sub(offset);
        let entry = spans.entry(path.to_owned()).or_insert((base, end));
        entry.0 = entry.0.min(base);
        entry.1 = entry.1.max(end);
    }
    spans
        .into_iter()
        .take(MAX_DUMP_MODULES)
        .map(|(name, (base, end))| DumpModule {
            base,
            size: end.saturating_sub(base),
            name,
        })
        .collect()
}

#[cfg(target_os = "macos")]
#[allow(deprecated)]
fn collect_modules() -> Vec<DumpModule> {
    let mut modules = Vec::new();
    unsafe {
        let count = libc::_dyld_image_count();
        for index in 0..count {
            if modules.len() >= MAX_DUMP_MODULES {
                break;
            }
            let header = libc::_dyld_get_image_header(index);
            let name = libc::_dyld_get_image_name(index);
            if header.is_null() || name.is_null() {
                continue;
            }
            let name = CStr::from_ptr(name).to_string_lossy().into_owned();
            let slide = libc::_dyld_get_image_vmaddr_slide(index) as isize as u64;
            let base = header as usize as u64;
            let size = macho_image_span(header as *const u8, slide, base);
            modules.push(DumpModule { base, size, name });
        }
    }
    modules
}

/// Span from the Mach-O header to the end of the highest mapped segment.
/// `__PAGEZERO` is skipped so a 32-bit reservation never swallows the image.
#[cfg(target_os = "macos")]
unsafe fn macho_image_span(header: *const u8, slide: u64, base: u64) -> u64 {
    let magic = unsafe { std::ptr::read_unaligned(header.cast::<u32>()) };
    if magic != 0xfeed_facf {
        return 0;
    }
    let command_count = unsafe { std::ptr::read_unaligned(header.add(16).cast::<u32>()) };
    let mut command = unsafe { header.add(32) };
    let mut max_end = base;
    for _ in 0..command_count.min(4096) {
        let command_id = unsafe { std::ptr::read_unaligned(command.cast::<u32>()) };
        let command_size =
            unsafe { std::ptr::read_unaligned(command.add(4).cast::<u32>()) } as usize;
        if command_size < 8 {
            break;
        }
        if command_id == 0x19 {
            let segment_name = unsafe { std::slice::from_raw_parts(command.add(8), 16) };
            let page_zero = segment_name.starts_with(b"__PAGEZERO");
            if !page_zero {
                let vmaddr = unsafe { std::ptr::read_unaligned(command.add(24).cast::<u64>()) };
                let vmsize = unsafe { std::ptr::read_unaligned(command.add(32).cast::<u64>()) };
                let start = vmaddr.saturating_add(slide);
                let end = start.saturating_add(vmsize);
                if end > max_end {
                    max_end = end;
                }
            }
        }
        command = unsafe { command.add(command_size) };
    }
    max_end.saturating_sub(base)
}

fn pwrite_all(fd: libc::c_int, mut offset: i64, mut bytes: &[u8]) -> bool {
    while !bytes.is_empty() {
        let written = unsafe {
            libc::pwrite(
                fd,
                bytes.as_ptr().cast(),
                bytes.len(),
                offset as libc::off_t,
            )
        };
        if written <= 0 {
            return false;
        }
        bytes = &bytes[written as usize..];
        offset += written as i64;
    }
    true
}

/// Finish the pre-built minidump in place. Returns `None` when no dump was
/// armed, `Some(false)` if any write or the final rename failed, and
/// `Some(true)` once `minidump.dmp` is complete.
fn write_crash_dump(
    signal: libc::c_int,
    registers: Option<&CapturedRegisters>,
    fault_address: u64,
) -> Option<bool> {
    let handles = DUMP_LAYOUT.get()?;
    let fd = DUMP_FD.load(Ordering::Acquire);
    if fd < 0 {
        return None;
    }
    let thread_id = current_tid() as u32;
    let exception_address = registers
        .map(CapturedRegisters::pc)
        .unwrap_or(fault_address);
    let exception = exception_stream(
        thread_id,
        windows_exception_code(signal),
        exception_address,
        handles.context_size,
        handles.context_rva,
    );
    let mut ok = pwrite_all(fd, i64::from(handles.exception_rva), &exception);
    if ok {
        ok = pwrite_all(
            fd,
            i64::from(handles.thread_entry_rva),
            &thread_id.to_le_bytes(),
        );
    }
    if ok {
        match (handles.architecture, registers) {
            (Architecture::X64, Some(CapturedRegisters::X64(registers))) => {
                let context = x64_context(registers);
                ok = pwrite_all(fd, i64::from(handles.context_rva), &context);
            }
            (Architecture::Arm64, Some(CapturedRegisters::Arm64(registers))) => {
                let context = arm64_context(registers);
                ok = pwrite_all(fd, i64::from(handles.context_rva), &context);
            }
            _ => {}
        }
    }
    if ok {
        ok = capture_stack_memory(fd, handles, registers);
    }
    if ok {
        ok = unsafe { libc::fsync(fd) == 0 };
    }
    if ok {
        ok = unsafe {
            libc::rename(
                handles.tmp_c.as_ptr().cast::<libc::c_char>(),
                handles.final_c.as_ptr().cast::<libc::c_char>(),
            ) == 0
        };
    }
    Some(ok)
}

/// Copy up to the template's reserved stack range (starting at the page holding
/// the faulting stack pointer, growing upward through caller frames) into the
/// dump file. Linux/Android read through `/proc/self/mem`, where an unmapped
/// guard page returns an error instead of faulting inside the handler. Other
/// platforms leave the template's MemoryListStream count at 0.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn capture_stack_memory(
    fd: libc::c_int,
    handles: &DumpHandles,
    registers: Option<&CapturedRegisters>,
) -> bool {
    let mem_fd = MEM_FD.load(Ordering::Acquire);
    if mem_fd < 0 {
        return true;
    }
    let Some(sp) = registers.map(CapturedRegisters::sp) else {
        return true;
    };
    if sp < 0x1000 {
        return true;
    }
    let base = sp & !0xfff;
    let max = handles.memory_data_size as usize;
    let mut captured = 0usize;
    let mut buffer = [0u8; 4096];
    while captured < max {
        let chunk = (max - captured).min(buffer.len());
        let Some(address) = base.checked_add(captured as u64) else {
            break;
        };
        let read = unsafe {
            libc::pread(
                mem_fd,
                buffer.as_mut_ptr().cast(),
                chunk,
                address as libc::off_t,
            )
        };
        if read <= 0 {
            break;
        }
        let read = read as usize;
        if !pwrite_all(
            fd,
            i64::from(handles.memory_data_rva) + captured as i64,
            &buffer[..read],
        ) {
            return false;
        }
        captured += read;
        if read < chunk {
            break;
        }
    }
    if captured == 0 {
        return true;
    }
    let descriptor = memory_descriptor(base, captured as u32, handles.memory_data_rva);
    if !pwrite_all(fd, i64::from(handles.memory_descriptor_rva), &descriptor) {
        return false;
    }
    // Publish the reserved descriptor only after its bytes are in the file.
    let count = 1u32.to_le_bytes();
    pwrite_all(fd, i64::from(handles.memory_descriptor_rva - 4), &count)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn capture_stack_memory(
    _fd: libc::c_int,
    _handles: &DumpHandles,
    _registers: Option<&CapturedRegisters>,
) -> bool {
    true
}

fn signal_address(info: *const libc::siginfo_t) -> u64 {
    if info.is_null() {
        return 0;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        return unsafe { (*info).si_addr() as usize as u64 };
    }
    #[cfg(target_os = "macos")]
    {
        return unsafe { (*info).si_addr as usize as u64 };
    }
    #[allow(unreachable_code)]
    0
}

fn write_interrupted() -> bool {
    #[cfg(target_os = "linux")]
    unsafe {
        return *libc::__errno_location() == libc::EINTR;
    }
    #[cfg(target_os = "android")]
    unsafe {
        return *libc::__errno() == libc::EINTR;
    }
    #[cfg(target_os = "macos")]
    unsafe {
        return *libc::__error() == libc::EINTR;
    }
    #[allow(unreachable_code)]
    false
}

fn write_fd_bytes(fd: libc::c_int, bytes: &[u8]) -> bool {
    if fd < 0 || bytes.is_empty() {
        return fd >= 0;
    }
    let mut offset = 0usize;
    while offset < bytes.len() {
        let result =
            unsafe { libc::write(fd, bytes[offset..].as_ptr().cast(), bytes.len() - offset) };
        if result > 0 {
            offset = offset.saturating_add(result as usize);
            continue;
        }
        if result < 0 && write_interrupted() {
            continue;
        }
        return false;
    }
    true
}

fn fsync_fd(fd: libc::c_int) -> bool {
    if fd < 0 {
        return false;
    }
    loop {
        let result = unsafe { libc::fsync(fd) };
        if result == 0 {
            return true;
        }
        if write_interrupted() {
            continue;
        }
        return false;
    }
}

/// Publish the fatal signal line, breadcrumbs and report event before the
/// minidump is captured. Reading `/proc/self/mem`, fsyncing or waiting on a
/// lock during the dump must not delay the evidence other processes read.
/// `dump_status` and `write_status` are appended before one `fsync` per
/// descriptor; `durability_status` is appended afterwards without another
/// flush, so that final line is best-effort.
fn publish_signal_then_dump(
    signal_fd: libc::c_int,
    report_fd: libc::c_int,
    event: &[u8],
    crumbs: &[u8],
    capture_dump: impl FnOnce() -> Option<bool>,
) {
    let signal_ok = write_fd_bytes(signal_fd, event) && write_fd_bytes(signal_fd, crumbs);
    let report_ok = write_fd_bytes(report_fd, b"\nstatus=crash\n")
        && write_fd_bytes(report_fd, event)
        && write_fd_bytes(report_fd, crumbs);
    let dump = capture_dump();
    let dump_status: &[u8] = match dump {
        Some(true) => b"\ndump_status=ok (minidump.dmp)\n",
        Some(false) => b"\ndump_status=failed (minidump.dmp)\n",
        None => b"\ndump_status=unavailable (minidump.dmp)\n",
    };
    let status_ok = write_fd_bytes(report_fd, dump_status);
    let evidence_status = crate::util::crash::write_status_line(signal_ok, report_ok, status_ok);
    let _ = write_fd_bytes(report_fd, evidence_status.as_bytes());
    let signal_flushed = fsync_fd(signal_fd);
    let report_flushed = fsync_fd(report_fd);
    let durability = if signal_flushed && report_flushed {
        "durability_status=ok\n"
    } else {
        "durability_status=failed (fsync did not complete)\n"
    };
    // This line is intentionally separate from write_status: the latter
    // describes write()/dump-status evidence, while this records storage
    // durability. A failed fsync may still leave the best-effort line visible.
    let _ = write_fd_bytes(report_fd, durability.as_bytes());
}

extern "C" fn signal_handler(
    signal: libc::c_int,
    info: *mut libc::siginfo_t,
    context: *mut libc::c_void,
) {
    if HANDLER_ACTIVE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        loop {
            unsafe {
                libc::pause();
            }
        }
    }
    let registers = unsafe { capture_registers(context) };
    let mut buffer = [0u8; 512];
    let mut len = 0usize;
    push_bytes(&mut buffer, &mut len, b"event=native-signal signal=");
    push_u64(&mut buffer, &mut len, signal as u64);
    let code = if info.is_null() {
        0
    } else {
        unsafe { (*info).si_code as i64 }
    };
    push_bytes(&mut buffer, &mut len, b" code=");
    push_i64(&mut buffer, &mut len, code);
    let address = signal_address(info);
    push_bytes(&mut buffer, &mut len, b" addr=");
    push_hex(&mut buffer, &mut len, address);
    push_bytes(&mut buffer, &mut len, b" tid=");
    push_u64(&mut buffer, &mut len, current_tid());
    push_bytes(&mut buffer, &mut len, b" ");
    push_registers(registers.as_ref(), &mut buffer, &mut len);
    #[cfg(target_os = "linux")]
    {
        push_bytes(&mut buffer, &mut len, b" image_bias=");
        push_hex(
            &mut buffer,
            &mut len,
            IMAGE_BIAS.load(Ordering::Acquire) as u64,
        );
    }
    push_bytes(&mut buffer, &mut len, b"\n");
    let mut crumbs = [0u8; 2048];
    let crumbs_len = crate::util::crash::breadcrumb_async(&mut crumbs);
    publish_signal_then_dump(
        SIGNAL_FD.load(Ordering::Acquire),
        REPORT_FD.load(Ordering::Acquire),
        &buffer[..len],
        &crumbs[..crumbs_len],
        || write_crash_dump(signal, registers.as_ref(), address),
    );
    #[cfg(target_os = "linux")]
    unsafe {
        libc::syscall(libc::SYS_exit_group, 128 + signal);
    }
    unsafe { libc::_exit(128 + signal) }
}

fn open_signal_file(path: &Path) -> Option<std::fs::File> {
    super::open_truncate_plain_file(path).ok()
}

fn open_report_file(path: &Path) -> Option<std::fs::File> {
    super::open_append_plain_file(path, true).ok()
}

fn open_dump_template_file(path: &Path) -> Option<std::fs::File> {
    super::open_truncate_plain_file(path).ok()
}

fn install_dump(crash_dir: &Path) {
    let architecture = current_architecture();
    let modules = collect_modules();
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as u32)
        .unwrap_or(0);
    let layout = build_template(architecture, &modules, timestamp);
    let tmp_path = crash_dir.join("minidump.tmp");
    let final_path = crash_dir.join("minidump.dmp");
    let Some(mut file) = open_dump_template_file(&tmp_path) else {
        return;
    };
    if file.write_all(&layout.bytes).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
        return;
    }
    let fd = file.as_raw_fd();
    // Keep the descriptor open for the lifetime of the process; the signal
    // handler patches the template in place.
    std::mem::forget(file);
    let tmp_c = c_string(&tmp_path);
    let final_c = c_string(&final_path);
    let handles = DumpHandles {
        tmp_c,
        final_c,
        tmp_path: tmp_path.clone(),
        exception_rva: layout.exception_rva,
        thread_entry_rva: layout.thread_entry_rva,
        context_rva: layout.context_rva,
        context_size: layout.context_size,
        architecture,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        memory_descriptor_rva: layout.memory_descriptor_rva,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        memory_data_rva: layout.memory_data_rva,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        memory_data_size: layout.memory_data_size,
    };
    if DUMP_LAYOUT.set(handles).is_ok() {
        DUMP_FD.store(fd, Ordering::Release);
        #[cfg(any(target_os = "linux", target_os = "android"))]
        if let Ok(memory) = std::fs::File::open("/proc/self/mem") {
            MEM_FD.store(memory.as_raw_fd(), Ordering::Release);
            std::mem::forget(memory);
        }
    } else {
        unsafe {
            libc::close(fd);
        }
        let _ = std::fs::remove_file(&tmp_path);
    }
}

/// Remove the armed minidump template after a clean exit. Called from
/// `mark_run_clean`; a crash after this point reports `dump_status=unavailable`.
pub fn discard_pending_dump() {
    let Some(handles) = DUMP_LAYOUT.get() else {
        return;
    };
    let fd = DUMP_FD.swap(-1, Ordering::AcqRel);
    if fd >= 0 {
        unsafe {
            libc::close(fd);
        }
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let memory_fd = MEM_FD.swap(-1, Ordering::AcqRel);
        if memory_fd >= 0 {
            unsafe {
                libc::close(memory_fd);
            }
        }
    }
    let _ = std::fs::remove_file(&handles.tmp_path);
}

pub fn install(crash_dir: &Path) {
    #[cfg(target_os = "linux")]
    IMAGE_BIAS.store(image_bias(), Ordering::Release);
    let path = crash_dir.join("signal.txt");
    if let Some(file) = open_signal_file(&path) {
        SIGNAL_FD.store(file.as_raw_fd(), Ordering::Release);
        // Keep the descriptor open for the lifetime of the process; the
        // signal handler writes to it directly.
        std::mem::forget(file);
    }
    // The crash report was written with `status=running` at startup. Append
    // the terminal status from the handler as well, using the same
    // async-signal-safe raw `write` on a pre-opened descriptor.
    let report_path = crash_dir.join("report.txt");
    if let Some(report) = open_report_file(&report_path) {
        REPORT_FD.store(report.as_raw_fd(), Ordering::Release);
        std::mem::forget(report);
    }
    install_dump(crash_dir);

    unsafe {
        let mut stack: libc::stack_t = std::mem::zeroed();
        stack.ss_sp = std::ptr::addr_of_mut!(ALT_STACK.0).cast();
        stack.ss_size = ALT_STACK_BYTES;
        stack.ss_flags = 0;
        let _ = libc::sigaltstack(&stack, std::ptr::null_mut());

        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = signal_handler as *const () as usize;
        action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
        libc::sigemptyset(&mut action.sa_mask);
        let fatal_signals = [
            libc::SIGSEGV,
            libc::SIGBUS,
            libc::SIGILL,
            libc::SIGFPE,
            libc::SIGABRT,
        ];
        // Block every handled signal for the handler's duration: a fatal signal
        // raised while the report is being written must not re-enter the
        // handler on this thread and wait forever in `pause`.
        for signal in fatal_signals {
            let _ = libc::sigaddset(&mut action.sa_mask, signal);
        }
        for signal in fatal_signals {
            let _ = libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

#[cfg(all(
    test,
    tests_util,
    any(target_os = "linux", target_os = "android"),
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod fault_address_tests {
    #[repr(C)]
    struct FaultInfo {
        signo: libc::c_int,
        errno: libc::c_int,
        code: libc::c_int,
        #[cfg(target_pointer_width = "64")]
        pad: libc::c_int,
        addr: *mut libc::c_void,
    }

    #[test]
    fn signal_address_reads_the_fault_address() {
        let info = FaultInfo {
            signo: libc::SIGSEGV,
            errno: 0,
            code: 1,
            #[cfg(target_pointer_width = "64")]
            pad: 0,
            addr: 0x1234_5678 as *mut libc::c_void,
        };
        assert_eq!(
            super::signal_address((&info as *const FaultInfo).cast()),
            0x1234_5678
        );
        assert_eq!(super::signal_address(std::ptr::null()), 0);
    }
}

#[cfg(all(test, tests_util, unix))]
mod signal_report_tests {
    use super::publish_signal_then_dump;
    use std::fs::OpenOptions;
    use std::os::fd::AsRawFd;

    #[test]
    fn signal_and_report_evidence_is_written_before_the_dump_runs() {
        let temp = tempfile::tempdir().expect("temp dir");
        let signal_path = temp.path().join("signal.txt");
        let report_path = temp.path().join("report.txt");
        std::fs::write(&report_path, b"status=running\n").unwrap();
        let signal_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&signal_path)
            .unwrap();
        let report_file = OpenOptions::new().append(true).open(&report_path).unwrap();
        let event = b"event=native-signal signal=11 code=1 addr=0x0 tid=7\n";
        let crumbs = b"breadcrumb={\"age_ms\":1,\"label\":\"main/loop\",\"detail\":0}\n";

        publish_signal_then_dump(
            signal_file.as_raw_fd(),
            report_file.as_raw_fd(),
            event,
            crumbs,
            || {
                let signal = std::fs::read_to_string(&signal_path).unwrap();
                let report = std::fs::read_to_string(&report_path).unwrap();
                assert!(signal.starts_with("event=native-signal"), "{signal}");
                assert!(signal.contains("breadcrumb="), "{signal}");
                assert!(
                    report.starts_with("status=running\n\nstatus=crash\n"),
                    "{report}"
                );
                assert!(report.contains("event=native-signal"), "{report}");
                assert!(report.contains("breadcrumb="), "{report}");
                assert!(
                    !report.contains("dump_status="),
                    "dump status must be appended after the capture: {report}"
                );
                Some(true)
            },
        );

        let signal = std::fs::read_to_string(&signal_path).unwrap();
        let report = std::fs::read_to_string(&report_path).unwrap();
        assert_eq!(signal.matches("event=native-signal").count(), 1);
        assert!(!signal.contains("dump_status="), "{signal}");
        assert_eq!(report.matches("status=crash").count(), 1);
        assert_eq!(report.matches("event=native-signal").count(), 1);
        assert!(
            report.contains("\ndump_status=ok (minidump.dmp)\n"),
            "{report}"
        );
        assert!(
            report.contains("write_status=ok\n"),
            "complete evidence must be acknowledged: {report}"
        );

        let unavailable_path = temp.path().join("report-unavailable.txt");
        std::fs::write(&unavailable_path, b"status=running\n").unwrap();
        let unavailable = OpenOptions::new()
            .append(true)
            .open(&unavailable_path)
            .unwrap();
        publish_signal_then_dump(-1, unavailable.as_raw_fd(), event, b"", || None);
        let report = std::fs::read_to_string(&unavailable_path).unwrap();
        assert!(
            report.contains("\ndump_status=unavailable (minidump.dmp)\n"),
            "{report}"
        );
        assert!(
            report.contains("write_status=failed (signal evidence may be incomplete)\n"),
            "{report}"
        );
    }
}

#[cfg(all(test, tests_util, target_os = "linux"))]
mod tests {
    use super::{
        collect_modules, current_tid, image_bias, pwrite_all, signal_address,
        windows_exception_code,
    };

    #[test]
    fn main_image_bias_is_page_aligned() {
        assert_eq!(image_bias() % 4096, 0);
    }

    #[test]
    fn module_list_contains_the_main_executable() {
        let modules = collect_modules();
        let current = std::env::current_exe().expect("current executable");
        let current = std::fs::canonicalize(&current).unwrap_or(current);
        assert!(
            modules.iter().any(|module| {
                std::fs::canonicalize(&module.name).is_ok_and(|path| path == current)
                    && module.size > 0
            }),
            "missing main executable {} in {} modules",
            current.display(),
            modules.len()
        );
    }

    #[test]
    fn exception_codes_are_windows_fatal_codes() {
        assert_eq!(windows_exception_code(libc::SIGSEGV), 0xC000_0005);
        assert_eq!(windows_exception_code(libc::SIGILL), 0xC000_001D);
        assert_eq!(windows_exception_code(libc::SIGFPE), 0xC000_0094);
    }

    #[test]
    fn current_tid_is_the_kernel_thread_id() {
        let tid = current_tid();
        let expected = unsafe { libc::syscall(libc::SYS_gettid) } as u64;
        assert_eq!(tid, expected);
        assert!(tid > 0);
    }

    #[test]
    fn pwrite_all_patches_bytes_at_an_offset() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("patch.bin");
        std::fs::write(&path, [0u8; 16]).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        let fd = std::os::fd::AsRawFd::as_raw_fd(&file);
        assert!(pwrite_all(fd, 4, &[1, 2, 3, 4]));
        drop(file);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes[3..9], [0, 1, 2, 3, 4, 0]);
    }
}

#[cfg(all(test, tests_util, target_os = "macos"))]
mod macos_tests {
    use super::{collect_modules, current_tid, signal_address};

    #[test]
    fn module_list_contains_the_main_executable() {
        let modules = collect_modules();
        let current = std::env::current_exe().expect("current executable");
        let current = std::fs::canonicalize(&current).unwrap_or(current);
        assert!(
            modules.iter().any(|module| {
                std::fs::canonicalize(&module.name).is_ok_and(|path| path == current)
                    && module.size > 0
            }),
            "missing main executable {} in {} modules",
            current.display(),
            modules.len()
        );
    }

    #[test]
    fn signal_address_reads_the_fault_address() {
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        info.si_addr = 0x1234_5678 as *mut libc::c_void;
        assert_eq!(signal_address(&info), 0x1234_5678);
        assert_eq!(signal_address(std::ptr::null()), 0);
    }

    #[test]
    fn current_tid_is_the_numeric_system_thread_id() {
        let mut expected = 0u64;
        assert_eq!(unsafe { libc::pthread_threadid_np(0, &mut expected) }, 0);
        assert!(expected > 0);
        assert_eq!(current_tid(), expected);
    }
}

#[cfg(all(test, tests_util, unix))]
mod symlink_tests {
    use super::{open_dump_template_file, open_report_file, open_signal_file};
    use std::os::unix::fs::symlink;

    #[test]
    fn install_files_refuse_symlinked_targets() {
        let dir = tempfile::tempdir().expect("temp dir");
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, b"keep me").unwrap();

        let signal = dir.path().join("signal.txt");
        symlink(&outside, &signal).unwrap();
        assert!(open_signal_file(&signal).is_none());

        let report = dir.path().join("report.txt");
        symlink(&outside, &report).unwrap();
        assert!(open_report_file(&report).is_none());

        let dump = dir.path().join("minidump.tmp");
        symlink(&outside, &dump).unwrap();
        assert!(open_dump_template_file(&dump).is_none());

        assert_eq!(std::fs::read(&outside).unwrap(), b"keep me");

        let normal = dir.path().join("normal-signal.txt");
        std::fs::write(&normal, b"old").unwrap();
        drop(open_signal_file(&normal).expect("regular signal target"));
        assert_eq!(std::fs::read(&normal).unwrap(), b"");

        let fresh = dir.path().join("fresh-report.txt");
        drop(open_report_file(&fresh).expect("fresh report target"));
        assert!(fresh.is_file());
    }
}
