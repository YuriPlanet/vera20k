//! Retail single-instance startup gate.
//!
//! Native `WinMain` creates a named mutex before it creates a window. When the
//! name is already taken it raises and restores the window the first copy owns,
//! closes its own handle, logs, and returns without ever creating a second
//! window. Two live copies would otherwise both write `VERA.INI` on quit —
//! the coherent `[Options]`/`[Video]`/`[Audio]` profile and the `[Skirmish]`
//! snapshot are whole-key overwrites, so the copy that quits second silently
//! discards everything the first one saved.
//!
//! ## Dependency rules
//! - Part of util/ — no dependencies on game modules.

/// Name of the process-wide gate.
///
/// Native uses a fixed GUID string as both the mutex name and its window class
/// name. VERA deliberately uses its own name: a retail `gamemd.exe` running
/// side by side is the reference this engine is compared against, and sharing
/// the native name would make either process treat the other as a second copy
/// of itself. VERA-internal deviation; the native gate's shape is unchanged.
#[cfg(windows)]
const INSTANCE_MUTEX_NAME: &str = "VERA20K-SINGLE-INSTANCE";

/// `ERROR_ALREADY_EXISTS` — the only status native treats as "another copy owns
/// the gate". Every other failure falls through into a normal launch.
#[cfg(any(windows, test))]
const ERROR_ALREADY_EXISTS: u32 = 0xb7;

/// `SW_RESTORE` — un-minimises the existing window without changing its size.
#[cfg(windows)]
const SW_RESTORE: i32 = 9;

/// Outcome of the startup gate.
#[derive(Debug)]
pub enum SingleInstance {
    /// This process owns the gate. The guard must live as long as the process:
    /// dropping it releases the name and lets a second copy through.
    Acquired(InstanceGuard),
    /// Another copy already owns the gate and has been raised to the
    /// foreground. The caller must return without creating a window.
    AlreadyRunning,
}

