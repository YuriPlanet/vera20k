//! Host file access. Web imports user-selected files into memory before startup,
//! or mounts files the page keeps (the retail game files in its origin private
//! file system) to read them a range at a time ([`ExternalFile`]).
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub use std::fs::*;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn is_file(path: impl AsRef<std::path::Path>) -> bool {
    path.as_ref().is_file()
}
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn is_dir(path: impl AsRef<std::path::Path>) -> bool {
    path.as_ref().is_dir()
}
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn exists(path: impl AsRef<std::path::Path>) -> bool {
    path.as_ref().exists()
}
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn try_exists(path: impl AsRef<std::path::Path>) -> std::io::Result<bool> {
    path.as_ref().try_exists()
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn is_link(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT also rejects junctions.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

/// Scratch storage for readers that need independent file positions.
/// Each reopen starts at the beginning, unlike a cloned file handle.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub use tempfile::NamedTempFile;

/// An anonymous scratch file for tools. Closing the handle releases its storage.
pub fn temporary_file() -> std::io::Result<std::fs::File> {
    #[cfg(target_os = "wasi")]
    {
        // WASI has no system temp directory. The benchmark runner grants
        // write access to /out. Missing access becomes a normal I/O error.
        tempfile::tempfile_in("/out")
    }
    #[cfg(not(any(target_os = "wasi", all(target_arch = "wasm32", target_os = "unknown"))))]
    {
        tempfile::tempfile()
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
#[derive(Clone, Copy)]
enum AnchoredOpen {
    Read,
    Write { append: bool, truncate: bool },
    CreateNew { append: bool },
}

/// Open a regular file, refusing a link in its place. Links among its parent
/// folders are followed, so players can keep mods, saves, replays and settings
/// on another drive. Logs, crash reports and exports use
/// [`anchored_regular_file`].
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn regular_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    open_by_path(path, AnchoredOpen::Read)
}

/// Open a regular file while holding every parent directory in a no-delete
/// handle chain.  The old implementation checked the parent path with
/// `symlink_metadata` and then opened a string path, which still allowed a
/// concurrent rename/junction replacement of a parent directory.  Unix uses
/// `openat` with `O_NOFOLLOW` for each component; root-managed first-level
/// system links such as macOS `/var` and `/tmp` are resolved first.  Windows
/// opens each directory with `FILE_FLAG_OPEN_REPARSE_POINT` and with
/// delete-sharing disabled while the final component is opened.  The returned
/// file descriptor/handle is the authority used for all subsequent I/O.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn anchored_regular_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    open_anchored(path, AnchoredOpen::Read)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn not_regular_file(path: &std::path::Path) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("{} is not a regular file", path.display()),
    )
}

#[cfg(all(unix, not(target_os = "horizon")))]
fn resolve_system_root_links(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    use std::collections::VecDeque;
    use std::ffi::OsString;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Component, PathBuf};

    fn push_components(
        out: &mut VecDeque<OsString>,
        components: std::path::Components<'_>,
        path: &std::path::Path,
    ) -> std::io::Result<()> {
        for component in components {
            match component {
                Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
                Component::ParentDir => {
                    // Lexically cancelling `..` here would resolve
                    // `link/../file` differently from the kernel, which
                    // enters `link` before applying `..`. Reject parent
                    // components instead of guessing.
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("{} contains a parent component", path.display()),
                    ));
                }
                Component::Normal(name) => out.push_back(name.to_os_string()),
            }
        }
        Ok(())
    }

    // Unlike `std::path::absolute`, keep `..` components intact (they are
    // rejected by `push_components` below) instead of folding them lexically
    // before symlink-aware path resolution.
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut components = absolute.components();
    if !matches!(components.next(), Some(Component::RootDir)) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} is not an absolute path", path.display()),
        ));
    }
    let mut pending = VecDeque::new();
    push_components(&mut pending, components, path)?;
    let mut resolved = PathBuf::from("/");
    let mut followed = 0usize;
    while let Some(part) = pending.pop_front() {
        let candidate = resolved.join(&part);
        // macOS exposes /var and /tmp as root-owned links directly under /. They
        // are trusted system prefixes; every other parent link stays rejected by
        // the no-follow walk below.
        if resolved.as_os_str() == std::ffi::OsStr::new("/")
            && let Ok(metadata) = std::fs::symlink_metadata(&candidate)
            && metadata.file_type().is_symlink()
            && metadata.uid() == 0
        {
            followed += 1;
            if followed > 8 {
                return Err(std::io::Error::from_raw_os_error(libc::ELOOP));
            }
            let target = std::fs::read_link(&candidate)?;
            if target.is_absolute() {
                resolved = PathBuf::from("/");
            }
            let mut target_parts = VecDeque::new();
            push_components(&mut target_parts, target.components(), path)?;
            while let Some(target_part) = target_parts.pop_back() {
                pending.push_front(target_part);
            }
            continue;
        }
        resolved.push(part);
    }
    Ok(resolved)
}

/// Open a parent directory only to look names up in it. Asking to read it would
/// fail where the game may enter a folder but not list it, such as Android's
/// `/data`.
#[cfg(any(target_os = "linux", target_os = "android"))]
const OPEN_FOR_LOOKUP: libc::c_int = libc::O_PATH;
#[cfg(target_vendor = "apple")]
const OPEN_FOR_LOOKUP: libc::c_int = libc::O_SEARCH;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "android",
        target_vendor = "apple",
        target_os = "horizon"
    ))
))]
const OPEN_FOR_LOOKUP: libc::c_int = libc::O_RDONLY;

#[cfg(all(unix, not(target_os = "horizon")))]
fn open_anchored_parent(
    path: &std::path::Path,
) -> std::io::Result<(std::fs::File, std::ffi::CString)> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;

    let absolute = resolve_system_root_links(path)?;
    let mut components = absolute.components();
    if !matches!(components.next(), Some(std::path::Component::RootDir)) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} is not an absolute path", path.display()),
        ));
    }
    let root_fd = unsafe {
        libc::open(
            c"/".as_ptr(),
            OPEN_FOR_LOOKUP | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if root_fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut parent = unsafe { std::fs::File::from_raw_fd(root_fd) };
    let mut remaining: Vec<_> = components.collect();
    let Some(last) = remaining.pop() else {
        return Err(not_regular_file(path));
    };
    for component in remaining {
        if matches!(component, std::path::Component::CurDir) {
            continue;
        }
        let std::path::Component::Normal(name) = component else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{} contains a non-normal parent component", path.display()),
            ));
        };
        let name = CString::new(name.as_bytes()).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{} contains NUL in a path component", path.display()),
            )
        })?;
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                OPEN_FOR_LOOKUP | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // O_DIRECTORY and O_NOFOLLOW opened a directory, not a link to one.
        parent = unsafe { std::fs::File::from_raw_fd(fd) };
    }
    let std::path::Component::Normal(last) = last else {
        return Err(not_regular_file(path));
    };
    let last = CString::new(last.as_bytes()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} contains NUL in the final component", path.display()),
        )
    })?;
    Ok((parent, last))
}

