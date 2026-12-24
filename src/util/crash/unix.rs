//! Linux/macOS/Android native signal capture.
//!
//! The handlers stay async-signal-safe: they write a fixed-size report to a
//! pre-opened file descriptor with `libc::write`, never format/allocate, take
//! no locks and never call the logger. The handled signals are blocked while
//! the handler runs, so another fatal signal on the same thread stays pending
//! instead of re-entering it; a re-entrant signal from another thread waits for
//! process termination instead of corrupting the report.

use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

static SIGNAL_FD: AtomicI32 = AtomicI32::new(-1);
static REPORT_FD: AtomicI32 = AtomicI32::new(-1);
static HANDLER_ACTIVE: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "linux")]
static IMAGE_BIAS: AtomicUsize = AtomicUsize::new(0);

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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
unsafe fn push_registers(context: *mut libc::c_void, buffer: &mut [u8; 512], len: &mut usize) {
    if context.is_null() {
        return;
    }
    let context = unsafe { &*(context as *const libc::ucontext_t) };
    let gregs = &context.uc_mcontext.gregs;
    for (name, register) in [
        (b"rip=".as_slice(), libc::REG_RIP),
        (b" rsp=", libc::REG_RSP),
        (b" rbp=", libc::REG_RBP),
        (b" rax=", libc::REG_RAX),
        (b" rdi=", libc::REG_RDI),
        (b" rsi=", libc::REG_RSI),
        (b" rdx=", libc::REG_RDX),
    ] {
        push_bytes(buffer, len, name);
        let value = gregs.get(register as usize).copied().unwrap_or(0);
        push_hex(buffer, len, value as u64);
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
unsafe fn push_registers(_context: *mut libc::c_void, _buffer: &mut [u8; 512], _len: &mut usize) {}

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
    #[cfg(target_os = "linux")]
    let address = if info.is_null() {
        0
    } else {
        unsafe { (*info).si_addr() as usize as u64 }
    };
    #[cfg(not(target_os = "linux"))]
    let address = 0u64;
    push_bytes(&mut buffer, &mut len, b" addr=");
    push_hex(&mut buffer, &mut len, address);
    push_bytes(&mut buffer, &mut len, b" tid=");
    push_u64(&mut buffer, &mut len, current_tid());
    push_bytes(&mut buffer, &mut len, b" ");
    unsafe {
        push_registers(context, &mut buffer, &mut len);
    }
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
    let fd = SIGNAL_FD.load(Ordering::Acquire);
    if fd >= 0 {
        unsafe {
            let _ = libc::write(fd, buffer.as_ptr().cast(), len);
            let _ = libc::fsync(fd);
        }
    }
    let report_fd = REPORT_FD.load(Ordering::Acquire);
    if report_fd >= 0 {
        let marker = b"\nstatus=crash\n";
        unsafe {
            let _ = libc::write(report_fd, marker.as_ptr().cast(), marker.len());
            let _ = libc::write(report_fd, buffer.as_ptr().cast(), len);
            let _ = libc::fsync(report_fd);
        }
    }
    #[cfg(target_os = "linux")]
    unsafe {
        libc::syscall(libc::SYS_exit_group, 128 + signal);
    }
    unsafe { libc::_exit(128 + signal) }
}

pub fn install(crash_dir: &Path) {
    #[cfg(target_os = "linux")]
    IMAGE_BIAS.store(image_bias(), Ordering::Release);
    let path = crash_dir.join("signal.txt");
    let Ok(file) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)
    else {
        return;
    };
    SIGNAL_FD.store(file.as_raw_fd(), Ordering::Release);
    // Keep the descriptor open for the lifetime of the process; the signal
    // handler writes to it directly.
    std::mem::forget(file);
    // The crash report was written with `status=running` at startup. Append
    // the terminal status from the handler as well, using the same
    // async-signal-safe raw `write` on a pre-opened descriptor.
    let report_path = crash_dir.join("report.txt");
    if let Ok(report) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&report_path)
    {
        REPORT_FD.store(report.as_raw_fd(), Ordering::Release);
        std::mem::forget(report);
    }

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

#[cfg(all(test, tests_util, target_os = "linux"))]
mod tests {
    use super::image_bias;

    #[test]
    fn main_image_bias_is_page_aligned() {
        assert_eq!(image_bias() % 4096, 0);
    }
}
