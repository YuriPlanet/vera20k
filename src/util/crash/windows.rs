//! Windows native crash capture: a pre-started helper writes the minidump.
//!
//! `install` creates named shared memory and two events, starts the game's own
//! executable with `--crash-helper <pid> <crash-dir>`, and installs capture
//! hooks. On MSVC the UCRT's top-level `_seh_filter_exe` runs only after inner
//! SEH frames decline a fault, so main-thread crashes are captured at the
//! unhandled stage. Worker threads have no such filter call, so the tail
//! vectored handler captures their fatal native faults. The handler writes a
//! minimal signal line, publishes the exception code/address in shared memory,
//! signals the helper, waits for completion (bounded), and only falls back to
//! in-process `MiniDumpWriteDump` when the helper is missing, fails, or times
//! out. The same helper also handles live-process hang dump requests from the
//! watchdog (`hang-<seq>.dmp`) and keeps waiting for a later real crash.
//! Everything here is best-effort and never takes the logger lock.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};

use super::{MINIDUMP_FALLBACK_NAME, MINIDUMP_HELPER_NAME};

const INVALID_HANDLE_VALUE: *mut c_void = !0usize as *mut c_void;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_APPEND_DATA: u32 = 0x0000_0004;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const FILE_SHARE_DELETE: u32 = 0x0000_0004;
const OPEN_ALWAYS: u32 = 4;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const ERROR_ACCESS_DENIED: u32 = 5;
const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

const PROCESS_VM_READ: u32 = 0x0010;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const SYNCHRONIZE: u32 = 0x0010_0000;
const EVENT_ALL_ACCESS: u32 = 0x001F_0003;
const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
const PAGE_READWRITE: u32 = 0x04;
const WAIT_OBJECT_0: u32 = 0;
const FILE_END: u32 = 2;
const INFINITE: u32 = 0xFFFF_FFFF;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STARTF_USESHOWWINDOW: u32 = 1;
const MOVEFILE_REPLACE_EXISTING: u32 = 1;

const MINIDUMP_NORMAL: u32 = 0;
const MINIDUMP_WITH_DATA_SEGS: u32 = 0x1;
const MINIDUMP_WITH_UNLOADED_MODULES: u32 = 0x20;
const MINIDUMP_WITH_INDIRECTLY_REFERENCED_MEMORY: u32 = 0x40;
const MINIDUMP_WITH_PROCESS_THREAD_DATA: u32 = 0x100;
const MINIDUMP_WITH_FULL_MEMORY_INFO: u32 = 0x800;
const MINIDUMP_WITH_THREAD_INFO: u32 = 0x1000;
/// First pass: PEB/TEB, data sections, stack-referenced memory (the crash's
/// call chain) and memory metadata, still bounded by the shared dump budget.
const MINIDUMP_RICH_FLAGS: u32 = MINIDUMP_NORMAL
    | MINIDUMP_WITH_DATA_SEGS
    | MINIDUMP_WITH_UNLOADED_MODULES
    | MINIDUMP_WITH_INDIRECTLY_REFERENCED_MEMORY
    | MINIDUMP_WITH_PROCESS_THREAD_DATA
    | MINIDUMP_WITH_FULL_MEMORY_INFO
    | MINIDUMP_WITH_THREAD_INFO;
/// Fallback when the richer dump fails or exceeds the size budget.
const MINIDUMP_COMPACT_FLAGS: u32 =
    MINIDUMP_NORMAL | MINIDUMP_WITH_UNLOADED_MODULES | MINIDUMP_WITH_THREAD_INFO;
const HELPER_WAIT_MS: u32 = 10_000;
const CRASH_SHARED_MAGIC: u32 = 0x5645_5241; // "VERA"
const CRASH_SHARED_SIZE: usize = 4096;
const CAPTURE_IDLE: u8 = 0;
const CAPTURE_RUNNING: u8 = 1;
const CAPTURE_DONE: u8 = 2;

static SIGNAL_HANDLE: AtomicIsize = AtomicIsize::new(0);
static REPORT_HANDLE: AtomicIsize = AtomicIsize::new(0);
static CAPTURE_STATE: AtomicU8 = AtomicU8::new(CAPTURE_IDLE);
static HELPER_AVAILABLE: AtomicBool = AtomicBool::new(false);
static SHARED_VIEW: AtomicIsize = AtomicIsize::new(0);
static SIGNAL_EVENT: AtomicIsize = AtomicIsize::new(0);
static DONE_EVENT: AtomicIsize = AtomicIsize::new(0);
static HANG_EVENT: AtomicIsize = AtomicIsize::new(0);
static HANG_DONE_EVENT: AtomicIsize = AtomicIsize::new(0);
static HANG_REQUEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Set after a hang request times out while the helper may still be writing
/// that dump. Later hang requests use the in-process fallback instead of
/// reusing the shared events and seq fields.
static HANG_HELPER_DISABLED: AtomicBool = AtomicBool::new(false);
static MINIDUMP_PATH: OnceLock<Vec<u16>> = OnceLock::new();
static FALLBACK_MINIDUMP_PATH: OnceLock<Vec<u16>> = OnceLock::new();
/// Thread that installed the handlers. On MSVC its unhandled faults reach the
/// UCRT `_seh_filter_exe` override instead of the vectored handler.
static MAIN_THREAD_ID: AtomicU32 = AtomicU32::new(0);
const STACK_GUARANTEE_BYTES: usize = 128 * 1024;
const EXCEPTION_EXECUTE_HANDLER: i32 = 1;

/// Captures the process's real main thread during CRT startup. The game
/// installs handlers on that thread, but test binaries run test bodies on a
/// worker thread, so the installer's thread id cannot identify it.
#[cfg(all(target_os = "windows", target_env = "msvc"))]
unsafe extern "C" fn record_main_thread() {
    MAIN_THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
}

#[cfg(all(target_os = "windows", target_env = "msvc"))]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static RECORD_MAIN_THREAD: unsafe extern "C" fn() = record_main_thread;

#[repr(C)]
pub(crate) struct ExceptionRecord {
    exception_code: u32,
    exception_flags: u32,
    exception_record: *mut ExceptionRecord,
    exception_address: *mut c_void,
    number_parameters: u32,
    exception_information: [usize; 15],
}

#[repr(C)]
pub(crate) struct ExceptionPointers {
    exception_record: *mut ExceptionRecord,
    context_record: *mut c_void,
}

#[repr(C)]
struct StartupInfoW {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    x_size: u32,
    y_size: u32,
    x_count_chars: u32,
    y_count_chars: u32,
    fill_attribute: u32,
    flags: u32,
    show_window: u16,
    cb_reserved2: u16,
    reserved2: *mut u8,
    std_input: *mut c_void,
    std_output: *mut c_void,
    std_error: *mut c_void,
}

#[repr(C)]
#[derive(Default)]
struct ProcessInformation {
    process: *mut c_void,
    thread: *mut c_void,
    process_id: u32,
    thread_id: u32,
}

#[repr(C)]
struct ByHandleFileInformation {
    file_attributes: u32,
    creation_time: [u32; 2],
    last_access_time: [u32; 2],
    last_write_time: [u32; 2],
    volume_serial_number: u32,
    file_size_high: u32,
    file_size_low: u32,
    number_of_links: u32,
    file_index_high: u32,
    file_index_low: u32,
}

/// Fixed layout shared with the pre-started helper. All fields are plain
/// integers so the crash handler can update them with volatile stores.
#[repr(C)]
struct CrashShared {
    magic: u32,
    state: u32, // 0 idle, 1 requested, 2 done
    exception_code: u32,
    tid: u32,
    exception_address: u64,
    dump_status: i32, // >0 success (1 full, 2 lite), -1 failed, 3 skipped size limit
    dump_flags: u32,
    last_error: u32,
    dump_size: u64,
    /// Set at startup by the game: 1 when the helper should show the crash
    /// dialog after writing the minidump, 0 for automation launches.
    show_dialog: u32,
    reserved: u32,
    /// Result of the latest live-process hang dump request.
    hang_status: i32, // >0 success (1 full, 2 lite), -1 failed, 3 skipped size limit
    hang_flags: u32,
    hang_error: u32,
    hang_seq: u32,
    hang_size: u64,
}

type VectoredExceptionHandler = Option<unsafe extern "system" fn(*mut ExceptionPointers) -> i32>;