#[cfg(all(unix, not(target_os = "horizon")))]
fn open_anchored(path: &std::path::Path, mode: AnchoredOpen) -> std::io::Result<std::fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd};

    let (parent, last) = open_anchored_parent(path)?;
    let (flags, mode_bits) = match mode {
        AnchoredOpen::Read => (
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            0,
        ),
        AnchoredOpen::Write { append, truncate } => (
            libc::O_WRONLY
                | libc::O_NOFOLLOW
                | libc::O_CLOEXEC
                | libc::O_NONBLOCK
                | if append { libc::O_APPEND } else { 0 }
                | if truncate { libc::O_TRUNC } else { 0 },
            0,
        ),
        AnchoredOpen::CreateNew { append } => (
            libc::O_WRONLY
                | libc::O_CREAT
                | libc::O_EXCL
                | libc::O_NOFOLLOW
                | libc::O_CLOEXEC
                | libc::O_NONBLOCK
                | if append { libc::O_APPEND } else { 0 },
            0o666,
        ),
    };
    let fd = unsafe { libc::openat(parent.as_raw_fd(), last.as_ptr(), flags, mode_bits) };
    if fd < 0 {
        let error = std::io::Error::last_os_error();
        // `O_NOFOLLOW` reports a final Unix symlink as ELOOP; keep the same
        // non-regular-file error as the Windows and fallback paths.
        if error.raw_os_error() == Some(libc::ELOOP) {
            return Err(not_regular_file(path));
        }
        return Err(error);
    }
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(not_regular_file(path));
    }
    Ok(file)
}

#[cfg(windows)]
fn open_anchored_parent_path(
    path: &std::path::Path,
) -> std::io::Result<(Vec<std::fs::File>, std::path::PathBuf)> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, RawHandle};

    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_LIST_DIRECTORY: u32 = 0x0000_0001;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const INVALID_HANDLE_VALUE: *mut std::ffi::c_void = !0usize as *mut std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *mut std::ffi::c_void,
            creation: u32,
            flags: u32,
            template: *mut std::ffi::c_void,
        ) -> *mut std::ffi::c_void;
    }

    fn parent_component_error(path: &std::path::Path) -> std::io::Error {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} contains a parent component", path.display()),
        )
    }

    fn open_directory(path: &std::path::Path) -> std::io::Result<std::fs::File> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // Do not share DELETE on parent directories. Once this handle exists,
        // a concurrent rename/reparse replacement cannot move the anchor while
        // the next component is opened.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY | GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let file = unsafe { std::fs::File::from_raw_handle(handle as RawHandle) };
        let metadata = file.metadata()?;
        if !metadata.is_dir() || is_link(&metadata) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{} has a non-regular parent directory", path.display()),
            ));
        }
        Ok(file)
    }

    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(parent_component_error(path));
    }
    // `std::path::absolute` folds `..` lexically on Windows, so reject parent
    // components on the raw path before requesting an absolute path.
    let absolute = std::path::absolute(path)?;
    let mut components = absolute.components().peekable();
    let mut current = std::path::PathBuf::new();
    let mut directories = Vec::new();
    let mut final_name = None;
    while let Some(component) = components.next() {
        match component {
            std::path::Component::Prefix(prefix) => current.push(prefix.as_os_str()),
            std::path::Component::RootDir => {
                current.push(component.as_os_str());
                directories.push(open_directory(&current)?);
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => return Err(parent_component_error(path)),
            std::path::Component::Normal(name) => {
                if components.peek().is_some() {
                    current.push(name);
                    directories.push(open_directory(&current)?);
                } else {
                    final_name = Some(name.to_owned());
                }
            }
        }
    }
    let Some(final_name) = final_name else {
        return Err(not_regular_file(path));
    };
    let final_path = current.join(final_name);
    Ok((directories, final_path))
}

#[cfg(windows)]
fn open_anchored(path: &std::path::Path, mode: AnchoredOpen) -> std::io::Result<std::fs::File> {
    let (directories, final_path) = open_anchored_parent_path(path)?;
    let mut options = std::fs::OpenOptions::new();
    match mode {
        AnchoredOpen::Read => {
            options.read(true);
        }
        AnchoredOpen::Write { append, truncate } => {
            options.write(true).append(append).truncate(truncate);
        }
        AnchoredOpen::CreateNew { append } => {
            options.write(true).create_new(true).append(append);
        }
    }
    add_no_follow(&mut options);
    let file = options.open(&final_path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(not_regular_file(path));
    }
    drop(directories);
    Ok(file)
}

#[cfg(all(unix, not(target_os = "horizon")))]
pub(crate) fn replace_regular_from_stage(
    stage: &std::path::Path,
    target: &std::path::Path,
) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;

    let (stage_dir, stage_name) = open_anchored_parent(stage)?;
    let (target_dir, target_name) = open_anchored_parent(target)?;
    loop {
        let result = unsafe {
            libc::renameat(
                stage_dir.as_raw_fd(),
                stage_name.as_ptr(),
                target_dir.as_raw_fd(),
                target_name.as_ptr(),
            )
        };
        if result == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if error.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return Err(error);
    }
}

#[cfg(windows)]
pub(crate) fn replace_regular_from_stage(
    stage: &std::path::Path,
    target: &std::path::Path,
) -> std::io::Result<()> {
    // Holding every parent directory handle in a no-delete chain keeps
    // ancestors from being renamed while the final rename traverses them.
    // Use the absolute paths built by the anchored walk so a concurrent
    // current-directory change cannot re-resolve relative caller paths.
    let (target_anchors, target_path) = open_anchored_parent_path(target)?;
    let (stage_anchors, stage_path) = open_anchored_parent_path(stage)?;
    let result = std::fs::rename(stage_path, target_path);
    drop(stage_anchors);
    drop(target_anchors);
    result
}

#[cfg(not(any(all(unix, not(target_os = "horizon")), windows)))]
pub(crate) fn replace_regular_from_stage(
    stage: &std::path::Path,
    target: &std::path::Path,
) -> std::io::Result<()> {
    std::fs::rename(stage, target)
}

#[cfg(all(
    not(windows),
    not(all(unix, not(target_os = "horizon"))),
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
))]
fn open_anchored(path: &std::path::Path, mode: AnchoredOpen) -> std::io::Result<std::fs::File> {
    open_by_path(path, mode)
}

/// Check the final entry before and after opening it, without anchoring its
/// parent folders.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn open_by_path(path: &std::path::Path, mode: AnchoredOpen) -> std::io::Result<std::fs::File> {
    if let Ok(metadata) = std::fs::symlink_metadata(path) {
        if !metadata.is_file() || is_link(&metadata) {
            if matches!(mode, AnchoredOpen::CreateNew { .. }) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!("{} already exists", path.display()),
                ));
            }
            return Err(not_regular_file(path));
        }
    }
    let mut options = std::fs::OpenOptions::new();
    match mode {
        AnchoredOpen::Read => {
            options.read(true);
        }
        AnchoredOpen::Write { append, truncate } => {
            options.write(true).append(append).truncate(truncate);
        }
        AnchoredOpen::CreateNew { append } => {
            options.write(true).create_new(true).append(append);
        }
    }
    add_no_follow(&mut options);
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(not_regular_file(path));
    }
    Ok(file)
}

