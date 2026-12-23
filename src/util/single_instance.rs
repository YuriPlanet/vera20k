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
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(
        attributes: *const core::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> *mut core::ffi::c_void;
    fn GetLastError() -> u32;
    fn CloseHandle(object: *mut core::ffi::c_void) -> i32;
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

/// A separate lock for the actual writable settings directory. It also
/// protects normal launches from explicitly isolated Spawn processes.
#[cfg(windows)]
pub fn acquire_profile(directory: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::{fs, io, os::windows::fs::OpenOptionsExt};
    fs::create_dir_all(directory)?;
    let path = directory.join(".vera20k-instance.lock");
    let file = match fs::File::create_new(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            // Do not follow a link or truncate the file held by another copy.
            let metadata = fs::symlink_metadata(&path)?;
            if !metadata.is_file() || super::file_system::is_link(&metadata) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            // FILE_FLAG_OPEN_REPARSE_POINT, as in file_system::regular_file.
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(0x0020_0000)
                .open(&path)?
        }
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() || super::file_system::is_link(&metadata) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    file.try_lock().map_err(io::Error::from)?;
    // OS releases this on crash. Keep the file, so future launches always
    // lock the same object rather than racing to delete/recreate the name.
    Ok(file)
}

/// Validate the actual, fully loaded settings destination, not the
/// preliminary INI discovery path. No migration may write to another root.
#[cfg(windows)]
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

    #[cfg(windows)]
    #[test]
    fn profile_gate_allows_distinct_profiles_and_refuses_same_profile() {
        let root = std::env::temp_dir().join(format!(
            "vera-profile-gate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let first = root.join("player");
        let second = root.join("observer");
        let player = acquire_profile(&first).unwrap();
        let observer = acquire_profile(&second).unwrap();
        assert!(acquire_profile(&first).is_err());
        assert!(acquire_profile(&first.join(".")).is_err());
        drop(player);
        assert!(acquire_profile(&first).is_ok());
        drop(observer);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn isolated_profile_rejects_resolved_redirect_and_retail_relocation() {
        use super::super::config::{GameConfig, profile_path};
        let root = std::env::temp_dir().join(format!(
            "vera-profile-path-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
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
        std::fs::write(profile_path(&requested),
            format!("{game_ini}SettingsDir=\"{}\"\n", redirected.display())).unwrap();
        let cfg = GameConfig::for_installation(&requested, &platform).unwrap();
        assert_eq!(cfg.paths.settings_dir().canonicalize().unwrap(), redirected.canonicalize().unwrap());
        assert!(validate_isolated_profile(&cfg, &requested).is_err());
        std::fs::write(profile_path(&retail), &game_ini).unwrap();
        std::fs::write(profile_path(&platform), &game_ini).unwrap();
        let cfg = GameConfig::for_installation(&retail, &platform).unwrap();
        assert_eq!(cfg.paths.settings_dir().canonicalize().unwrap(), platform.canonicalize().unwrap());
        assert!(validate_isolated_profile(&cfg, &retail).is_err());
        std::fs::remove_dir_all(root).unwrap();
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
}