unsafe extern "system" {
    fn AddVectoredExceptionHandler(first: u32, handler: VectoredExceptionHandler) -> *mut c_void;
    fn IsDebuggerPresent() -> i32;
    fn GetCurrentThreadId() -> u32;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn SetThreadStackGuarantee(guarantee: *mut u32) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn GetCurrentProcessId() -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        creation: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn WriteFile(
        handle: *mut c_void,
        buffer: *const u8,
        bytes: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn FlushFileBuffers(handle: *mut c_void) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    fn GetFileSizeEx(handle: *mut c_void, size: *mut i64) -> i32;
    fn GetFileInformationByHandle(handle: *mut c_void, info: *mut ByHandleFileInformation) -> i32;
    fn SetFilePointerEx(
        handle: *mut c_void,
        distance: i64,
        new_position: *mut i64,
        method: u32,
    ) -> i32;
    fn SetEndOfFile(handle: *mut c_void) -> i32;
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
    fn Sleep(milliseconds: u32);

    fn CreateFileMappingW(
        file: *mut c_void,
        security: *mut c_void,
        protect: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> *mut c_void;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn MapViewOfFile(
        mapping: *mut c_void,
        access: u32,
        offset_high: u32,
        offset_low: u32,
        bytes: usize,
    ) -> *mut c_void;
    fn UnmapViewOfFile(view: *const c_void) -> i32;
    fn CreateEventW(
        security: *mut c_void,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn SetEvent(event: *mut c_void) -> i32;
    fn ResetEvent(event: *mut c_void) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn WaitForMultipleObjects(
        count: u32,
        handles: *const *mut c_void,
        wait_all: i32,
        milliseconds: u32,
    ) -> u32;
    fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> *mut c_void;
    fn GetExitCodeProcess(process: *mut c_void, exit_code: *mut u32) -> i32;
    fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_attributes: *mut c_void,
        thread_attributes: *mut c_void,
        inherit_handles: i32,
        creation_flags: u32,
        environment: *mut c_void,
        current_directory: *const u16,
        startup_info: *mut StartupInfoW,
        process_info: *mut ProcessInformation,
    ) -> i32;
}

#[link(name = "dbghelp")]
unsafe extern "system" {
    fn MiniDumpWriteDump(
        process: *mut c_void,
        process_id: u32,
        file: *mut c_void,
        dump_type: u32,
        exception_param: *mut c_void,
        user_stream_param: *mut c_void,
        callback_param: *mut c_void,
    ) -> i32;
}

pub fn current_tid() -> u64 {
    unsafe { GetCurrentThreadId() as u64 }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// Open or create a plain file without following a final symlink or reparse
/// point. The returned handle has already been checked through
/// `GetFileInformationByHandle`, so it is safe to write through even if the
/// path is replaced after this call.
///
/// `truncate` empties the file only after that check: `CREATE_ALWAYS` replaces
/// a link with a new file before anything can look at it.
unsafe fn open_plain_file_handle(
    path: &[u16],
    access: u32,
    truncate: bool,
) -> Result<*mut c_void, u32> {
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null_mut(),
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(unsafe { GetLastError() });
    }
    let mut info: ByHandleFileInformation = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
    if ok == 0 {
        let error = unsafe { GetLastError() };
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Err(error);
    }
    if info.file_attributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Err(ERROR_ACCESS_DENIED);
    }
    // A new handle points at the start of the file, so this leaves it empty.
    if truncate && unsafe { SetEndOfFile(handle) } == 0 {
        let error = unsafe { GetLastError() };
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Err(error);
    }
    Ok(handle)
}

fn open_append(path: &Path, truncate: bool) -> Option<*mut c_void> {
    let path = wide_path(path);
    unsafe { open_plain_file_handle(&path, GENERIC_WRITE | FILE_APPEND_DATA, truncate) }.ok()
}

fn handle_from_atomic(value: &AtomicIsize) -> Option<*mut c_void> {
    let raw = value.load(Ordering::Acquire);
    if raw == 0 || raw == -1 {
        None
    } else {
        Some(raw as *mut c_void)
    }
}

fn write_raw(handle: Option<*mut c_void>, bytes: &[u8]) -> bool {
    let Some(handle) = handle else {
        return false;
    };
    let mut offset = 0usize;
    while offset < bytes.len() {
        let mut written = 0u32;
        let seeked = unsafe {
            // The report file is shared with the log writer, which may truncate
            // and rewrite it between crash-handler appends; always seek to EOF.
            SetFilePointerEx(handle, 0, std::ptr::null_mut(), FILE_END)
        };
        if seeked == 0 {
            return false;
        }
        let ok = unsafe {
            WriteFile(
                handle,
                bytes[offset..].as_ptr(),
                (bytes.len() - offset).min(u32::MAX as usize) as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || written == 0 {
            return false;
        }
        offset = offset.saturating_add(written as usize);
    }
    true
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

/// Returns `(status, flags, last_error, size)`; status is 1 for the rich flags,
/// 2 for the compact fallback, 3 for a dump over the size limit, and -1 on
/// failure.
unsafe fn write_minidump_to(
    wide_path: &[u16],
    process: *mut c_void,
    process_id: u32,
    exception_param: *mut c_void,
) -> (i32, u32, u32, u64) {
    unsafe {
        write_minidump_with(
            wide_path,
            exception_param,
            |file, flags, exception_param| {
                MiniDumpWriteDump(
                    process,
                    process_id,
                    file,
                    flags,
                    exception_param,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            },
        )
    }
}

/// Run the rich dump pass and fall back to compact when it fails or is too
/// large. `write_dump` receives the open file handle, flags and exception
/// parameter and returns whether `MiniDumpWriteDump` succeeded.
unsafe fn write_minidump_with(
    wide_path: &[u16],
    exception_param: *mut c_void,
    mut write_dump: impl FnMut(*mut c_void, u32, *mut c_void) -> i32,
) -> (i32, u32, u32, u64) {
    let mut rich_failure = None;
    for (pass, flags) in [MINIDUMP_RICH_FLAGS, MINIDUMP_COMPACT_FLAGS]
        .into_iter()
        .enumerate()
    {
        let file = match unsafe { open_plain_file_handle(wide_path, GENERIC_WRITE, true) } {
            Ok(file) => file,
            Err(error) => {
                let (flags, error) = rich_failure.unwrap_or((flags, error));
                return (-1, flags, error, 0);
            }
        };
        let ok = write_dump(file, flags, exception_param);
        let error = if ok == 0 {
            unsafe { GetLastError() }
        } else {
            0
        };
        let mut size = 0i64;
        let sized = ok != 0 && unsafe { GetFileSizeEx(file, &mut size) } != 0;
        unsafe {
            let _ = CloseHandle(file);
        }
        if ok == 0 {
            unsafe {
                let _ = DeleteFileW(wide_path.as_ptr());
            }
            // The rich pass sometimes fails with ERROR_PARTIAL_COPY. The
            // compact pass reads much less memory, so it can still succeed; if
            // it does not, the first error is the one worth reporting.
            if pass == 0 {
                rich_failure = Some((flags, error));
                continue;
            }
            let (flags, error) = rich_failure.unwrap_or((flags, error));
            return (-1, flags, error, 0);
        }
        if sized && size as u64 > super::MAX_MINIDUMP_BYTES {
            unsafe {
                let _ = DeleteFileW(wide_path.as_ptr());
            }
            if pass == 0 {
                continue;
            }
            return (3, flags, 0, size.max(0) as u64);
        }
        return (if pass == 0 { 1 } else { 2 }, flags, 0, size.max(0) as u64);
    }
    (-1, 0, 0, 0)
}

unsafe fn write_minidump() -> (i32, u32, u32, u64) {
    let Some(wide_path) = MINIDUMP_PATH.get() else {
        return (-1, 0, 0, 0);
    };
    // Passing the fault's exception pointers to MiniDumpWriteDump from inside
    // this process's exception handler fails with ERROR_NOACCESS. The helper
    // path already writes a dump without them; signal.txt/report.txt carry the
    // code, address and thread id.
    unsafe {
        write_minidump_to(
            wide_path,
            GetCurrentProcess(),
            GetCurrentProcessId(),
            std::ptr::null_mut(),
        )
    }
}

/// Drive a helper timeout or normal fallback to distinct on-disk dump names.
fn fallback_dump_filename(helper_timeout: bool) -> &'static str {
    if helper_timeout {
        MINIDUMP_FALLBACK_NAME
    } else {
        MINIDUMP_HELPER_NAME
    }
}

unsafe fn write_minidump_fallback(helper_timeout: bool) -> (i32, u32, u32, u64) {
    if !helper_timeout {
        return unsafe { write_minidump() };
    }
    let Some(wide_path) = FALLBACK_MINIDUMP_PATH.get() else {
        return (-1, 0, 0, 0);
    };
    unsafe {
        write_minidump_to(
            wide_path,
            GetCurrentProcess(),
            GetCurrentProcessId(),
            std::ptr::null_mut(),
        )
    }
}

fn shared_names(pid: u32) -> (Vec<u16>, Vec<u16>, Vec<u16>, Vec<u16>, Vec<u16>) {
    (
        wide(&format!("Local\\VERA20K-crash-shm-{pid}")),
        wide(&format!("Local\\VERA20K-crash-signal-{pid}")),
        wide(&format!("Local\\VERA20K-crash-done-{pid}")),
        wide(&format!("Local\\VERA20K-crash-hang-{pid}")),
        wide(&format!("Local\\VERA20K-crash-hang-done-{pid}")),
    )
}

fn spawn_helper(crash_dir: &Path, show_dialog: bool) -> bool {
    let exe = std::env::current_exe().ok();
    let Some(exe) = exe else {
        return false;
    };
    let pid = unsafe { GetCurrentProcessId() };
    let (shm_name, signal_name, done_name, hang_name, hang_done_name) = shared_names(pid);
    let mapping = unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            std::ptr::null_mut(),
            PAGE_READWRITE,
            0,
            CRASH_SHARED_SIZE as u32,
            shm_name.as_ptr(),
        )
    };
    if mapping.is_null() {
        return false;
    }
    let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, CRASH_SHARED_SIZE) };
    if view.is_null() {
        unsafe {
            let _ = CloseHandle(mapping);
        }
        return false;
    }
    let signal_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, signal_name.as_ptr()) };
    let done_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, done_name.as_ptr()) };
    let hang_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, hang_name.as_ptr()) };
    let hang_done_event =
        unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, hang_done_name.as_ptr()) };
    if signal_event.is_null()
        || done_event.is_null()
        || hang_event.is_null()
        || hang_done_event.is_null()
    {
        unsafe {
            for handle in [signal_event, done_event, hang_event, hang_done_event] {
                if !handle.is_null() {
                    let _ = CloseHandle(handle);
                }
            }
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(mapping);
        }
        return false;
    }
    unsafe {
        let shared = &mut *(view as *mut CrashShared);
        shared.magic = CRASH_SHARED_MAGIC;
        shared.state = 0;
        shared.show_dialog = u32::from(show_dialog);
    }
    let exe_wide = wide_path(&exe);
    let crash_dir_text = crash_dir.to_string_lossy();
    let command = format!(
        "\"{}\" --crash-helper {} \"{}\"",
        exe.display(),
        pid,
        crash_dir_text
    );
    let mut command_wide: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
    let mut startup: StartupInfoW = unsafe { std::mem::zeroed() };
    startup.cb = std::mem::size_of::<StartupInfoW>() as u32;
    startup.flags = STARTF_USESHOWWINDOW;
    startup.show_window = 0;
    let mut process_info = ProcessInformation::default();
    let created = unsafe {
        CreateProcessW(
            exe_wide.as_ptr(),
            command_wide.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            CREATE_NO_WINDOW,
            std::ptr::null_mut(),
            std::ptr::null(),
            &mut startup,
            &mut process_info,
        )
    };
    if created == 0 {
        unsafe {
            for handle in [signal_event, done_event, hang_event, hang_done_event] {
                let _ = CloseHandle(handle);
            }
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(mapping);
        }
        return false;
    }
    unsafe {
        let _ = CloseHandle(process_info.thread);
        let _ = CloseHandle(process_info.process);
    }
    // Keep the mapping and event handles open for the lifetime of the game;
    // the OS closes them on exit. Raw handles are stored without Drop wrappers.
    SHARED_VIEW.store(view as isize, Ordering::Release);
    SIGNAL_EVENT.store(signal_event as isize, Ordering::Release);
    DONE_EVENT.store(done_event as isize, Ordering::Release);
    HANG_EVENT.store(hang_event as isize, Ordering::Release);
    HANG_DONE_EVENT.store(hang_done_event as isize, Ordering::Release);
    HELPER_AVAILABLE.store(true, Ordering::Release);
    true
}