/// Keep a final symlink, junction or other reparse point unopened.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn add_no_follow(options: &mut std::fs::OpenOptions) {
    // The Switch SD filesystem has no symbolic links or O_NOFOLLOW.
    // Keep the regular-file checks on both the entry and the open handle.
    #[cfg(all(unix, not(target_os = "horizon")))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT leaves the final link unopened.
        options.custom_flags(0x0020_0000);
    }
}

/// Open an existing regular file for appending or truncating without following
/// a final symlink or reparse point.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn open_regular_write(
    path: &std::path::Path,
    append: bool,
    truncate: bool,
) -> std::io::Result<std::fs::File> {
    open_anchored(path, AnchoredOpen::Write { append, truncate })
}

/// Create a new regular file without following a final symlink or reparse
/// point. An existing path (including a dangling link) fails with `AlreadyExists`.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn create_new_regular(path: &std::path::Path, append: bool) -> std::io::Result<std::fs::File> {
    open_anchored(path, AnchoredOpen::CreateNew { append })
}

/// Flush a file's data to storage. Horizon's `libnx` `fsdev` has no working
/// per-file `fsync` and returns `EIO`; durability on SD storage goes through
/// [`commit_storage`] (`fsdevCommitDevice("sdmc")`) instead.
pub fn sync_file(file: &std::fs::File) -> std::io::Result<()> {
    #[cfg(target_os = "horizon")]
    {
        let _ = file;
        Ok(())
    }
    #[cfg(not(target_os = "horizon"))]
    {
        file.sync_all()
    }
}

/// Flush SD-card metadata after a save or persistence mutation on Horizon
/// (`fsdevCommitDevice("sdmc")` exported by `vera20k-shell/switch/runtime.c`).
/// No-op on other targets.
pub fn commit_storage() -> std::io::Result<()> {
    #[cfg(target_os = "horizon")]
    {
        unsafe extern "C" {
            fn platform_commit_sdmc() -> u32;
        }
        // SAFETY: `platform_commit_sdmc` is an extern "C" function taking no
        // arguments and returning a Horizon `Result` (`u32`, `0` on success),
        // provided by `vera20k-shell/switch/runtime.c` on `target_os = "horizon"`.
        let result = unsafe { platform_commit_sdmc() };
        if result == 0 {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "commit SD storage failed: {result:#010x}"
            )))
        }
    }
    #[cfg(not(target_os = "horizon"))]
    {
        Ok(())
    }
}

/// Writes `bytes` to a new hidden file in `dir`, syncs it, and hands its path
/// to `publish` to move it into place. The staged file is removed when the
/// write or `publish` fails, so no partial file is published or left behind.
/// Links among the parent folders are followed, as in [`regular_file`].
#[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
pub fn write_staged<E: From<std::io::Error>>(
    dir: &std::path::Path,
    bytes: &[u8],
    publish: impl FnOnce(&std::path::Path) -> Result<(), E>,
) -> Result<(), E> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);
    let (stage, mut file) = loop {
        let id = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
        let stage = dir.join(format!(".map-{}-{id}.tmp", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stage)
        {
            Ok(file) => break (stage, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let result = (|| -> Result<(), E> {
        file.write_all(bytes)?;
        sync_file(&file)?;
        drop(file);
        publish(&stage)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&stage);
    }
    result
}

#[cfg(any(
    target_os = "horizon",
    all(
        test,
        tests_util,
        not(all(target_arch = "wasm32", target_os = "unknown"))
    )
))]
fn write_new_without_hard_link(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let result = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        sync_file(&file)
    })();
    drop(file);
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

#[cfg(any(
    target_os = "horizon",
    all(
        test,
        tests_util,
        not(all(target_arch = "wasm32", target_os = "unknown"))
    )
))]
fn persist_noclobber_without_hard_link(
    source: &std::path::Path,
    target: &std::path::Path,
) -> std::io::Result<()> {
    let mut src = std::fs::File::open(source)?;
    let mut dst = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    let copy_result = (|| -> std::io::Result<()> {
        std::io::copy(&mut src, &mut dst)?;
        sync_file(&dst)
    })();
    drop(dst);
    drop(src);
    if let Err(error) = copy_result {
        let _ = std::fs::remove_file(target);
        return Err(error);
    }
    std::fs::remove_file(source)
}

/// Refuse overwriting or removing a symlink or non-regular file (such as a
/// directory or FIFO), while allowing a missing destination to be created.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn reject_non_regular_target(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if is_link(&metadata) || !metadata.is_file() => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{} is not a regular file", path.display()),
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(any(
    target_os = "horizon",
    all(
        test,
        tests_util,
        not(all(target_arch = "wasm32", target_os = "unknown"))
    )
))]
fn replace_regular_without_overwrite_rename(
    stage: &std::path::Path,
    path: &std::path::Path,
) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_BACKUP: AtomicU64 = AtomicU64::new(0);

    reject_non_regular_target(path)?;
    let existed = match std::fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    if !existed {
        return std::fs::rename(stage, path);
    }

    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let backup = loop {
        let id = NEXT_BACKUP.fetch_add(1, Ordering::Relaxed);
        let candidate = directory.join(format!(".bak-{}-{id}.tmp", std::process::id()));
        match std::fs::symlink_metadata(&candidate) {
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break candidate,
            Err(error) => return Err(error),
        }
    };

    std::fs::rename(path, &backup)?;
    match std::fs::rename(stage, path) {
        Ok(()) => {
            let _ = std::fs::remove_file(&backup);
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::rename(&backup, path);
            Err(error)
        }
    }
}

/// Atomically replace (or create) a regular file via a synced temp file in the
/// same directory, rejecting symlinks and committing Horizon SD storage.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn write_regular_atomic(
    path: impl AsRef<std::path::Path>,
    bytes: &[u8],
) -> std::io::Result<()> {
    let path = path.as_ref();
    reject_non_regular_target(path)?;
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    write_staged(directory, bytes, |stage| {
        #[cfg(target_os = "horizon")]
        {
            replace_regular_without_overwrite_rename(stage, path)
        }
        #[cfg(not(target_os = "horizon"))]
        {
            reject_non_regular_target(path)?;
            std::fs::rename(stage, path)
        }
    })?;
    commit_storage()
}