/// Holds the gate open for the lifetime of the process.
#[derive(Debug)]
pub struct InstanceGuard {
    #[cfg(windows)]
    handle: *mut core::ffi::c_void,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.handle.is_null() {
            // SAFETY: `handle` came from a successful CreateMutexW in
            // `acquire`, is closed exactly once here, and is never duplicated.
            unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Whether `GetLastError` after the create call means another copy owns the
/// gate. Native compares against `ERROR_ALREADY_EXISTS` alone — any other
/// status, including an outright create failure, proceeds into a normal launch.
#[cfg(any(windows, test))]
fn another_copy_owns_gate(last_error: u32) -> bool {
    last_error == ERROR_ALREADY_EXISTS
}

/// Encode a NUL-terminated UTF-16 string for the wide Win32 entry points.
#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
#[cfg(windows)]
const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;
#[cfg(any(windows, test))]
const ERROR_LOCK_VIOLATION: u32 = 33;

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct LockOverlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: *mut core::ffi::c_void,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(
        attributes: *const core::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> *mut core::ffi::c_void;
    fn GetLastError() -> u32;
    fn CloseHandle(object: *mut core::ffi::c_void) -> i32;
    fn LockFileEx(
        file: *mut core::ffi::c_void,
        flags: u32,
        reserved: u32,
        bytes_low: u32,
        bytes_high: u32,
        overlapped: *mut LockOverlapped,
    ) -> i32;
    fn UnlockFileEx(
        file: *mut core::ffi::c_void,
        reserved: u32,
        bytes_low: u32,
        bytes_high: u32,
        overlapped: *mut LockOverlapped,
    ) -> i32;
}

/// Holds `logs/ra2.lock` for the lifetime of the main game process.
///
/// Unlike the Windows-only named mutex [`acquire`] this is a real file lock on
/// every desktop platform, so it also protects development copies on Linux and
/// macOS. The hidden map-picture helper and automation capture modes do not
/// take it.
#[derive(Debug)]
pub struct LogLock {
    #[cfg(any(all(unix, not(target_os = "horizon")), windows))]
    file: std::fs::File,
}

impl Drop for LogLock {
    fn drop(&mut self) {
        #[cfg(all(unix, not(target_os = "horizon")))]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: the descriptor belongs to `self.file` and is open here.
            unsafe {
                let _ = libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: the handle is the open file's handle; the overlapped
            // structure is stack-owned for this synchronous unlock.
            unsafe {
                let handle = self.file.as_raw_handle() as *mut core::ffi::c_void;
                let mut overlapped = LockOverlapped::default();
                let _ = UnlockFileEx(handle, 0, u32::MAX, u32::MAX, &mut overlapped);
            }
        }
        #[cfg(not(any(all(unix, not(target_os = "horizon")), windows)))]
        {
            let _ = self;
        }
    }
}

/// Acquire the main game's exclusive `logs/ra2.lock`.
///
/// Returns an `io::ErrorKind::WouldBlock` error when another copy holds the
/// lock. This is a non-blocking lock: startup never waits for the other copy.
#[cfg(any(all(unix, not(target_os = "horizon")), windows))]
pub fn acquire_log_lock(log_dir: &std::path::Path) -> std::io::Result<LogLock> {
    use std::fs::OpenOptions;
    let path = log_dir.join("ra2.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    #[cfg(all(unix, not(target_os = "horizon")))]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: `file` owns the descriptor for the duration of the call.
        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if result != 0 {
            let error = std::io::Error::last_os_error();
            let kind = match error.raw_os_error() {
                Some(code) if code == libc::EWOULDBLOCK || code == libc::EAGAIN => {
                    std::io::ErrorKind::WouldBlock
                }
                _ => std::io::ErrorKind::Other,
            };
            return Err(std::io::Error::new(
                kind,
                format!("VERA20K is already running ({path:?}): {error}"),
            ));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        let handle = file.as_raw_handle() as *mut core::ffi::c_void;
        // SAFETY: `handle` is the open file's handle; `overlapped` is a valid
        // stack-owned structure and the call is synchronous.
        let result = unsafe {
            let mut overlapped = LockOverlapped::default();
            LockFileEx(
                handle,
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                0,
                u32::MAX,
                u32::MAX,
                &mut overlapped,
            )
        };
        if result == 0 {
            let error = std::io::Error::last_os_error();
            let kind = if error.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32) {
                std::io::ErrorKind::WouldBlock
            } else {
                std::io::ErrorKind::Other
            };
            return Err(std::io::Error::new(
                kind,
                format!("VERA20K is already running ({path:?}): {error}"),
            ));
        }
    }
    Ok(LogLock { file })
}

/// Non-desktop platforms (browser preview and Nintendo Switch) have no process file lock.
#[cfg(not(any(all(unix, not(target_os = "horizon")), windows)))]
pub fn acquire_log_lock(_log_dir: &std::path::Path) -> std::io::Result<LogLock> {
    Ok(LogLock {})
}

/// Raise an already-running copy's main window on Windows; no-op elsewhere.
pub fn raise_existing_window(window_title: &str) {
    #[cfg(windows)]
    {
        let title = wide(window_title);
        // SAFETY: a null class name matches any class; `title` is NUL-terminated
        // and outlives the call. A null result means no such window, which is
        // tolerated by skipping the raise.
        unsafe {
            let existing = FindWindowW(std::ptr::null(), title.as_ptr());
            if !existing.is_null() {
                SetForegroundWindow(existing);
                ShowWindow(existing, SW_RESTORE);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window_title;
    }
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> *mut core::ffi::c_void;
    fn SetForegroundWindow(window: *mut core::ffi::c_void) -> i32;
    fn ShowWindow(window: *mut core::ffi::c_void, command: i32) -> i32;
}

/// Claim the startup gate, reproducing the native create/raise/bail sequence.
///
/// `window_title` is the title of the window a running copy owns, used to find
/// and raise it. Native calls `FindWindow` with its GUID *class* name; winit
/// registers its own window class, so the title is the available equivalent.
/// VERA-internal substitution; the native lookup key is a class name.
#[cfg(windows)]
pub fn acquire(window_title: &str) -> SingleInstance {
    let name = wide(INSTANCE_MUTEX_NAME);
    // SAFETY: a null security descriptor and a non-owning create are the
    // documented no-argument form; `name` outlives the call and is
    // NUL-terminated. GetLastError is read immediately, before any other call
    // on this thread can overwrite it — the same ordering native relies on.
    let (handle, last_error) = unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        (handle, GetLastError())
    };
    if !another_copy_owns_gate(last_error) {
        return SingleInstance::Acquired(InstanceGuard { handle });
    }

    // Native raises and restores the first copy's window before bailing, so a
    // second double-click behaves like "show me the game I already started".
    let title = wide(window_title);
    // SAFETY: a null class name matches any class; `title` is NUL-terminated
    // and outlives the call. A null result means no such window, which native
    // also tolerates by skipping the raise.
    unsafe {
        let existing = FindWindowW(std::ptr::null(), title.as_ptr());
        if !existing.is_null() {
            SetForegroundWindow(existing);
            ShowWindow(existing, SW_RESTORE);
        }
        if !handle.is_null() {
            CloseHandle(handle);
        }
    }
    SingleInstance::AlreadyRunning
}

/// The dedicated launcher creates this marker exclusively in a fresh profile.
/// Lock it before reading spawn.ini or writing any launch result. Never create
/// a lock in, or silently adopt, an existing ordinary settings directory.
#[cfg(any(windows, all(test, tests_util, not(target_arch = "wasm32"))))]
pub fn lock_isolated_spawn(
    requested: &std::path::Path,
    working: &std::path::Path,
) -> anyhow::Result<std::fs::File> {
    use anyhow::Context;

    anyhow::ensure!(
        requested.canonicalize()? == working.canonicalize()?,
        "isolated Spawn must run from its own settings directory"
    );
    let marker = super::file_system::regular_file(&requested.join(".vera20k-isolated-spawn"))
        .context("missing dedicated Spawn profile marker")?;
    marker
        .try_lock()
        .context("cannot lock isolated Spawn profile")?;
    Ok(marker)
}

/// Validate the actual, fully loaded settings destination, not the
/// preliminary INI discovery path. No migration may write to another root.
#[cfg(any(windows, all(test, tests_util, not(target_arch = "wasm32"))))]
pub fn validate_isolated_profile(
    config: &super::config::GameConfig,
    requested: &std::path::Path,
) -> anyhow::Result<()> {
    let directory = config.paths.settings_dir();
    let profile = super::config::profile_path(directory);
    let metadata = profile.symlink_metadata()?;
    anyhow::ensure!(
        metadata.is_file()
            && !super::file_system::is_link(&metadata)
            && directory.canonicalize()? == requested.canonicalize()?
            && config.paths.migration_source().is_none(),
        "isolated Spawn requires an existing independent VERA.INI, without profile redirects or migration"
    );
    Ok(())
}

/// Non-Windows hosts have no gate: the native mechanism is a Win32 named mutex
/// and retail ships only for Windows. Development builds on other targets are
/// deliberately ungated.
#[cfg(not(windows))]
pub fn acquire(_window_title: &str) -> SingleInstance {
    SingleInstance::Acquired(InstanceGuard {})
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn isolated_spawn_only_locks_marked_profiles_and_releases_on_drop() {
        let root = tempfile::tempdir().unwrap();
        let player = root.path().join("player");
        let observer = root.path().join("observer");
        for dir in [&player, &observer] {
            std::fs::create_dir(dir).unwrap();
            assert!(lock_isolated_spawn(dir, dir).is_err());
            assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);
            std::fs::write(dir.join(".vera20k-isolated-spawn"), []).unwrap();
        }
        assert!(lock_isolated_spawn(&player, &observer).is_err());
        let first = lock_isolated_spawn(&player, &player).unwrap();
        let _second = lock_isolated_spawn(&observer, &observer).unwrap();
        assert!(lock_isolated_spawn(&player.join("."), &player).is_err());
        drop(first);
        assert!(lock_isolated_spawn(&player, &player).is_ok());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn isolated_profile_rejects_resolved_redirect_and_retail_relocation() {
        use super::super::config::{GameConfig, profile_path};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let requested = root.join("requested");
        let redirected = root.join("redirected");
        let retail = root.join("retail");
        let platform = root.join("platform");
        for folder in [&requested, &redirected, &retail, &platform] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let game_ini = format!("[Paths]\nGameDir=\"{}\"\n", retail.display());
        std::fs::write(profile_path(&requested), &game_ini).unwrap();
        let cfg = GameConfig::for_installation(&requested, &platform).unwrap();
        validate_isolated_profile(&cfg, &requested).unwrap();
        std::fs::write(profile_path(&redirected), &game_ini).unwrap();
        std::fs::write(
            profile_path(&requested),
            format!("{game_ini}SettingsDir=\"{}\"\n", redirected.display()),
        )
        .unwrap();
        let cfg = GameConfig::for_installation(&requested, &platform).unwrap();
        assert_eq!(
            cfg.paths.settings_dir().canonicalize().unwrap(),
            redirected.canonicalize().unwrap()
        );
        assert!(validate_isolated_profile(&cfg, &requested).is_err());
        std::fs::write(profile_path(&retail), &game_ini).unwrap();
        std::fs::write(profile_path(&platform), &game_ini).unwrap();
        let cfg = GameConfig::for_installation(&retail, &platform).unwrap();
        assert_eq!(
            cfg.paths.settings_dir().canonicalize().unwrap(),
            platform.canonicalize().unwrap()
        );
        assert!(validate_isolated_profile(&cfg, &retail).is_err());
    }

    #[test]
    fn only_error_already_exists_reports_a_running_copy() {
        assert!(another_copy_owns_gate(ERROR_ALREADY_EXISTS));
        // Success, and every failure native does not test for, launch normally.
        assert!(!another_copy_owns_gate(0));
        assert!(!another_copy_owns_gate(5)); // ERROR_ACCESS_DENIED
        assert!(!another_copy_owns_gate(0xb6)); // adjacent status, not the gate
        assert!(!another_copy_owns_gate(0xb8));
    }

    #[test]
    fn log_lock_blocks_a_second_owner_until_released() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-lock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let first = acquire_log_lock(&dir).expect("first owner takes the lock");
        let second = acquire_log_lock(&dir).expect_err("second owner must be refused");
        assert_eq!(second.kind(), std::io::ErrorKind::WouldBlock);
        drop(first);
        let _third = acquire_log_lock(&dir).expect("released lock can be taken again");
        drop(_third);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