fn read_shared_u32(view: *mut CrashShared, offset: usize) -> u32 {
    unsafe {
        let pointer = (view as *const u8).add(offset) as *const u32;
        std::ptr::read_volatile(pointer)
    }
}

fn read_shared_i32(view: *mut CrashShared, offset: usize) -> i32 {
    unsafe {
        let pointer = (view as *const u8).add(offset) as *const i32;
        std::ptr::read_volatile(pointer)
    }
}

fn read_shared_u64(view: *mut CrashShared, offset: usize) -> u64 {
    unsafe {
        let pointer = (view as *const u8).add(offset) as *const u64;
        std::ptr::read_volatile(pointer)
    }
}

fn write_shared_u32(view: *mut CrashShared, offset: usize, value: u32) {
    unsafe {
        let pointer = (view as *mut u8).add(offset) as *mut u32;
        std::ptr::write_volatile(pointer, value);
    }
}

fn write_shared_i32(view: *mut CrashShared, offset: usize, value: i32) {
    unsafe {
        let pointer = (view as *mut u8).add(offset) as *mut i32;
        std::ptr::write_volatile(pointer, value);
    }
}

fn write_shared_u64(view: *mut CrashShared, offset: usize, value: u64) {
    unsafe {
        let pointer = (view as *mut u8).add(offset) as *mut u64;
        std::ptr::write_volatile(pointer, value);
    }
}

const OFF_STATE: usize = 4;
const OFF_CODE: usize = 8;
const OFF_TID: usize = 12;
const OFF_ADDR: usize = 16;
const OFF_STATUS: usize = 24;
const OFF_FLAGS: usize = 28;
const OFF_ERROR: usize = 32;
const OFF_SIZE: usize = 40;
const OFF_DIALOG: usize = 48;
const OFF_HANG_STATUS: usize = 56;
const OFF_HANG_FLAGS: usize = 60;
const OFF_HANG_ERROR: usize = 64;
const OFF_HANG_SEQ: usize = 68;
const OFF_HANG_SIZE: usize = 72;

fn exception_details(info: *mut ExceptionPointers) -> (u32, *mut c_void) {
    if info.is_null() {
        return (0, std::ptr::null_mut());
    }
    let record = unsafe { (*info).exception_record };
    if record.is_null() {
        (0, std::ptr::null_mut())
    } else {
        unsafe { ((*record).exception_code, (*record).exception_address) }
    }
}

/// Fatal hardware/OS faults that an exception handler should not recover from.
/// First-chance debugger breaks and application-defined exceptions stay out.
fn is_fatal_exception(code: u32) -> bool {
    matches!(
        code,
        0xC000_0005 // EXCEPTION_ACCESS_VIOLATION
            | 0xC000_0006 // EXCEPTION_IN_PAGE_ERROR
            | 0xC000_001D // EXCEPTION_ILLEGAL_INSTRUCTION
            | 0xC000_008C // EXCEPTION_ARRAY_BOUNDS_EXCEEDED
            | 0xC000_0094 // EXCEPTION_INT_DIVIDE_BY_ZERO
            | 0xC000_0095 // EXCEPTION_INT_OVERFLOW
            | 0xC000_0096 // EXCEPTION_PRIV_INSTRUCTION
            | 0xC000_00FD // EXCEPTION_STACK_OVERFLOW
    )
}

unsafe extern "system" fn vectored_exception_handler(info: *mut ExceptionPointers) -> i32 {
    let (code, _) = exception_details(info);
    if unsafe { IsDebuggerPresent() } != 0 || !is_fatal_exception(code) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    // On MSVC the main thread's unhandled faults reach `_seh_filter_exe`, which
    // runs only after inner SEH frames (and front VEH handlers such as
    // wasmtime's) declined the exception. Keeping the first-chance vectored
    // handler off the main thread avoids capturing exceptions that a frame
    // handler recovers from; the vectored handler remains the only hook for
    // worker threads, which UCRT does not route through `_seh_filter_exe`.
    #[cfg(target_env = "msvc")]
    if current_tid() as u32 == MAIN_THREAD_ID.load(Ordering::Acquire) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    unsafe { capture_exception(info) };
    EXCEPTION_CONTINUE_SEARCH
}

#[cfg(all(target_os = "windows", target_env = "msvc"))]
type SehFilterExe = unsafe extern "C" fn(u32, *mut ExceptionPointers) -> i32;

/// Resolve the UCRT implementation we replace, so non-fatal codes keep the
/// runtime's own policy.
#[cfg(all(target_os = "windows", target_env = "msvc"))]
fn original_seh_filter_exe() -> Option<SehFilterExe> {
    static ORIGINAL: OnceLock<usize> = OnceLock::new();
    let address = *ORIGINAL.get_or_init(|| {
        let module = unsafe { GetModuleHandleW(wide("ucrtbase.dll").as_ptr()) };
        if module.is_null() {
            return 0;
        }
        unsafe { GetProcAddress(module, c"_seh_filter_exe".as_ptr().cast::<u8>()) as usize }
    });
    if address == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, SehFilterExe>(address) })
    }
}

/// UCRT's top-level exception filter for the executable's main thread. The
/// runtime calls it from its outermost `__except` frame, after every inner SEH
/// frame has declined the exception. Capturing fatal faults here keeps
/// handled exceptions out of the crash pipeline; returning
/// `EXCEPTION_EXECUTE_HANDLER` lets UCRT terminate the process with the
/// original status code after the report is written.
#[cfg(all(target_os = "windows", target_env = "msvc"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _seh_filter_exe(code: u32, info: *mut ExceptionPointers) -> i32 {
    if !info.is_null() {
        let (actual, _) = exception_details(info);
        let effective = if actual != 0 { actual } else { code };
        if unsafe { IsDebuggerPresent() } == 0 && is_fatal_exception(effective) {
            unsafe { capture_exception(info) };
            return EXCEPTION_EXECUTE_HANDLER;
        }
    }
    match original_seh_filter_exe() {
        Some(original) => unsafe { original(code, info) },
        None => EXCEPTION_CONTINUE_SEARCH,
    }
}

unsafe fn capture_exception(info: *mut ExceptionPointers) {
    let (code, address) = exception_details(info);
    unsafe { capture_fault(code, address) };
}

#[cfg(target_env = "msvc")]
unsafe extern "C" fn abort_signal_handler(_signal: i32) {
    // UCRT's `abort()` raises SIGABRT before terminating through the fast-fail
    // path. Capturing here gives C `abort()` the same minidump and report as a
    // native fault; Rust's `std::process::abort()` bypasses this dispatch and
    // is reported by the helper's fatal-exit fallback instead.
    unsafe { capture_fault(0xC000_0409, std::ptr::null_mut()) };
}