/// Remove a regular file if present, refusing symlinks or non-regular entries
/// and committing Horizon SD storage. Returns `Ok(true)` if a file was removed.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn remove_regular_file(path: impl AsRef<std::path::Path>) -> std::io::Result<bool> {
    let path = path.as_ref();
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if is_link(&metadata) || !metadata.is_file() => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{} is not a regular file", path.display()),
        )),
        Ok(_) => match std::fs::remove_file(path) {
            Ok(()) => {
                commit_storage()?;
                Ok(true)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Publish complete bytes under a fresh name. The filesystem claims the
/// target so a simultaneous save, or a different spelling on a case-insensitive
/// volume, cannot replace an existing file.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn write_new(path: impl AsRef<std::path::Path>, bytes: &[u8]) -> std::io::Result<()> {
    let path = path.as_ref();
    #[cfg(target_os = "horizon")]
    {
        write_new_without_hard_link(path, bytes)
    }
    #[cfg(not(target_os = "horizon"))]
    {
        let directory = path.parent().unwrap_or(std::path::Path::new("."));
        write_staged(directory, bytes, |stage| persist_noclobber(stage, path))
    }
}

/// Move an existing file to a fresh name. On failure the source stays in
/// place: it may be the player's backup, or a stage whose caller owns cleanup.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn persist_noclobber(
    source: &std::path::Path,
    target: &std::path::Path,
) -> std::io::Result<()> {
    #[cfg(target_os = "horizon")]
    {
        persist_noclobber_without_hard_link(source, target)
    }
    #[cfg(not(target_os = "horizon"))]
    {
        let mut file = tempfile::TempPath::try_from_path(source)?;
        file.disable_cleanup(true);
        file.persist_noclobber(target).map_err(|error| error.error)
    }
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub use memory::*;

// Visible to other crates' tests so the host tests of the MIX reader reach
// external files; on the host only those tests call it.
#[cfg(any(
    all(any(test, feature = "test-support"), feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[cfg_attr(
    not(target_arch = "wasm32"),
    allow(
        dead_code,
        reason = "only host wasm tests call the in-memory file system"
    )
)]
pub mod memory {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    use crate::util::time::SystemTime;
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    use std::time::SystemTime;
    use std::{
        collections::BTreeMap,
        io,
        path::{Component, Path, PathBuf},
        sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    };
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    type PersistenceCallbacks = (fn(&str, &[u8], u64), fn(&str));
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    static PERSISTENCE: OnceLock<PersistenceCallbacks> = OnceLock::new();
    /// The browser app installs its storage bridge before any engine writes.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn set_persistence_callbacks(write: fn(&str, &[u8], u64), remove: fn(&str)) {
        let _ = PERSISTENCE.set((write, remove));
    }
    #[derive(Clone)]
    struct Entry {
        contents: Contents,
        modified_ms: u64,
    }
    #[derive(Clone)]
    enum Contents {
        Bytes(Arc<[u8]>),
        External(ExternalFile),
    }
    impl Contents {
        fn len(&self) -> u64 {
            match self {
                Self::Bytes(bytes) => bytes.len() as u64,
                Self::External(file) => file.len,
            }
        }
        /// The bytes in storage of their own: an imported file's, or an
        /// external file read whole.
        fn into_shared(self) -> io::Result<Arc<[u8]>> {
            match self {
                Self::Bytes(bytes) => Ok(bytes),
                Self::External(file) => file.read_shared(0, external_len(file)?),
            }
        }
        /// The bytes copied out, an external file's read straight into them.
        fn into_vec(self) -> io::Result<Vec<u8>> {
            match self {
                Self::Bytes(bytes) => Ok(bytes.to_vec()),
                Self::External(file) => file.read_vec(0, external_len(file)?),
            }
        }
    }

    /// Reads `into.len()` bytes at an offset of the external file with this
    /// id, all of them or an error.
    pub type ExternalReader = fn(u32, u64, &mut [u8]) -> io::Result<()>;
    /// Installed once, by the browser app before it mounts a file (and by the
    /// host tests with their fake).
    static EXTERNAL_READER: OnceLock<ExternalReader> = OnceLock::new();
    pub fn set_external_reader(read: ExternalReader) {
        let _ = EXTERNAL_READER.set(read);
    }

    /// A file the page keeps outside wasm memory, read a range at a time when
    /// asked for: the retail archives are several hundred MB, more than a
    /// phone's tab may hold beside the game, and a game reads a small part of
    /// them, as the desktop's memory maps do.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ExternalFile {
        id: u32,
        len: u64,
    }
    impl ExternalFile {
        /// File `id` of the reader, `len` bytes long.
        pub fn new(id: u32, len: u64) -> Self {
            Self { id, len }
        }
        pub fn len(&self) -> u64 {
            self.len
        }
        /// Fill `into` from `offset`. A range past the end is an error, as
        /// the reader's file would end early.
        pub fn read_at(&self, offset: u64, into: &mut [u8]) -> io::Result<()> {
            offset
                .checked_add(into.len() as u64)
                .filter(|&end| end <= self.len)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "read past the end of the file",
                    )
                })?;
            if into.is_empty() {
                return Ok(());
            }
            let read = EXTERNAL_READER
                .get()
                .ok_or_else(|| io::Error::other("no reader for external files"))?;
            read(self.id, offset, into)
        }
        /// `len` bytes from `offset`.
        pub fn read_vec(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
            let mut bytes = vec![0; len];
            self.read_at(offset, &mut bytes)?;
            Ok(bytes)
        }
        /// `len` bytes from `offset` in storage of their own, so a caller may
        /// keep them without the rest of the file.
        pub fn read_shared(&self, offset: u64, len: usize) -> io::Result<Arc<[u8]>> {
            if !room_for_shared(len) {
                return Err(io::Error::new(
                    io::ErrorKind::OutOfMemory,
                    "no memory for the file",
                ));
            }
            // SAFETY: zeroed bytes are initialized `u8`s.
            let mut bytes = unsafe { Arc::<[u8]>::new_zeroed_slice(len).assume_init() };
            let into = Arc::get_mut(&mut bytes)
                .ok_or_else(|| io::Error::other("a new allocation is shared"))?;
            self.read_at(offset, into)?;
            Ok(bytes)
        }
    }

    /// Room beside a share's bytes for what `Arc<[u8]>` allocates with them:
    /// its two counters and the allocator's rounding.
    const ARC_SLACK: usize = 64;

    /// Whether wasm memory can grow to hold an `Arc<[u8]>` of `len` bytes,
    /// asked before one is made. Stable Rust has no fallible `Arc` slice,
    /// and an infallible one that cannot grow memory aborts the page. So
    /// this reserves the slice through the fallible `Vec` call and frees it:
    /// wasm memory never shrinks, so a slice made next reuses that space
    /// unless a worker thread of a threads build takes it in between. It asks
    /// for the slice with its `Arc` counters, so a length within that of the
    /// address space is refused here and not by a panic in the slice's
    /// layout.
    pub fn room_for_shared(len: usize) -> bool {
        len.checked_add(ARC_SLACK)
            .is_some_and(|bytes| Vec::<u8>::new().try_reserve_exact(bytes).is_ok())
    }

    /// The host tests' stand-in for the page's reader: files held here, by id.
    #[cfg(any(test, feature = "test-support"))]
    pub mod fake {
        use super::{ExternalFile, io, set_external_reader};
        use std::sync::{Mutex, PoisonError};
        struct Fake {
            bytes: Vec<u8>,
            read: usize,
            broken: bool,
        }
        static FAKES: Mutex<Vec<Fake>> = Mutex::new(Vec::new());
        fn read(id: u32, offset: u64, into: &mut [u8]) -> io::Result<()> {
            let mut fakes = FAKES.lock().unwrap_or_else(PoisonError::into_inner);
            let fake = fakes
                .get_mut(id as usize)
                .ok_or_else(|| io::Error::other("no such fake"))?;
            if fake.broken {
                return Err(io::Error::other("the fake is broken"));
            }
            let start = offset as usize;
            let bytes = fake
                .bytes
                .get(start..start + into.len())
                .ok_or_else(|| io::Error::other("read past the fake"))?;
            into.copy_from_slice(bytes);
            fake.read += into.len();
            Ok(())
        }
        /// A new external file holding `bytes`.
        pub fn file(bytes: Vec<u8>) -> ExternalFile {
            set_external_reader(read);
            let mut fakes = FAKES.lock().unwrap_or_else(PoisonError::into_inner);
            let len = bytes.len() as u64;
            fakes.push(Fake {
                bytes,
                read: 0,
                broken: false,
            });
            ExternalFile::new(fakes.len() as u32 - 1, len)
        }
        /// How many bytes were read of `file` so far.
        pub fn bytes_read(file: ExternalFile) -> usize {
            FAKES.lock().unwrap_or_else(PoisonError::into_inner)[file.id as usize].read
        }
        /// Every later read of `file` fails.
        pub fn break_file(file: ExternalFile) {
            FAKES.lock().unwrap_or_else(PoisonError::into_inner)[file.id as usize].broken = true;
        }
    }

    /// Mount `files` at their paths, in place of every external file mounted
    /// before (whose reader went with them). Like an import, nothing reaches
    /// persistence.
    pub fn mount_external(mounted: impl IntoIterator<Item = (PathBuf, ExternalFile)>) {
        forget_external();
        let mut store = files();
        for (path, file) in mounted {
            store.insert(
                key(&path),
                Entry {
                    contents: Contents::External(file),
                    modified_ms: 0,
                },
            );
        }
    }
    /// Drop every external file.
    pub fn forget_external() {
        files().retain(|_, entry| !matches!(entry.contents, Contents::External(_)));
    }
    /// The external file at `path`, for a reader that takes only the ranges
    /// it needs (`MixArchive::load`).
    pub fn external_file(path: impl AsRef<Path>) -> Option<ExternalFile> {
        match files().get(&key(path.as_ref()))?.contents {
            Contents::External(file) => Some(file),
            Contents::Bytes(_) => None,
        }
    }
    /// The file's contents, out of the lock: reading an external file takes
    /// a while, and another thread may want the store meanwhile.
    fn contents(path: &Path) -> io::Result<Contents> {
        files()
            .get(&key(path))
            .map(|entry| entry.contents.clone())
            .ok_or_else(missing)
    }
    /// `len` bytes of the file from `offset`, fewer where it ends first: a
    /// header without the whole file.
    pub fn read_range(path: impl AsRef<Path>, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let contents = contents(path.as_ref())?;
        let available = contents.len().saturating_sub(offset);
        let len = len.min(usize::try_from(available).unwrap_or(usize::MAX));
        match contents {
            Contents::Bytes(bytes) => {
                let start = offset.min(bytes.len() as u64) as usize;
                Ok(bytes[start..start + len].to_vec())
            }
            Contents::External(file) => file.read_vec(offset, len),
        }
    }
    /// The browser build's stand-in for the disk that `std::fs` reaches
    /// process-wide: callers use these free functions as they would `std::fs`
    /// and hold no file-system owner, so the store is a `static`, and a
    /// `static` must be `Sync`, hence the lock.
    static FILES: OnceLock<Mutex<BTreeMap<PathBuf, Entry>>> = OnceLock::new();
    /// The imported files. Each change to the map or the folder set is one
    /// insert, remove or retain, so a panic elsewhere while one is locked
    /// leaves it whole: a poisoned lock is used as it is.
    fn files() -> MutexGuard<'static, BTreeMap<PathBuf, Entry>> {
        FILES
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
    fn key(path: &Path) -> PathBuf {
        let mut result = PathBuf::from("/");
        for component in path.components() {
            match component {
                Component::Normal(part) => result.push(part),
                Component::ParentDir => {
                    result.pop();
                }
                _ => {}
            }
        }
        result
    }
    /// Beside [`FILES`] for its reason.
    static DIRECTORIES: OnceLock<Mutex<std::collections::BTreeSet<PathBuf>>> = OnceLock::new();
    /// The created folders; locked as [`files`] is.
    fn directories() -> MutexGuard<'static, std::collections::BTreeSet<PathBuf>> {
        DIRECTORIES
            .get_or_init(|| Mutex::new([PathBuf::from("/")].into()))
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
    pub fn is_file(path: impl AsRef<Path>) -> bool {
        metadata(path).is_ok_and(|m| m.is_file())
    }
    pub fn is_dir(path: impl AsRef<Path>) -> bool {
        metadata(path).is_ok_and(|m| m.is_dir())
    }
    pub fn exists(path: impl AsRef<Path>) -> bool {
        metadata(path).is_ok()
    }
    pub fn try_exists(path: impl AsRef<Path>) -> io::Result<bool> {
        match metadata(path) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
    // Imported paths have no symlinks. The stored key is their canonical path.
    pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
        let path = key(path.as_ref());
        metadata(&path)?;
        Ok(path)
    }
    fn missing() -> io::Error {
        io::Error::new(io::ErrorKind::NotFound, "file was not imported")
    }
    /// Import bytes before loading the game. Paths use the selected directory layout.
    pub fn import_file(path: impl AsRef<Path>, bytes: Vec<u8>) {
        restore_file(path, bytes, 0);
    }
    pub fn restore_file(path: impl AsRef<Path>, bytes: Vec<u8>, modified_ms: u64) {
        files().insert(
            key(path.as_ref()),
            Entry {
                contents: Contents::Bytes(bytes.into()),
                modified_ms,
            },
        );
    }
    /// Import bytes already in shared storage, as a file assembled in parts
    /// is: the engine keeps this allocation and copies nothing.
    pub fn import_shared(path: impl AsRef<Path>, bytes: Arc<[u8]>) {
        files().insert(
            key(path.as_ref()),
            Entry {
                contents: Contents::Bytes(bytes),
                modified_ms: 0,
            },
        );
    }
    /// Drop every imported file and folder below `path`, as a page does with a
    /// mod it no longer plays. Like an import, nothing reaches persistence.
    /// Returns how many files went.
    pub fn forget_tree(path: impl AsRef<Path>) -> usize {
        let path = key(path.as_ref());
        let mut files = files();
        let before = files.len();
        files.retain(|file, _| !file.starts_with(&path));
        directories().retain(|dir| !dir.starts_with(&path) || dir == Path::new("/"));
        before - files.len()
    }
    /// An imported file's own bytes; an external file read whole, which
    /// suits a loose INI or sound and never an archive (`read_range`,
    /// `external_file`).
    pub fn read_shared(path: impl AsRef<Path>) -> io::Result<Arc<[u8]>> {
        contents(path.as_ref())?.into_shared()
    }
    pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        contents(path.as_ref())?.into_vec()
    }
    /// [`read_shared`] once `admit` takes the file's length, which it sees
    /// before anything is read: an external file is read whole, so a caller
    /// with a limit refuses a large one first.
    pub fn read_shared_admitted<E: From<io::Error>>(
        path: impl AsRef<Path>,
        admit: impl FnOnce(u64) -> Result<(), E>,
    ) -> Result<Arc<[u8]>, E> {
        let contents = contents(path.as_ref())?;
        admit(contents.len())?;
        Ok(contents.into_shared()?)
    }
    /// [`read`] once `admit` takes the file's length, as
    /// [`read_shared_admitted`] reads.
    pub fn read_admitted<E: From<io::Error>>(
        path: impl AsRef<Path>,
        admit: impl FnOnce(u64) -> Result<(), E>,
    ) -> Result<Vec<u8>, E> {
        let contents = contents(path.as_ref())?;
        admit(contents.len())?;
        Ok(contents.into_vec()?)
    }
    fn external_len(file: ExternalFile) -> io::Result<usize> {
        usize::try_from(file.len)
            .map_err(|_| io::Error::new(io::ErrorKind::OutOfMemory, "file exceeds memory"))
    }
    pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
        String::from_utf8(read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
    pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
        put(path.as_ref(), bytes.as_ref(), false)
    }
    pub fn write_regular_atomic(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
        write(path, bytes)
    }
    pub fn write_new(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
        put(path.as_ref(), bytes.as_ref(), true)
    }
    fn put(path: &Path, bytes: &[u8], exclusive: bool) -> io::Result<()> {
        let path = key(path);
        if is_dir(&path) {
            return Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "path is a directory",
            ));
        }
        if !path.parent().is_some_and(is_dir) {
            return Err(missing());
        }
        let modified_ms = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        {
            let mut files = files();
            if exclusive && files.contains_key(&path) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "file already exists",
                ));
            }
            files.insert(
                path.clone(),
                Entry {
                    contents: Contents::Bytes(bytes.into()),
                    modified_ms,
                },
            );
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if let Some((write, _)) = PERSISTENCE.get() {
            write(&path.to_string_lossy(), bytes, modified_ms);
        }
        Ok(())
    }
    pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        let path = key(path.as_ref());
        if path.ancestors().any(|p| files().contains_key(p)) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "path is a file",
            ));
        }
        directories().extend(path.ancestors().map(Path::to_path_buf));
        Ok(())
    }
    pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        let path = key(path.as_ref());
        files().remove(&path).ok_or_else(missing)?;
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if let Some((_, remove)) = PERSISTENCE.get() {
            remove(&path.to_string_lossy());
        }
        Ok(())
    }
    pub fn remove_regular_file(path: impl AsRef<Path>) -> io::Result<bool> {
        match remove_file(path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
    pub struct Metadata {
        file: bool,
        len: u64,
        modified_ms: u64,
    }
    impl Metadata {
        pub fn is_file(&self) -> bool {
            self.file
        }
        pub fn is_dir(&self) -> bool {
            !self.file
        }
        pub fn len(&self) -> u64 {
            self.len
        }
        pub fn modified(&self) -> io::Result<SystemTime> {
            Ok(SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(self.modified_ms))
        }
    }
    pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let path = key(path.as_ref());
        let files = files();
        if let Some(entry) = files.get(&path) {
            return Ok(Metadata {
                file: true,
                len: entry.contents.len(),
                modified_ms: entry.modified_ms,
            });
        }
        if directories().contains(&path) || files.keys().any(|p| p.starts_with(&path)) {
            return Ok(Metadata {
                file: false,
                len: 0,
                modified_ms: 0,
            });
        }
        Err(missing())
    }
    pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        metadata(path)
    }
    pub fn is_link(_metadata: &Metadata) -> bool {
        false
    }
    pub struct DirEntry {
        path: PathBuf,
    }
    impl DirEntry {
        pub fn path(&self) -> PathBuf {
            self.path.clone()
        }
        pub fn file_name(&self) -> std::ffi::OsString {
            self.path.file_name().unwrap().to_os_string()
        }
        pub fn metadata(&self) -> io::Result<Metadata> {
            metadata(&self.path)
        }
        pub fn file_type(&self) -> io::Result<Metadata> {
            self.metadata()
        }
    }
    pub type ReadDir = std::vec::IntoIter<io::Result<DirEntry>>;
    pub fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
        let path = key(path.as_ref());
        if !metadata(&path)?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "not a directory",
            ));
        }
        let mut entries: std::collections::BTreeSet<_> = files()
            .keys()
            .filter_map(|p| {
                let relative = p.strip_prefix(&path).ok()?;
                Some(path.join(relative.components().next()?.as_os_str()))
            })
            .collect();
        entries.extend(directories().iter().filter_map(|p| {
            let relative = p.strip_prefix(&path).ok()?;
            Some(path.join(relative.components().next()?.as_os_str()))
        }));
        Ok(entries
            .into_iter()
            .map(|path| Ok(DirEntry { path }))
            .collect::<Vec<_>>()
            .into_iter())
    }
}

#[cfg(all(test, tests_util, feature = "wasm"))]
mod tests {
    use super::memory;

    #[test]
    fn imported_files_preserve_nested_directory_layout_and_shared_bytes() {
        let root = "/web-fs-layout-test";
        memory::import_file(format!("{root}/RA2MD.MIX"), vec![1, 2, 3]);
        memory::import_file(format!("{root}/Taunts/TAUAM01.WAV"), vec![4]);
        let entries: Vec<_> = memory::read_dir(root)
            .unwrap()
            .map(|e| e.unwrap())
            .collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].file_name(), "RA2MD.MIX");
        assert!(entries[0].metadata().unwrap().is_file());
        assert_eq!(entries[1].file_name(), "Taunts");
        assert!(entries[1].metadata().unwrap().is_dir());
        assert_eq!(
            memory::read(format!("{root}/Taunts/TAUAM01.WAV")).unwrap(),
            [4]
        );
        let first = memory::read_shared(format!("{root}/RA2MD.MIX")).unwrap();
        let second = memory::read_shared(format!("{root}/RA2MD.MIX")).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        assert_eq!(
            memory::canonicalize(format!("{root}/Taunts/../RA2MD.MIX")).unwrap(),
            std::path::PathBuf::from(format!("{root}/RA2MD.MIX"))
        );
        assert!(memory::canonicalize(format!("{root}/missing.map")).is_err());
    }

    #[test]
    fn a_tree_of_imports_goes_whole_and_shared_imports_keep_their_bytes() {
        let root = "/web-fs-forget-test";
        let shared: std::sync::Arc<[u8]> = vec![9, 8, 7].into();
        memory::import_shared(format!("{root}/a/RULESMD.INI"), shared.clone());
        memory::import_file(format!("{root}/a/art/x.shp"), vec![1]);
        memory::import_file(format!("{root}/b/keep.ini"), vec![2]);
        let read = memory::read_shared(format!("{root}/a/RULESMD.INI")).unwrap();
        assert!(std::sync::Arc::ptr_eq(&read, &shared));
        assert_eq!(memory::forget_tree(format!("{root}/a")), 2);
        assert!(!memory::exists(format!("{root}/a")));
        assert!(memory::is_file(format!("{root}/b/keep.ini")));
        assert_eq!(memory::forget_tree(format!("{root}/a")), 0);
    }

    #[test]
    fn missing_import_and_invalid_utf8_report_file_errors() {
        let empty = "/web-fs-errors-test/empty/nested";
        assert_eq!(
            memory::write(format!("{empty}/file"), b"x")
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
        memory::create_dir_all(empty).unwrap();
        assert!(memory::is_dir(empty));
        assert_eq!(memory::read_dir(empty).unwrap().count(), 0);
        memory::write_new(format!("{empty}/file"), b"x").unwrap();
        assert_eq!(memory::read(format!("{empty}/file")).unwrap(), b"x");
        assert_eq!(
            memory::write(empty, b"x").unwrap_err().kind(),
            std::io::ErrorKind::IsADirectory
        );
        assert_eq!(
            memory::read("/web-fs-errors-test/missing")
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
        memory::import_file("/web-fs-errors-test/invalid.ini", vec![255]);
        assert_eq!(
            memory::read_to_string("/web-fs-errors-test/invalid.ini")
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidData
        );
    }
    #[test]
    fn external_files_list_like_imports_and_read_in_ranges() {
        let root = "/web-fs-external-test";
        let archive: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();
        let file = memory::fake::file(archive.clone());
        let sound = memory::fake::file(vec![7, 8, 9]);
        memory::import_file(format!("{root}/kept.ini"), vec![1]);
        memory::mount_external([
            (format!("{root}/RA2MD.MIX").into(), file),
            (format!("{root}/Taunts/TAUAM01.WAV").into(), sound),
        ]);
        let entries: Vec<_> = memory::read_dir(root)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(entries, ["RA2MD.MIX", "Taunts", "kept.ini"]);
        let metadata = memory::metadata(format!("{root}/RA2MD.MIX")).unwrap();
        assert!(metadata.is_file());
        assert_eq!(metadata.len(), archive.len() as u64);
        assert_eq!(memory::fake::bytes_read(file), 0);
        assert_eq!(
            memory::external_file(format!("{root}/RA2MD.MIX")),
            Some(file)
        );
        assert_eq!(memory::external_file(format!("{root}/kept.ini")), None);
        assert_eq!(
            memory::read_range(format!("{root}/RA2MD.MIX"), 3, 4).unwrap(),
            archive[3..7]
        );
        // A range is cut where the file ends; past it there is nothing.
        let end = archive.len() as u64;
        assert_eq!(
            memory::read_range(format!("{root}/RA2MD.MIX"), end - 2, 9).unwrap(),
            archive[archive.len() - 2..]
        );
        assert!(
            memory::read_range(format!("{root}/kept.ini"), 5, 1)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            memory::read(format!("{root}/Taunts/TAUAM01.WAV")).unwrap(),
            [7, 8, 9]
        );
        assert_eq!(
            &memory::read_shared(format!("{root}/Taunts/TAUAM01.WAV")).unwrap()[..],
            [7, 8, 9]
        );
        // A read that fails is an error, not short bytes.
        memory::fake::break_file(sound);
        assert!(memory::read(format!("{root}/Taunts/TAUAM01.WAV")).is_err());
        // A new mount replaces the external files and keeps the imported ones.
        memory::mount_external([]);
        assert!(!memory::exists(format!("{root}/RA2MD.MIX")));
        assert!(!memory::exists(format!("{root}/Taunts")));
        assert!(memory::is_file(format!("{root}/kept.ini")));
    }

    #[test]
    fn new_save_collision_preserves_bytes_and_restored_modification_time() {
        let path = "/web-save-regression/slot.sav";
        memory::restore_file(path, b"old".to_vec(), 1234);
        assert_eq!(
            memory::write_new(path, b"new").unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(memory::read(path).unwrap(), b"old");
        assert_eq!(
            memory::metadata(path)
                .unwrap()
                .modified()
                .unwrap()
                .duration_since(std::time::SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_millis(),
            1234
        );
        memory::write(path, b"replacement").unwrap();
        assert_eq!(memory::read(path).unwrap(), b"replacement");
        assert!(
            memory::metadata(path).unwrap().modified().unwrap() > std::time::SystemTime::UNIX_EPOCH
        );
        memory::remove_file(path).unwrap();
        assert!(memory::read(path).is_err());
    }
}

#[cfg(all(
    test,
    tests_util,
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
mod horizon_noclobber_tests {
    use super::{
        persist_noclobber_without_hard_link, replace_regular_without_overwrite_rename,
        write_new_without_hard_link,
    };

    #[test]
    fn non_overwrite_replace_creates_swaps_restores_and_rejects_non_regular() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("profile.json");

        // Creating a fresh target moves stage into place.
        let stage1 = dir.path().join("stage1.tmp");
        std::fs::write(&stage1, b"first").unwrap();
        replace_regular_without_overwrite_rename(&stage1, &target).expect("fresh replace");
        assert_eq!(std::fs::read(&target).unwrap(), b"first");
        assert!(!stage1.exists());

        // Replacing an existing target swaps via backup and leaves no leftover backup files.
        let stage2 = dir.path().join("stage2.tmp");
        std::fs::write(&stage2, b"second").unwrap();
        replace_regular_without_overwrite_rename(&stage2, &target).expect("overwrite replace");
        assert_eq!(std::fs::read(&target).unwrap(), b"second");
        assert!(!stage2.exists());
        let leftover_bak: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".bak-"))
            .collect();
        assert!(leftover_bak.is_empty());

        // If moving the stage into place fails, the previous file is restored from backup.
        let missing_stage = dir.path().join("missing-stage.tmp");
        assert!(replace_regular_without_overwrite_rename(&missing_stage, &target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"second");
        let leftover_bak: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".bak-"))
            .collect();
        assert!(leftover_bak.is_empty());

        // Non-regular targets (directories and Unix symlinks) are rejected cleanly.
        let subdir = dir.path().join("as-dir");
        std::fs::create_dir(&subdir).unwrap();
        let stage3 = dir.path().join("stage3.tmp");
        std::fs::write(&stage3, b"third").unwrap();
        assert_eq!(
            replace_regular_without_overwrite_rename(&stage3, &subdir)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidData
        );
        #[cfg(unix)]
        {
            let outside = dir.path().join("outside.txt");
            std::fs::write(&outside, b"KEEP").unwrap();
            let link = dir.path().join("linked.json");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert_eq!(
                replace_regular_without_overwrite_rename(&stage3, &link)
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::InvalidData
            );
            assert_eq!(std::fs::read(&outside).unwrap(), b"KEEP");
        }
    }

    #[test]
    fn non_hard_link_write_new_and_persist_noclobber_preserve_existing_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fresh = dir.path().join("save01.sav");
        write_new_without_hard_link(&fresh, b"initial").expect("fresh write_new");
        assert_eq!(std::fs::read(&fresh).unwrap(), b"initial");

        // Second write_new to the same path must fail with AlreadyExists without clobbering.
        let err = write_new_without_hard_link(&fresh, b"clobber").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&fresh).unwrap(), b"initial");

        // persist_noclobber refuses an existing target and leaves the source intact.
        let stage = dir.path().join("stage.tmp");
        std::fs::write(&stage, b"migrated").unwrap();
        let err = persist_noclobber_without_hard_link(&stage, &fresh).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&fresh).unwrap(), b"initial");
        assert_eq!(std::fs::read(&stage).unwrap(), b"migrated");

        // persist_noclobber succeeds onto a fresh target and removes the source.
        let moved = dir.path().join("save02.sav");
        persist_noclobber_without_hard_link(&stage, &moved).expect("fresh persist_noclobber");
        assert_eq!(std::fs::read(&moved).unwrap(), b"migrated");
        assert!(!stage.exists());
    }
}