unsafe fn capture_fault(code: u32, address: *mut c_void) {
    match CAPTURE_STATE.compare_exchange(
        CAPTURE_IDLE,
        CAPTURE_RUNNING,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => {}
        // A second thread crashed while the first helper is still writing:
        // hold it here until the process goes away rather than racing it.
        Err(CAPTURE_RUNNING) => loop {
            unsafe {
                Sleep(INFINITE);
            }
        },
        Err(_) => return,
    }
    let tid = current_tid();
    let mut buffer = [0u8; 512];
    let mut len = 0usize;
    push_bytes(&mut buffer, &mut len, b"event=native-crash code=");
    push_hex(&mut buffer, &mut len, code as u64);
    push_bytes(&mut buffer, &mut len, b" addr=");
    push_hex(&mut buffer, &mut len, address as usize as u64);
    push_bytes(&mut buffer, &mut len, b" tid=");
    push_u64(&mut buffer, &mut len, tid);
    push_bytes(&mut buffer, &mut len, b"\n");
    let signal_handle = handle_from_atomic(&SIGNAL_HANDLE);
    let mut signal_write_ok = write_raw(signal_handle, &buffer[..len]);
    let mut crumbs = [0u8; 2048];
    let crumbs_len = crate::util::crash::breadcrumb_async(&mut crumbs);
    if crumbs_len > 0 {
        signal_write_ok = write_raw(signal_handle, &crumbs[..crumbs_len]) && signal_write_ok;
    }

    let mut helper_attempted = false;
    let mut helper_ok = false;
    let mut helper_status = 0i32;
    let mut helper_flags = 0u32;
    let mut helper_error = 0u32;
    let mut helper_size = 0u64;
    let mut helper_timeout = false;
    let view_raw = SHARED_VIEW.load(Ordering::Acquire);
    if HELPER_AVAILABLE.load(Ordering::Acquire)
        && view_raw != 0
        && let (Some(signal_event), Some(done_event)) = (
            handle_from_atomic(&SIGNAL_EVENT),
            handle_from_atomic(&DONE_EVENT),
        )
    {
        helper_attempted = true;
        let view = view_raw as *mut CrashShared;
        unsafe {
            ResetEvent(done_event);
            write_shared_u32(view, OFF_CODE, code);
            write_shared_u32(view, OFF_TID, tid as u32);
            write_shared_u64(view, OFF_ADDR, address as usize as u64);
            write_shared_i32(view, OFF_STATUS, 0);
            write_shared_u32(view, OFF_FLAGS, 0);
            write_shared_u32(view, OFF_ERROR, 0);
            write_shared_u64(view, OFF_SIZE, 0);
            write_shared_u32(view, OFF_STATE, 1);
            std::sync::atomic::fence(Ordering::SeqCst);
            SetEvent(signal_event);
            let waited = WaitForSingleObject(done_event, HELPER_WAIT_MS);
            if waited == WAIT_OBJECT_0 {
                helper_status = read_shared_i32(view, OFF_STATUS);
                helper_flags = read_shared_u32(view, OFF_FLAGS);
                helper_error = read_shared_u32(view, OFF_ERROR);
                helper_size = read_shared_u64(view, OFF_SIZE);
                helper_ok = helper_status == 1 || helper_status == 2;
            } else {
                helper_timeout = true;
            }
        }
    }
    let helper_size_skipped = helper_attempted && !helper_timeout && helper_status == 3;

    let (status, flags, error, size) = if helper_ok {
        (helper_status, helper_flags, 0u32, helper_size)
    } else if helper_size_skipped {
        (3, helper_flags, 0u32, helper_size)
    } else {
        unsafe { write_minidump_fallback(helper_timeout) }
    };
    let mut report = [0u8; 512];
    let mut report_len = 0usize;
    push_bytes(
        &mut report,
        &mut report_len,
        b"status=crash\nevent=native-crash code=",
    );
    push_hex(&mut report, &mut report_len, code as u64);
    push_bytes(&mut report, &mut report_len, b" addr=");
    push_hex(&mut report, &mut report_len, address as usize as u64);
    push_bytes(&mut report, &mut report_len, b" tid=");
    push_u64(&mut report, &mut report_len, tid);
    match status {
        1 | 2 if helper_ok => {
            push_bytes(
                &mut report,
                &mut report_len,
                b" dump_status=ok (helper, flags=",
            );
            push_hex(&mut report, &mut report_len, flags as u64);
            push_bytes(&mut report, &mut report_len, b", size=");
            push_u64(&mut report, &mut report_len, size);
            push_bytes(&mut report, &mut report_len, b")\n");
        }
        1 | 2 => {
            push_bytes(
                &mut report,
                &mut report_len,
                b" dump_status=ok (in-process best-effort fallback",
            );
            if helper_attempted {
                if helper_timeout {
                    push_bytes(&mut report, &mut report_len, b"; helper timeout");
                } else if helper_status < 0 {
                    push_bytes(
                        &mut report,
                        &mut report_len,
                        b"; helper failed reason=GetLastError ",
                    );
                    push_hex(&mut report, &mut report_len, helper_error as u64);
                } else {
                    push_bytes(&mut report, &mut report_len, b"; helper unavailable");
                }
            }
            push_bytes(&mut report, &mut report_len, b", flags=");
            push_hex(&mut report, &mut report_len, flags as u64);
            if helper_timeout {
                push_bytes(&mut report, &mut report_len, b", dump_file=");
                push_bytes(
                    &mut report,
                    &mut report_len,
                    fallback_dump_filename(true).as_bytes(),
                );
            }
            push_bytes(&mut report, &mut report_len, b")\n");
        }
        3 => {
            push_bytes(
                &mut report,
                &mut report_len,
                b" dump_status=skipped_size_limit reason=exceeds 64MB",
            );
            if helper_attempted {
                push_bytes(&mut report, &mut report_len, b" helper_status=");
                push_u32(&mut report, &mut report_len, helper_status as u32);
            }
            push_bytes(&mut report, &mut report_len, b"\n");
        }
        _ => {
            push_bytes(
                &mut report,
                &mut report_len,
                b" dump_status=failed reason=GetLastError ",
            );
            push_hex(&mut report, &mut report_len, error as u64);
            if helper_attempted {
                if helper_timeout {
                    push_bytes(&mut report, &mut report_len, b" helper=timeout");
                } else if helper_status < 0 {
                    push_bytes(&mut report, &mut report_len, b" helper=GetLastError ");
                    push_hex(&mut report, &mut report_len, helper_error as u64);
                }
            }
            push_bytes(&mut report, &mut report_len, b"\n");
        }
    }
    let report_handle = handle_from_atomic(&REPORT_HANDLE);
    let mut report_write_ok = write_raw(report_handle, &report[..report_len]);
    if crumbs_len > 0 {
        report_write_ok = write_raw(report_handle, &crumbs[..crumbs_len]) && report_write_ok;
    }
    if signal_write_ok && report_write_ok {
        if !write_raw(
            report_handle,
            crate::util::crash::write_status_line(true, true, true).as_bytes(),
        ) {
            let _ = write_raw(
                report_handle,
                crate::util::crash::write_status_line(true, false, true).as_bytes(),
            );
        }
    } else {
        let line = crate::util::crash::write_status_line(
            signal_write_ok,
            report_write_ok,
            report_write_ok,
        );
        let _ = write_raw(report_handle, line.as_bytes());
    }
    let signal_flushed = handle_from_atomic(&SIGNAL_HANDLE)
        .is_some_and(|handle| unsafe { FlushFileBuffers(handle) != 0 });
    let report_flushed =
        report_handle.is_some_and(|handle| unsafe { FlushFileBuffers(handle) != 0 });
    let durability = if signal_flushed && report_flushed {
        "durability_status=ok\n"
    } else {
        "durability_status=failed (FlushFileBuffers did not complete)\n"
    };
    // Appended after the flush without another flush; this status line itself
    // is best-effort, as documented for the crash report format.
    let _ = write_raw(report_handle, durability.as_bytes());
    CAPTURE_STATE.store(CAPTURE_DONE, Ordering::Release);
}

fn push_u32(buffer: &mut [u8; 512], len: &mut usize, value: u32) {
    push_u64(buffer, len, value as u64);
}

#[derive(Clone, Copy)]
struct HangHelperChannel {
    view: *mut CrashShared,
    hang_event: *mut c_void,
    hang_done_event: *mut c_void,
}

fn hang_helper_channel() -> Option<HangHelperChannel> {
    if !HELPER_AVAILABLE.load(Ordering::Acquire) {
        return None;
    }
    let view_raw = SHARED_VIEW.load(Ordering::Acquire);
    if view_raw == 0 {
        return None;
    }
    Some(HangHelperChannel {
        view: view_raw as *mut CrashShared,
        hang_event: handle_from_atomic(&HANG_EVENT)?,
        hang_done_event: handle_from_atomic(&HANG_DONE_EVENT)?,
    })
}

/// Ask the pre-started helper to write `hang-<seq>.dmp` for this still-running
/// process. Returns a one-line status for `hang-<seq>.txt`. A timed-out helper
/// may still be writing that file, so the current request reports the timeout
/// without racing it in-process, and disables the helper for later hang
/// requests; those use the in-process fallback instead of reusing the shared
/// events and sequence fields.
pub fn request_hang_dump(crash_dir: &Path, seq: u32) -> String {
    let _guard = HANG_REQUEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let helper = if HANG_HELPER_DISABLED.load(Ordering::Acquire) {
        None
    } else {
        hang_helper_channel()
    };
    request_hang_dump_locked(
        crash_dir,
        seq,
        HELPER_WAIT_MS,
        helper,
        &HANG_HELPER_DISABLED,
    )
}

fn request_hang_dump_locked(
    crash_dir: &Path,
    seq: u32,
    wait_ms: u32,
    helper: Option<HangHelperChannel>,
    disabled: &AtomicBool,
) -> String {
    if let Some(reason) = super::hang_dump_budget_reason(crash_dir) {
        return reason;
    }
    let final_path = crash_dir.join(format!("hang-{seq}.dmp"));
    let _ = std::fs::remove_file(&final_path);
    let mut helper_attempted = false;
    let mut helper_ok = false;
    let mut helper_status = 0i32;
    let mut helper_flags = 0u32;
    let mut helper_error = 0u32;
    let mut helper_size = 0u64;
    let mut helper_timeout = false;
    if let Some(channel) = helper {
        helper_attempted = true;
        unsafe {
            ResetEvent(channel.hang_done_event);
            write_shared_u32(channel.view, OFF_HANG_SEQ, seq);
            write_shared_i32(channel.view, OFF_HANG_STATUS, 0);
            write_shared_u32(channel.view, OFF_HANG_FLAGS, 0);
            write_shared_u32(channel.view, OFF_HANG_ERROR, 0);
            write_shared_u64(channel.view, OFF_HANG_SIZE, 0);
            std::sync::atomic::fence(Ordering::SeqCst);
            SetEvent(channel.hang_event);
            let waited = WaitForSingleObject(channel.hang_done_event, wait_ms);
            if waited == WAIT_OBJECT_0 {
                helper_status = read_shared_i32(channel.view, OFF_HANG_STATUS);
                helper_flags = read_shared_u32(channel.view, OFF_HANG_FLAGS);
                helper_error = read_shared_u32(channel.view, OFF_HANG_ERROR);
                helper_size = read_shared_u64(channel.view, OFF_HANG_SIZE);
                helper_ok = helper_status == 1 || helper_status == 2;
            } else {
                helper_timeout = true;
            }
        }
    }
    if helper_ok {
        return format!("ok (helper, flags={helper_flags:#x}, size={helper_size})");
    }
    if helper_attempted && !helper_timeout && helper_status == 3 {
        return "skipped_size_limit reason=exceeds 64MB".to_owned();
    }
    if helper_timeout {
        disabled.store(true, Ordering::Release);
        return format!(
            "failed reason=helper timeout ({wait_ms} ms); helper disabled for later hang dumps"
        );
    }
    let wide_file = wide_path(&final_path);
    let (status, flags, error, size) = unsafe {
        write_minidump_to(
            &wide_file,
            GetCurrentProcess(),
            GetCurrentProcessId(),
            std::ptr::null_mut(),
        )
    };
    let helper_note = if helper_attempted {
        if helper_status < 0 {
            format!("; helper failed reason=GetLastError {helper_error:#x}")
        } else {
            format!("; helper status={helper_status}")
        }
    } else {
        String::new()
    };
    match status {
        1 | 2 => format!(
            "ok (in-process best-effort fallback{helper_note}, flags={flags:#x}, size={size})"
        ),
        3 => format!("skipped_size_limit reason=exceeds 64MB helper_status={helper_status}"),
        _ => format!("failed reason=GetLastError {error:#x}{helper_note}"),
    }
}

pub fn install(crash_dir: &Path, show_dialog: bool) {
    let signal_path = crash_dir.join("signal.txt");
    let report_path = crash_dir.join("report.txt");
    let _ = MINIDUMP_PATH.set(wide_path(&crash_dir.join(fallback_dump_filename(false))));
    let _ = FALLBACK_MINIDUMP_PATH.set(wide_path(&crash_dir.join(fallback_dump_filename(true))));
    if let Some(handle) = open_append(&signal_path, true) {
        SIGNAL_HANDLE.store(handle as isize, Ordering::Release);
    }
    if let Some(handle) = open_append(&report_path, false) {
        REPORT_HANDLE.store(handle as isize, Ordering::Release);
    }
    let _ = spawn_helper(crash_dir, show_dialog);
    install_handlers();
}

fn install_handlers() {
    unsafe {
        // Reserve stack for the exception dispatch and report path, so a
        // stack-overflow fault can still reach the handler and write a report.
        let mut guarantee = STACK_GUARANTEE_BYTES as u32;
        let _ = SetThreadStackGuarantee(&mut guarantee);
        // Keep the override's object in the link even though the CRT resolves
        // the `_seh_filter_exe` import before this archive is searched.
        #[cfg(all(target_os = "windows", target_env = "msvc"))]
        {
            let _ = std::hint::black_box(_seh_filter_exe as *const () as usize);
            let _ = std::hint::black_box(&RECORD_MAIN_THREAD);
            let _ = MAIN_THREAD_ID.compare_exchange(
                0,
                GetCurrentThreadId(),
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
        #[cfg(not(target_env = "msvc"))]
        MAIN_THREAD_ID.store(GetCurrentThreadId(), Ordering::Release);
        // First = 0 puts this handler at the end of the vectored list, after
        // wasmtime's front handler and other libraries' handlers for exceptions
        // they recover from. On MSVC the main thread is captured by the
        // unhandled-stage `_seh_filter_exe` override instead (see above).
        let _ = AddVectoredExceptionHandler(0, Some(vectored_exception_handler));
        install_abort_signal_handler();
    }
}

/// Hook UCRT's SIGABRT dispatch so C `abort()` reaches the crash pipeline
/// before fast-fail exits the process. Rust's `std::process::abort()` bypasses
/// UCRT and is handled by the helper's fatal exit-code fallback. The handler
/// runs on the aborting thread and only calls the lock-free capture path.
unsafe fn install_abort_signal_handler() {
    #[cfg(target_env = "msvc")]
    {
        const SIGABRT: i32 = 22;
        unsafe extern "C" {
            fn signal(signal: i32, handler: usize) -> usize;
        }
        // SAFETY: UCRT exports the standard C `signal`; the handler matches
        // the `void(int)` calling convention and only uses the capture path.
        let handler = abort_signal_handler as *const () as usize;
        let previous = unsafe { signal(SIGABRT, handler) };
        if previous == usize::MAX {
            // Leave the runtime's default abort behaviour in place.
        }
    }
}

unsafe fn close_handles(handles: &[*mut c_void]) {
    for &handle in handles {
        if !handle.is_null() {
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }
}

fn write_helper_minidump(
    temp: &[u16],
    final_path: &[u16],
    process: *mut c_void,
    process_id: u32,
) -> (i32, u32, u32, u64) {
    let result = unsafe { write_minidump_to(temp, process, process_id, std::ptr::null_mut()) };
    if result.0 == 1 || result.0 == 2 {
        let moved = unsafe {
            MoveFileExW(
                temp.as_ptr(),
                final_path.as_ptr(),
                MOVEFILE_REPLACE_EXISTING,
            )
        };
        if moved == 0 {
            let move_error = unsafe { GetLastError() };
            unsafe {
                let _ = DeleteFileW(temp.as_ptr());
            }
            (-1, result.1, move_error, 0)
        } else {
            result
        }
    } else {
        result
    }
}

/// Entry point for `vera20k --crash-helper <pid> <crash-dir>`.
pub fn run_helper(
    parent_pid: u32,
    crash_dir: &Path,
    show_dialog: &mut dyn FnMut(&super::CrashDialogInfo),
    show_hang_dialog: &mut dyn FnMut(&super::HangDialogInfo),
) -> i32 {
    let temp_path = wide_path(&crash_dir.join("minidump-helper.tmp"));
    let final_path = wide_path(&crash_dir.join(MINIDUMP_HELPER_NAME));
    let (shm_name, signal_name, done_name, hang_name, hang_done_name) = shared_names(parent_pid);
    let mapping = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, shm_name.as_ptr()) };
    let signal_event = unsafe { OpenEventW(EVENT_ALL_ACCESS, 0, signal_name.as_ptr()) };
    let done_event = unsafe { OpenEventW(EVENT_ALL_ACCESS, 0, done_name.as_ptr()) };
    let hang_event = unsafe { OpenEventW(EVENT_ALL_ACCESS, 0, hang_name.as_ptr()) };
    let hang_done_event = unsafe { OpenEventW(EVENT_ALL_ACCESS, 0, hang_done_name.as_ptr()) };
    if mapping.is_null()
        || signal_event.is_null()
        || done_event.is_null()
        || hang_event.is_null()
        || hang_done_event.is_null()
    {
        unsafe {
            close_handles(&[
                mapping,
                signal_event,
                done_event,
                hang_event,
                hang_done_event,
            ]);
        }
        return 2;
    }
    let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, CRASH_SHARED_SIZE) };
    if view.is_null() {
        unsafe {
            close_handles(&[
                mapping,
                signal_event,
                done_event,
                hang_event,
                hang_done_event,
            ]);
        }
        return 2;
    }
    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | SYNCHRONIZE,
            0,
            parent_pid,
        )
    };
    if process.is_null() {
        let open_error = unsafe { GetLastError() };
        let shared = view as *mut CrashShared;
        unsafe {
            write_shared_i32(shared, OFF_STATUS, -1);
            write_shared_u32(shared, OFF_ERROR, open_error);
            write_shared_u32(shared, OFF_STATE, 2);
            std::sync::atomic::fence(Ordering::SeqCst);
            let _ = SetEvent(done_event);
            let _ = UnmapViewOfFile(view);
            close_handles(&[
                mapping,
                signal_event,
                done_event,
                hang_event,
                hang_done_event,
            ]);
        }
        return 2;
    }
    let handles = [
        signal_event as *mut c_void,
        hang_event as *mut c_void,
        process as *mut c_void,
    ];
    let mut dialog = None;
    loop {
        let wait = unsafe { WaitForMultipleObjects(3, handles.as_ptr(), 0, INFINITE) };
        if wait == WAIT_OBJECT_0 {
            let shared = view as *mut CrashShared;
            let dialog_requested = read_shared_u32(shared, OFF_DIALOG) != 0;
            let (status, flags, error, size) =
                write_helper_minidump(&temp_path, &final_path, process, parent_pid);
            dialog = unsafe {
                write_shared_i32(shared, OFF_STATUS, status);
                write_shared_u32(shared, OFF_FLAGS, flags);
                write_shared_u32(shared, OFF_ERROR, error);
                write_shared_u64(shared, OFF_SIZE, size);
                write_shared_u32(shared, OFF_STATE, 2);
                std::sync::atomic::fence(Ordering::SeqCst);
                let _ = SetEvent(done_event);
                // The game is free to leave as soon as `done_event` is set;
                // read the exception details for the dialog before unmapping.
                dialog_requested.then(|| super::CrashDialogInfo {
                    crash_dir: crash_dir.to_path_buf(),
                    exception_code: read_shared_u32(shared, OFF_CODE),
                    exception_address: read_shared_u64(shared, OFF_ADDR),
                    thread_id: read_shared_u32(shared, OFF_TID),
                    dump_status: status,
                    dump_size: size,
                })
            };
            break;
        } else if wait == WAIT_OBJECT_0 + 1 {
            let shared = view as *mut CrashShared;
            unsafe {
                let _ = ResetEvent(hang_event);
            }
            let seq = read_shared_u32(shared, OFF_HANG_SEQ);
            let hang_temp = wide_path(&crash_dir.join(format!("hang-{seq}-helper.tmp")));
            let hang_final = wide_path(&crash_dir.join(format!("hang-{seq}.dmp")));
            let (status, flags, error, size) =
                write_helper_minidump(&hang_temp, &hang_final, process, parent_pid);
            let dialog_requested = read_shared_u32(shared, OFF_DIALOG) != 0;
            unsafe {
                write_shared_i32(shared, OFF_HANG_STATUS, status);
                write_shared_u32(shared, OFF_HANG_FLAGS, flags);
                write_shared_u32(shared, OFF_HANG_ERROR, error);
                write_shared_u64(shared, OFF_HANG_SIZE, size);
                std::sync::atomic::fence(Ordering::SeqCst);
                let _ = SetEvent(hang_done_event);
            }
            if dialog_requested {
                let (kind, stalled_s) =
                    read_hang_metadata(&crash_dir.join(format!("hang-{seq}.txt")));
                show_hang_dialog(&super::HangDialogInfo {
                    crash_dir: crash_dir.to_path_buf(),
                    sequence: seq,
                    kind,
                    stalled_s,
                    dump_status: status,
                    dump_size: size,
                });
            }
        } else if wait == WAIT_OBJECT_0 + 2 {
            let shared = view as *mut CrashShared;
            let mut exit_code = 0u32;
            let got_exit = unsafe { GetExitCodeProcess(process, &mut exit_code) } != 0;
            let state = read_shared_u32(shared, OFF_STATE);
            let dialog_requested = read_shared_u32(shared, OFF_DIALOG) != 0;
            // A fast-fail (notably Rust's `std::process::abort()`) terminates
            // without dispatching VEH/SEH or UCRT's SIGABRT handler, so no
            // in-process handler ran and the report still says `running`.
            // Record what the exit status proves; the process memory is gone,
            // so this path cannot write a minidump.
            if got_exit && state != 2 && is_fatal_exit_code(exit_code) {
                dialog = record_helper_abrupt_exit(crash_dir, exit_code, dialog_requested);
            }
            break;
        } else {
            break;
        }
    }
    unsafe {
        let _ = CloseHandle(process);
        let _ = UnmapViewOfFile(view);
        close_handles(&[
            mapping,
            signal_event,
            done_event,
            hang_event,
            hang_done_event,
        ]);
    }
    if let Some(info) = dialog {
        show_dialog(&info);
    }
    0
}

/// Exit codes that mean the process died from a fatal fault or fast-fail even
/// when none of the in-process hooks observed it.
fn is_fatal_exit_code(code: u32) -> bool {
    is_fatal_exception(code)
        || matches!(
            code,
            0xC000_0374 // STATUS_HEAP_CORRUPTION
                | 0xC000_0409 // STATUS_STACK_BUFFER_OVERRUN / Rust abort fast-fail
                | 0xC000_0602 // STATUS_FAIL_FAST_EXCEPTION
        )
}

/// A panic record alone does not mean the player saw a window: the panic hook
/// writes `event=panic` for worker-thread panics too, while only a main-thread
/// (or re-raised) panic shows the fatal box and records `panic_notified=true`.
/// A worker panic followed by a fatal exit must still get this fallback report
/// and its crash dialog.
fn panic_notification_already_shown(report: &str) -> bool {
    report
        .lines()
        .any(|line| line.trim_end_matches('\r').trim() == "panic_notified=true")
}

/// Best-effort fallback report when the helper sees its parent terminate with
/// a fatal exit code and no in-process handler wrote a crash report. Returns
/// the crash dialog payload when the player should be told.
fn record_helper_abrupt_exit(
    crash_dir: &Path,
    exit_code: u32,
    dialog_requested: bool,
) -> Option<super::CrashDialogInfo> {
    let existing = super::read_text_file(crash_dir, "report.txt").unwrap_or_default();
    if existing.contains("event=native-crash")
        || existing.contains("event=native-fastfail")
        || existing.contains("event=native-abrupt-exit")
        || panic_notification_already_shown(&existing)
    {
        return None;
    }
    let (event, reason) = if matches!(exit_code, 0xC000_0409 | 0xC000_0602) {
        (
            "native-fastfail",
            "fast-fail bypassed in-process exception handlers",
        )
    } else {
        (
            "native-abrupt-exit",
            "the process exited with a fatal status before a dump was written",
        )
    };
    let event_line = format!("event={event} code=0x{exit_code:08x} addr=0x0 tid=0\n");
    let report_text =
        format!("status=crash\n{event_line}dump_status=unavailable reason={reason}\n");
    let _ = super::append_text_file(crash_dir, "report.txt", report_text.as_bytes());
    let _ = super::append_text_file(crash_dir, "signal.txt", event_line.as_bytes());
    dialog_requested.then(|| super::CrashDialogInfo {
        crash_dir: crash_dir.to_path_buf(),
        exception_code: exit_code,
        exception_address: 0,
        thread_id: 0,
        dump_status: -1,
        dump_size: 0,
    })
}