#[cfg(all(test, tests_util, unix, not(target_os = "horizon")))]
mod anchored_file_tests {
    use super::{
        anchored_regular_file, open_regular_write, regular_file, replace_regular_from_stage,
        write_regular_atomic, write_staged,
    };
    use std::io::Write;

    #[test]
    fn staged_writes_follow_a_folder_link_but_not_a_linked_target() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (real, link) = (dir.path().join("real"), dir.path().join("link"));
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        for bytes in [b"first".as_slice(), b"second"] {
            write_regular_atomic(link.join("settings.ini"), bytes).unwrap();
            assert_eq!(std::fs::read(real.join("settings.ini")).unwrap(), bytes);
        }
        let save = link.join("save.sav");
        write_staged(&link, b"save", |stage| std::fs::rename(stage, &save)).unwrap();
        assert_eq!(std::fs::read(real.join("save.sav")).unwrap(), b"save");

        std::os::unix::fs::symlink(real.join("save.sav"), real.join("linked.ini")).unwrap();
        assert!(write_regular_atomic(link.join("linked.ini"), b"lost").is_err());
        assert_eq!(std::fs::read(real.join("save.sav")).unwrap(), b"save");
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), 3);
    }

    #[test]
    fn parent_symlink_is_rejected_before_any_read_or_write() {
        let root = std::env::current_dir()
            .expect("current directory")
            .join(".local_runtime")
            .join(format!("file-system-parent-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("outside")).unwrap();
        std::fs::write(root.join("outside/data.txt"), b"outside").unwrap();
        std::os::unix::fs::symlink(root.join("outside"), root.join("linked")).unwrap();

        assert!(anchored_regular_file(&root.join("linked/data.txt")).is_err());
        assert!(
            regular_file(&root.join("linked/data.txt")).is_ok(),
            "mods, replays and settings can be kept behind a folder link"
        );
        assert!(open_regular_write(&root.join("linked/data.txt"), false, true).is_err());
        assert_eq!(
            std::fs::read(root.join("outside/data.txt")).unwrap(),
            b"outside"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn final_symlink_is_rejected_as_invalid_data() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, b"KEEP").unwrap();
        let link = dir.path().join("linked.txt");
        std::os::unix::fs::symlink(&outside, &link).unwrap();

        for open in [regular_file, anchored_regular_file] {
            assert_eq!(
                open(&link).unwrap_err().kind(),
                std::io::ErrorKind::InvalidData
            );
        }
        assert_eq!(
            open_regular_write(&link, false, true).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        assert_eq!(std::fs::read(&outside).unwrap(), b"KEEP");
    }

    #[test]
    fn plain_parent_chain_reads_and_writes_through_bound_handles() {
        let root = std::env::current_dir()
            .expect("current directory")
            .join(".local_runtime")
            .join(format!("file-system-parent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("nested")).unwrap();
        std::fs::write(root.join("nested/data.txt"), b"before").unwrap();
        let mut file = anchored_regular_file(&root.join("nested/data.txt")).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).unwrap();
        assert_eq!(bytes, b"before");
        let mut file = open_regular_write(&root.join("nested/data.txt"), false, true).unwrap();
        file.write_all(b"after").unwrap();
        file.flush().unwrap();
        assert_eq!(
            std::fs::read(root.join("nested/data.txt")).unwrap(),
            b"after"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parent_folders_need_not_be_listable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let closed = dir.path().join("closed");
        let file = closed.join("nested/data.txt");
        std::fs::create_dir_all(closed.join("nested")).unwrap();
        std::fs::write(&file, b"data").unwrap();
        let allow = |mode| {
            std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        // May be entered, not listed.
        allow(0o311);
        let opened = [
            regular_file(&file).map(drop),
            anchored_regular_file(&file).map(drop),
            open_regular_write(&file, true, false).map(drop),
        ];
        allow(0o755);
        for result in opened {
            result.unwrap();
        }
    }

    #[test]
    fn parent_components_do_not_bypass_symlink_checks() {
        let root = std::env::current_dir()
            .expect("current directory")
            .join(".local_runtime")
            .join(format!("file-system-parent-dotdot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("outside")).unwrap();
        std::fs::write(root.join("outside/secret.txt"), b"secret").unwrap();
        std::os::unix::fs::symlink(root.join("outside"), root.join("linked")).unwrap();
        let escaped = root.join("linked/../outside/secret.txt");

        assert_eq!(
            anchored_regular_file(&escaped).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert!(open_regular_write(&escaped, false, true).is_err());
        assert_eq!(
            std::fs::read(root.join("outside/secret.txt")).unwrap(),
            b"secret"
        );

        let stage = root.join("stage.tmp");
        std::fs::write(&stage, b"new").unwrap();
        let linked_target = root.join("linked/../outside/secret.txt");
        assert!(replace_regular_from_stage(&stage, &linked_target).is_err());
        assert_eq!(
            std::fs::read(root.join("outside/secret.txt")).unwrap(),
            b"secret"
        );
        std::fs::remove_file(&stage).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(all(test, tests_util, windows, not(target_os = "horizon")))]
mod windows_anchored_file_tests {
    use super::{anchored_regular_file, open_regular_write, replace_regular_from_stage};

    #[test]
    fn parent_components_are_rejected_before_lexical_normalization() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("linked")).unwrap();
        std::fs::create_dir_all(root.join("outside")).unwrap();
        let secret = root.join("outside").join("secret.txt");
        std::fs::write(&secret, b"secret").unwrap();
        let escaped = root
            .join("linked")
            .join("..")
            .join("outside")
            .join("secret.txt");

        assert_eq!(
            anchored_regular_file(&escaped).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert_eq!(
            open_regular_write(&escaped, false, true)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert_eq!(std::fs::read(&secret).unwrap(), b"secret");

        let stage = root.join("stage.tmp");
        std::fs::write(&stage, b"new").unwrap();
        assert_eq!(
            replace_regular_from_stage(&stage, &escaped)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert_eq!(std::fs::read(&secret).unwrap(), b"secret");
        assert_eq!(std::fs::read(&stage).unwrap(), b"new");
    }
}

#[cfg(all(
    test,
    tests_util,
    not(target_os = "horizon"),
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
))]
mod anchored_replace_tests {
    use super::{replace_regular_from_stage, write_regular_atomic};

    #[test]
    fn anchored_stage_replace_updates_targets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("settings.ini");
        write_regular_atomic(&target, b"first").expect("create");
        let stage = dir.path().join("stage.tmp");
        std::fs::write(&stage, b"second").unwrap();
        replace_regular_from_stage(&stage, &target).expect("replace");
        assert_eq!(std::fs::read(&target).unwrap(), b"second");
        assert!(!stage.exists());
        write_regular_atomic(&target, b"third").expect("overwrite");
        assert_eq!(std::fs::read(&target).unwrap(), b"third");
    }
}