/// Read the stall kind and duration already written by the watchdog into
/// `hang-<seq>.txt`. Missing or malformed metadata must not block the window.
fn read_hang_metadata(path: &Path) -> (String, f64) {
    let Some(text) = super::read_plain_text(path, super::MAX_CRASH_TEXT_BYTES) else {
        return ("unknown".to_owned(), 0.0);
    };
    let mut kind = None;
    let mut stalled_s = None;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(value) = line.strip_prefix("kind=") {
            let value = value.trim();
            if !value.is_empty() {
                kind = Some(value.to_owned());
            }
        } else if let Some(value) = line.strip_prefix("stalled_s=") {
            if let Ok(seconds) = value.trim().parse::<f64>()
                && seconds.is_finite()
                && seconds >= 0.0
            {
                stalled_s = Some(seconds);
            }
        }
    }
    (
        kind.unwrap_or_else(|| "unknown".to_owned()),
        stalled_s.unwrap_or(0.0),
    )
}

/// Parse `--crash-helper <pid> <crash-dir>` from the helper invocation. A
/// recognized helper flag with missing or invalid arguments returns
/// `Some(Err(()))`, so it can never fall through to a normal game launch.
fn parse_helper_args(
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Option<Result<(u32, std::path::PathBuf), ()>> {
    if args.next()?.to_str()? != "--crash-helper" {
        return None;
    }
    let Some(pid) = args
        .next()
        .and_then(|arg| arg.to_str().and_then(|text| text.parse::<u32>().ok()))
    else {
        return Some(Err(()));
    };
    let Some(dir) = args.next() else {
        return Some(Err(()));
    };
    Some(Ok((pid, std::path::PathBuf::from(dir))))
}

pub fn helper_request_from_args() -> Option<Result<(u32, std::path::PathBuf), ()>> {
    parse_helper_args(std::env::args_os().skip(1))
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    /// `MiniDumpWriteDump` suspends the other threads of the dumped process.
    /// The tests that dump this test process (in-process or through the
    /// helper) must not overlap or two calls can deadlock each other.
    static MINIDUMP_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn serialize_minidump_test() -> std::sync::MutexGuard<'static, ()> {
        MINIDUMP_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn shared_memory_offsets_match_the_raw_accessors() {
        assert_eq!(std::mem::offset_of!(CrashShared, state), OFF_STATE);
        assert_eq!(std::mem::offset_of!(CrashShared, exception_code), OFF_CODE);
        assert_eq!(std::mem::offset_of!(CrashShared, tid), OFF_TID);
        assert_eq!(
            std::mem::offset_of!(CrashShared, exception_address),
            OFF_ADDR
        );
        assert_eq!(std::mem::offset_of!(CrashShared, dump_status), OFF_STATUS);
        assert_eq!(std::mem::offset_of!(CrashShared, dump_flags), OFF_FLAGS);
        assert_eq!(std::mem::offset_of!(CrashShared, last_error), OFF_ERROR);
        assert_eq!(std::mem::offset_of!(CrashShared, dump_size), OFF_SIZE);
        assert_eq!(std::mem::offset_of!(CrashShared, show_dialog), OFF_DIALOG);
        assert_eq!(
            std::mem::offset_of!(CrashShared, hang_status),
            OFF_HANG_STATUS
        );
        assert_eq!(
            std::mem::offset_of!(CrashShared, hang_flags),
            OFF_HANG_FLAGS
        );
        assert_eq!(
            std::mem::offset_of!(CrashShared, hang_error),
            OFF_HANG_ERROR
        );
        assert_eq!(std::mem::offset_of!(CrashShared, hang_seq), OFF_HANG_SEQ);
        assert_eq!(std::mem::offset_of!(CrashShared, hang_size), OFF_HANG_SIZE);
    }

    #[test]
    fn fatal_exception_classification_covers_native_faults_only() {
        for code in [
            0xC000_0005, // access violation
            0xC000_0006, // in-page error
            0xC000_001D, // illegal instruction
            0xC000_008C, // array bounds
            0xC000_0094, // integer divide by zero
            0xC000_0095, // integer overflow
            0xC000_0096, // privileged instruction
            0xC000_00FD, // stack overflow
        ] {
            assert!(is_fatal_exception(code), "fatal code {code:#x}");
        }
        for code in [
            0,
            0x8000_0003, // breakpoint
            0x8000_0004, // single step
            0xC000_0008, // invalid handle
            0xE06D_7363, // C++ exception
        ] {
            assert!(!is_fatal_exception(code), "non-fatal code {code:#x}");
        }
    }

    #[inline(never)]
    #[allow(unconditional_recursion)]
    fn overflow_stack(depth: u64) -> u64 {
        let mut block = [0u64; 512];
        block[0] = depth;
        std::hint::black_box(&mut block);
        overflow_stack(depth + 1) + block[0]
    }

    #[test]
    fn native_crash_child_entry() {
        let Ok(dir) = std::env::var("VERA20K_TEST_NATIVE_CRASH_CHILD") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let _ = MINIDUMP_PATH.set(wide_path(&dir.join("minidump.dmp")));
        let signal = open_append(&dir.join("signal.txt"), true).expect("signal handle");
        let report = open_append(&dir.join("report.txt"), false).expect("report handle");
        SIGNAL_HANDLE.store(signal as isize, Ordering::Release);
        REPORT_HANDLE.store(report as isize, Ordering::Release);
        install_handlers();
        match std::env::var("VERA20K_TEST_NATIVE_CRASH_MODE").as_deref() {
            Ok("stack-overflow") => {
                std::hint::black_box(overflow_stack(0));
            }
            Ok("worker-thread") => {
                let _ = std::thread::spawn(|| unsafe {
                    std::ptr::write_volatile(0x10 as *mut u8, 1);
                })
                .join();
            }
            Ok("abort") => std::process::abort(),
            Ok("c-abort") => unsafe {
                unsafe extern "C" {
                    fn abort() -> !;
                }
                abort();
            },
            #[cfg(target_env = "msvc")]
            Ok("seh-filter") => {
                let mut record = ExceptionRecord {
                    exception_code: 0xC000_0005,
                    exception_flags: 0,
                    exception_record: std::ptr::null_mut(),
                    exception_address: 0x1234 as *mut c_void,
                    number_parameters: 0,
                    exception_information: [0; 15],
                };
                let mut pointers = ExceptionPointers {
                    exception_record: &mut record,
                    context_record: std::ptr::null_mut(),
                };
                let handled = unsafe {
                    _seh_filter_exe(0xC000_0005, &mut pointers as *mut ExceptionPointers)
                };
                let _ = std::fs::write(dir.join("seh-filter-return.txt"), handled.to_string());
            }
            _ => unsafe {
                std::ptr::write_volatile(0x10 as *mut u8, 1);
            },
        }
        std::process::exit(0);
    }

    fn native_crash_child(mode: Option<&str>) -> (bool, String, String, u64, String) {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-native-crash-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = std::env::current_exe().unwrap();
        let mut command = std::process::Command::new(exe);
        command
            .args([
                "--exact",
                "util::crash::windows::tests::native_crash_child_entry",
                "--nocapture",
            ])
            .env("VERA20K_TEST_NATIVE_CRASH_CHILD", &dir);
        if let Some(mode) = mode {
            command.env("VERA20K_TEST_NATIVE_CRASH_MODE", mode);
        }
        let mut child = command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn native crash child");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("native crash child did not exit");
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let signal = std::fs::read_to_string(dir.join("signal.txt")).unwrap_or_default();
        let report = std::fs::read_to_string(dir.join("report.txt")).unwrap_or_default();
        let filter_return =
            std::fs::read_to_string(dir.join("seh-filter-return.txt")).unwrap_or_default();
        let dump = dir.join("minidump.dmp");
        let dump_size = std::fs::metadata(&dump).map_or(0, |meta| meta.len());
        std::fs::remove_dir_all(&dir).unwrap();
        (status.success(), signal, report, dump_size, filter_return)
    }

    #[cfg(target_env = "msvc")]
    #[test]
    fn seh_filter_exe_captures_fatal_faults_at_the_unhandled_stage() {
        let (success, signal, report, dump_size, filter_return) =
            native_crash_child(Some("seh-filter"));
        assert!(success, "synthetic filter call should return cleanly");
        assert_eq!(filter_return, "1", "fatal code must be handled");
        assert!(
            signal.starts_with("event=native-crash code=0xc0000005 "),
            "signal.txt: {signal:?}"
        );
        assert!(
            report.contains("status=crash\nevent=native-crash code=0xc0000005 "),
            "report.txt: {report:?}"
        );
        assert!(
            report.contains("dump_status=ok (in-process best-effort fallback"),
            "report.txt: {report:?}"
        );
        assert!(dump_size > 0, "minidump.dmp was not written");
    }

    #[test]
    fn native_crash_capture_captures_worker_threads_through_the_vectored_handler() {
        let (success, signal, report, dump_size, _) = native_crash_child(Some("worker-thread"));
        assert!(!success, "child unexpectedly exited cleanly");
        assert!(
            signal.starts_with("event=native-crash code=0xc0000005 "),
            "signal.txt: {signal:?}"
        );
        assert!(
            report.contains("status=crash\nevent=native-crash code=0xc0000005 "),
            "report.txt: {report:?}"
        );
        assert!(
            report.contains("dump_status=ok (in-process best-effort fallback"),
            "report.txt: {report:?}"
        );
        assert!(dump_size > 0, "minidump.dmp was not written");
    }

    #[test]
    fn c_abort_reaches_signal_handler() {
        let (success, signal, report, dump_size, _) = native_crash_child(Some("c-abort"));
        assert!(!success, "c abort child unexpectedly exited cleanly");
        assert!(
            signal.starts_with("event=native-crash code=0xc0000409 "),
            "signal.txt: {signal:?}"
        );
        assert!(report.contains("status=crash\n"), "report.txt: {report:?}");
        assert!(dump_size > 0, "minidump.dmp was not written");
    }

    #[test]
    fn helper_records_a_fastfail_exit_without_an_in_process_dump() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-fastfail-reports-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("report.txt"), "status=running\nevent=running\n").unwrap();
        assert!(is_fatal_exit_code(0xC000_0409));
        assert!(is_fatal_exit_code(0xC000_0602));
        assert!(is_fatal_exit_code(0xC000_0005));
        assert!(!is_fatal_exit_code(0));
        assert!(!is_fatal_exit_code(1));

        let info = record_helper_abrupt_exit(&dir, 0xC000_0409, true).expect("dialog info");
        assert_eq!(info.exception_code, 0xC000_0409);
        assert_eq!(info.dump_status, -1);
        let report = std::fs::read_to_string(dir.join("report.txt")).unwrap();
        assert!(report.contains("status=crash\nevent=native-fastfail code=0xc0000409"));
        assert!(report.contains("dump_status=unavailable reason=fast-fail"));
        let signal = std::fs::read_to_string(dir.join("signal.txt")).unwrap();
        assert!(signal.contains("event=native-fastfail code=0xc0000409"));
        assert!(record_helper_abrupt_exit(&dir, 0xC000_0409, true).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn helper_reports_fatal_exit_after_an_unnotified_worker_panic() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-fastfail-worker-panic-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("report.txt"),
            "status=panic\nevent=panic dump_status=skipped: rust panic\npanic_notified=false\n",
        )
        .unwrap();

        let info = record_helper_abrupt_exit(&dir, 0xC000_0409, true).expect("dialog info");
        assert_eq!(info.exception_code, 0xC000_0409);
        let report = std::fs::read_to_string(dir.join("report.txt")).unwrap();
        assert!(report.contains("event=panic"));
        assert!(report.contains("status=crash\nevent=native-fastfail code=0xc0000409"));
        let signal = std::fs::read_to_string(dir.join("signal.txt")).unwrap();
        assert!(signal.contains("event=native-fastfail code=0xc0000409"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn helper_does_not_duplicate_an_already_shown_panic_dialog() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-fastfail-notified-panic-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("report.txt"),
            "status=panic\nevent=panic dump_status=skipped: rust panic\npanic_notified=true\n",
        )
        .unwrap();

        assert!(record_helper_abrupt_exit(&dir, 0xC000_0409, true).is_none());
        let report = std::fs::read_to_string(dir.join("report.txt")).unwrap();
        assert!(!report.contains("event=native-fastfail"));
        assert!(!dir.join("signal.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn native_crash_capture_handles_stack_overflow() {
        let (success, signal, report, dump_size, _) = native_crash_child(Some("stack-overflow"));
        assert!(!success, "child unexpectedly exited cleanly");
        assert!(
            signal.starts_with("event=native-crash code=0xc00000fd "),
            "signal.txt: {signal:?}"
        );
        assert!(
            report.contains("status=crash\nevent=native-crash code=0xc00000fd "),
            "report.txt: {report:?}"
        );
        assert!(dump_size > 0, "minidump.dmp was not written");
    }

    #[test]
    fn malformed_crash_helper_invocation_never_falls_back_to_a_normal_launch() {
        let args = |items: &[&str]| {
            items
                .iter()
                .map(|item| std::ffi::OsString::from(*item))
                .collect::<Vec<_>>()
                .into_iter()
        };
        assert!(parse_helper_args(args(&["--some-option"])).is_none());
        assert!(matches!(
            parse_helper_args(args(&["--crash-helper"])),
            Some(Err(()))
        ));
        assert!(matches!(
            parse_helper_args(args(&["--crash-helper", "not-a-pid", "dir"])),
            Some(Err(()))
        ));
        assert!(matches!(
            parse_helper_args(args(&["--crash-helper", "42"])),
            Some(Err(()))
        ));
        let parsed = parse_helper_args(args(&["--crash-helper", "42", "crash-dir"]))
            .expect("recognized helper invocation")
            .expect("valid helper arguments");
        assert_eq!(parsed.0, 42);
        assert_eq!(parsed.1, Path::new("crash-dir"));
    }

    #[test]
    fn in_process_minidump_writes_a_bounded_file() {
        let _serial = serialize_minidump_test();
        let dir = std::env::temp_dir().join(format!(
            "vera20k-minidump-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("minidump.dmp");
        let wide = wide_path(&path);
        let (status, _flags, error, size) = unsafe {
            write_minidump_to(
                &wide,
                GetCurrentProcess(),
                GetCurrentProcessId(),
                std::ptr::null_mut(),
            )
        };
        assert!(
            status == 1 || status == 2,
            "MiniDumpWriteDump failed: status={status} error={error}"
        );
        assert!(size > 0);
        assert!(size <= super::super::MAX_MINIDUMP_BYTES);
        assert_eq!(size, std::fs::metadata(&path).unwrap().len());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn write_test_dump_bytes(handle: *mut c_void, bytes: &[u8]) {
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                handle,
                bytes.as_ptr(),
                bytes.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        assert!(ok != 0 && written == bytes.len() as u32);
    }

    #[test]
    fn failed_rich_dump_is_retried_compact() {
        let _serial = serialize_minidump_test();
        let dir = std::env::temp_dir().join(format!(
            "vera20k-minidump-retry-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("minidump.dmp");
        let wide = wide_path(&path);
        let passes = std::cell::Cell::new(0u32);
        let (status, flags, error, size) = unsafe {
            write_minidump_with(&wide, std::ptr::null_mut(), |file, flags, _| {
                let pass = passes.get();
                passes.set(pass + 1);
                match pass {
                    0 => {
                        assert_eq!(flags, MINIDUMP_RICH_FLAGS);
                        write_test_dump_bytes(file, b"partial rich dump");
                        SetLastError(0x8007_012B);
                        0
                    }
                    1 => {
                        assert_eq!(flags, MINIDUMP_COMPACT_FLAGS);
                        write_test_dump_bytes(file, b"compact");
                        1
                    }
                    _ => panic!("unexpected dump pass"),
                }
            })
        };
        assert_eq!(passes.get(), 2);
        assert_eq!(
            (status, flags, error, size),
            (2, MINIDUMP_COMPACT_FLAGS, 0, 7)
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"compact");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn two_failed_dump_passes_report_the_rich_error() {
        let _serial = serialize_minidump_test();
        let dir = std::env::temp_dir().join(format!(
            "vera20k-minidump-both-fail-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("minidump.dmp");
        let wide = wide_path(&path);
        let passes = std::cell::Cell::new(0u32);
        let (status, flags, error, size) = unsafe {
            write_minidump_with(&wide, std::ptr::null_mut(), |file, _flags, _| {
                let pass = passes.get();
                passes.set(pass + 1);
                write_test_dump_bytes(file, b"incomplete");
                SetLastError(if pass == 0 { 0x8007_012B } else { 5 });
                0
            })
        };
        assert_eq!(passes.get(), 2);
        assert_eq!(
            (status, flags, error, size),
            (-1, MINIDUMP_RICH_FLAGS, 0x8007_012B, 0)
        );
        assert!(!path.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crash_helper_timeout_fallback_uses_a_separate_dump_file() {
        assert_eq!(fallback_dump_filename(false), "minidump.dmp");
        assert_eq!(fallback_dump_filename(true), "minidump-fallback.dmp");
        assert_ne!(
            fallback_dump_filename(true),
            fallback_dump_filename(false),
            "a late helper rename must not overwrite the in-process timeout dump"
        );
    }

    #[test]
    fn timeout_fallback_writes_only_the_separate_dump_file() {
        let _serial = serialize_minidump_test();
        let dir = std::env::temp_dir().join(format!(
            "vera20k-timeout-fallback-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let fallback = dir.join("minidump-fallback.dmp");
        FALLBACK_MINIDUMP_PATH
            .set(wide_path(&fallback))
            .expect("fallback minidump path is set once in this test process");
        let (status, _flags, error, size) = unsafe { write_minidump_fallback(true) };
        assert!(
            status == 1 || status == 2,
            "MiniDumpWriteDump failed: status={status} error={error}"
        );
        assert!(size > 0);
        assert_eq!(std::fs::metadata(&fallback).unwrap().len(), size);
        assert!(
            !dir.join("minidump.dmp").exists(),
            "the timeout fallback must not target the helper dump name"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hang_timeout_disables_helper_and_next_request_uses_in_process() {
        let _serial = serialize_minidump_test();
        let dir = std::env::temp_dir().join(format!(
            "vera20k-hang-timeout-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut shared = Box::new(unsafe { std::mem::zeroed::<CrashShared>() });
        let hang_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
        let hang_done_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
        assert!(!hang_event.is_null() && !hang_done_event.is_null());
        let channel = HangHelperChannel {
            view: &mut *shared as *mut CrashShared,
            hang_event,
            hang_done_event,
        };
        let disabled = AtomicBool::new(false);
        let timed_out = request_hang_dump_locked(&dir, 1, 40, Some(channel), &disabled);
        assert!(
            timed_out.starts_with("failed reason=helper timeout"),
            "unexpected status: {timed_out}"
        );
        assert!(timed_out.contains("helper disabled for later hang dumps"));
        assert!(disabled.load(Ordering::Acquire));
        assert!(
            !dir.join("hang-1.dmp").exists(),
            "a timed-out helper request must not be raced in-process"
        );

        let next = request_hang_dump_locked(&dir, 2, 40, None, &disabled);
        assert!(
            next.starts_with("ok (in-process best-effort fallback"),
            "unexpected next status: {next}"
        );
        assert!(dir.join("hang-2.dmp").is_file());

        unsafe {
            let _ = CloseHandle(hang_event);
            let _ = CloseHandle(hang_done_event);
        }
        drop(shared);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn append_handle_keeps_existing_report_text() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-append-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("report.txt");
        std::fs::write(&path, b"header\n").unwrap();
        let handle = open_append(&path, false).expect("open report for append");
        write_raw(Some(handle), b"first\n");
        write_raw(Some(handle), b"second\n");
        unsafe {
            let _ = FlushFileBuffers(handle);
            let _ = CloseHandle(handle);
        }
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "header\nfirst\nsecond\n"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn plain_file_handle_refuses_directories_and_symlinks() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-open-plain-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let subdir = dir.join("subdir");
        std::fs::create_dir(&subdir).unwrap();
        let wide_subdir = wide_path(&subdir);
        assert!(unsafe { open_plain_file_handle(&wide_subdir, GENERIC_WRITE, true) }.is_err());

        let outside = dir.join("outside.txt");
        std::fs::write(&outside, b"keep me").unwrap();
        let link = dir.join("report.txt");
        if std::os::windows::fs::symlink_file(&outside, &link).is_ok() {
            let wide_link = wide_path(&link);
            assert!(
                unsafe {
                    open_plain_file_handle(&wide_link, GENERIC_WRITE | FILE_APPEND_DATA, true)
                }
                .is_err()
            );
            assert!(open_append(&link, false).is_none());
            assert!(
                std::fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(std::fs::read(&outside).unwrap(), b"keep me");
        }

        let regular = dir.join("regular.txt");
        std::fs::write(&regular, b"old").unwrap();
        let handle = open_append(&regular, false).expect("open regular file");
        write_raw(Some(handle), b"+new");
        unsafe {
            let _ = FlushFileBuffers(handle);
            let _ = CloseHandle(handle);
        }
        assert_eq!(std::fs::read_to_string(&regular).unwrap(), "old+new");

        let handle = open_append(&regular, true).expect("open regular file");
        write_raw(Some(handle), b"fresh");
        unsafe {
            let _ = FlushFileBuffers(handle);
            let _ = CloseHandle(handle);
        }
        assert_eq!(std::fs::read_to_string(&regular).unwrap(), "fresh");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crash_helper_child_entry() {
        let Ok(spec) = std::env::var("VERA20K_TEST_CRASH_HELPER_CHILD") else {
            return;
        };
        let (pid, dir) = spec.split_once('|').expect("pid|dir");
        let marker =
            std::env::var_os("VERA20K_TEST_CRASH_HELPER_DIALOG").map(std::path::PathBuf::from);
        let mut show_dialog = |info: &crate::util::crash::CrashDialogInfo| {
            if let Some(marker) = &marker {
                let text = format!(
                    "{}|{:08x}|{:x}|{}|{}|{}",
                    info.crash_dir.display(),
                    info.exception_code,
                    info.exception_address,
                    info.thread_id,
                    info.dump_status,
                    info.dump_size
                );
                let _ = std::fs::write(marker, text);
            }
        };
        let hang_marker =
            std::env::var_os("VERA20K_TEST_CRASH_HELPER_HANG_DIALOG").map(std::path::PathBuf::from);
        let mut show_hang_dialog = |info: &crate::util::crash::HangDialogInfo| {
            if let Some(marker) = &hang_marker {
                let text = format!(
                    "{}|{}|{}|{:.1}|{}|{}",
                    info.crash_dir.display(),
                    info.sequence,
                    info.kind,
                    info.stalled_s,
                    info.dump_status,
                    info.dump_size
                );
                let _ = std::fs::write(marker, text);
            }
        };
        let code = run_helper(
            pid.parse().expect("parent pid"),
            Path::new(dir),
            &mut show_dialog,
            &mut show_hang_dialog,
        );
        std::process::exit(code);
    }

    #[test]
    fn helper_process_writes_a_minidump_through_the_shared_protocol() {
        let _serial = serialize_minidump_test();
        let dir = std::env::temp_dir().join(format!(
            "vera20k-helper-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let pid = unsafe { GetCurrentProcessId() };
        let (shm_name, signal_name, done_name, hang_name, hang_done_name) = shared_names(pid);
        let mapping = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null_mut(),
                PAGE_READWRITE,
                0,
                CRASH_SHARED_SIZE as u32,
                shm_name.as_ptr(),
            )
        };
        assert!(!mapping.is_null());
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, CRASH_SHARED_SIZE) };
        assert!(!view.is_null());
        let signal_event =
            unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, signal_name.as_ptr()) };
        let done_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, done_name.as_ptr()) };
        let hang_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, hang_name.as_ptr()) };
        let hang_done_event =
            unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, hang_done_name.as_ptr()) };
        assert!(
            !signal_event.is_null()
                && !done_event.is_null()
                && !hang_event.is_null()
                && !hang_done_event.is_null()
        );

        let marker = dir.join("dialog.txt");
        let hang_marker = dir.join("hang-dialog.txt");
        std::fs::write(
            dir.join("hang-7.txt"),
            "status=hang\nkind=main-loop/other\nstalled_s=10.9\n",
        )
        .unwrap();
        let exe = std::env::current_exe().unwrap();
        let mut child = std::process::Command::new(exe)
            .args([
                "--exact",
                "util::crash::windows::tests::crash_helper_child_entry",
                "--nocapture",
            ])
            .env(
                "VERA20K_TEST_CRASH_HELPER_CHILD",
                format!("{}|{}", pid, dir.display()),
            )
            .env("VERA20K_TEST_CRASH_HELPER_DIALOG", &marker)
            .env("VERA20K_TEST_CRASH_HELPER_HANG_DIALOG", &hang_marker)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn helper test process");

        let shared = view as *mut CrashShared;
        unsafe {
            (*shared).magic = CRASH_SHARED_MAGIC;
            (*shared).state = 0;
            write_shared_u32(shared, OFF_HANG_SEQ, 7);
            write_shared_i32(shared, OFF_HANG_STATUS, 0);
            write_shared_u32(shared, OFF_HANG_FLAGS, 0);
            write_shared_u32(shared, OFF_HANG_ERROR, 0);
            write_shared_u64(shared, OFF_HANG_SIZE, 0);
            write_shared_u32(shared, OFF_DIALOG, 1);
            std::sync::atomic::fence(Ordering::SeqCst);
            let _ = SetEvent(hang_event);
        }
        let hang_waited = unsafe { WaitForSingleObject(hang_done_event, 15_000) };
        let hang_status = read_shared_i32(shared, OFF_HANG_STATUS);
        let hang_size = read_shared_u64(shared, OFF_HANG_SIZE);
        let hang_dump = dir.join("hang-7.dmp");
        assert!(
            hang_waited == WAIT_OBJECT_0 && (hang_status == 1 || hang_status == 2),
            "helper did not finish a hang dump: wait={hang_waited} status={hang_status}"
        );
        assert!(hang_dump.is_file());
        assert_eq!(std::fs::metadata(&hang_dump).unwrap().len(), hang_size);
        assert!(!dir.join("hang-7-helper.tmp").exists());
        let hang_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !hang_marker.is_file() && std::time::Instant::now() < hang_deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let hang_dialog = std::fs::read_to_string(&hang_marker).unwrap_or_default();
        assert_eq!(
            hang_dialog,
            format!(
                "{}|7|main-loop/other|10.9|{hang_status}|{hang_size}",
                dir.display()
            ),
            "the helper hang callback did not receive the hang dump details"
        );

        unsafe {
            write_shared_u32(shared, OFF_CODE, 0xC000_0005);
            write_shared_u32(shared, OFF_TID, current_tid() as u32);
            write_shared_u64(shared, OFF_ADDR, 0x1234);
            write_shared_i32(shared, OFF_STATUS, 0);
            write_shared_u32(shared, OFF_STATE, 1);
            std::sync::atomic::fence(Ordering::SeqCst);
            let _ = SetEvent(signal_event);
        }
        let waited = unsafe { WaitForSingleObject(done_event, 15_000) };
        let status = if waited == WAIT_OBJECT_0 {
            read_shared_i32(shared, OFF_STATUS)
        } else {
            -1
        };
        let size = read_shared_u64(shared, OFF_SIZE);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !marker.is_file() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let dialog = std::fs::read_to_string(&marker).unwrap_or_default();
        let _ = child.kill();
        let _ = child.wait();
        unsafe {
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(mapping);
            let _ = CloseHandle(signal_event);
            let _ = CloseHandle(done_event);
            let _ = CloseHandle(hang_event);
            let _ = CloseHandle(hang_done_event);
        }
        let dump = dir.join("minidump.dmp");
        assert!(
            waited == WAIT_OBJECT_0 && (status == 1 || status == 2),
            "helper did not finish a dump: wait={waited} status={status}"
        );
        assert!(dump.is_file());
        assert_eq!(std::fs::metadata(&dump).unwrap().len(), size);
        assert!(!dir.join("minidump-helper.tmp").exists());
        assert_eq!(
            dialog,
            format!(
                "{}|c0000005|1234|{}|{status}|{size}",
                dir.display(),
                current_tid() as u32
            ),
            "the helper dialog callback did not receive the crash and dump details"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn helper_reports_an_unopenable_parent_instead_of_waiting_forever() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-helper-fail-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let pid = u32::MAX - (std::process::id() % 10_000 + 1);
        let (shm_name, signal_name, done_name, hang_name, hang_done_name) = shared_names(pid);
        let mapping = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null_mut(),
                PAGE_READWRITE,
                0,
                CRASH_SHARED_SIZE as u32,
                shm_name.as_ptr(),
            )
        };
        let signal_event =
            unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, signal_name.as_ptr()) };
        let done_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, done_name.as_ptr()) };
        let hang_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, hang_name.as_ptr()) };
        let hang_done_event =
            unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, hang_done_name.as_ptr()) };
        assert!(
            !mapping.is_null()
                && !signal_event.is_null()
                && !done_event.is_null()
                && !hang_event.is_null()
                && !hang_done_event.is_null()
        );

        let (sender, receiver) = std::sync::mpsc::channel();
        let crash_dir = dir.clone();
        let handle = std::thread::spawn(move || {
            let _ = sender.send(run_helper(pid, &crash_dir, &mut |_| {}, &mut |_| {}));
        });
        let code = receiver
            .recv_timeout(std::time::Duration::from_secs(3))
            .expect("helper must report a failed OpenProcess instead of blocking");
        assert_eq!(code, 2);
        handle.join().unwrap();
        unsafe {
            assert_eq!(WaitForSingleObject(done_event, 0), WAIT_OBJECT_0);
            let _ = CloseHandle(mapping);
            let _ = CloseHandle(signal_event);
            let _ = CloseHandle(done_event);
            let _ = CloseHandle(hang_event);
            let _ = CloseHandle(hang_done_event);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn named_shared_memory_opens_with_the_map_view_access() {
        let name = wide(&format!(
            "Local\\VERA20K-crash-test-shm-{}",
            std::process::id()
        ));
        let mapping = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null_mut(),
                PAGE_READWRITE,
                0,
                CRASH_SHARED_SIZE as u32,
                name.as_ptr(),
            )
        };
        assert!(!mapping.is_null());
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, CRASH_SHARED_SIZE) };
        assert!(!view.is_null(), "MapViewOfFile failed: {}", unsafe {
            GetLastError()
        });
        unsafe {
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(mapping);
        }
    }
}
