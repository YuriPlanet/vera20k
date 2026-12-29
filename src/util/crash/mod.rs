//! Per-run crash capture, session markers and crash-directory maintenance.
//!
//! The runtime records one `logs/session.json` for the main game and a
//! per-run `<run-id>-session.json` for helpers and captures. Crash artifacts
//! live below `logs/crashes/<run-id>/`. Rust panics arrive through
//! [`record_panic`]; native signal/SEH handlers live in the platform modules.
//!
//! Everything here is best-effort: a read-only or full disk makes a warning
//! in the log, never a failed startup.

mod tail;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub mod analysis;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
mod breadcrumbs;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub mod history;
#[cfg(any(unix, test))]
pub mod minidump;
#[cfg(all(unix, not(target_os = "horizon")))]
mod unix;
#[cfg(windows)]
mod windows;

pub use tail::TailMirror;

/// Record a low-frequency lifecycle breadcrumb for later crash/hang reports.
/// Browser builds have no native crash capture and compile this to a no-op.
pub fn breadcrumb(label: &str, detail: u32) {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    breadcrumbs::record(label, detail);
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let _ = (label, detail);
}

/// Record a `stage/phase` breadcrumb without allocating.
pub fn breadcrumb_stage(stage: &str, phase: &str, detail: u32) {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    breadcrumbs::record_stage(stage, phase, detail);
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let _ = (stage, phase, detail);
}

/// `breadcrumb=` report lines for the newest retained entries.
pub fn breadcrumb_lines() -> String {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        return breadcrumbs::format_lines();
    }
    #[allow(unreachable_code)]
    String::new()
}

/// Handler-safe breadcrumb lines into a fixed buffer.
pub fn breadcrumb_async(buffer: &mut [u8]) -> usize {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        return breadcrumbs::fill_async(buffer);
    }
    #[allow(unreachable_code)]
    {
        let _ = buffer;
        0
    }
}

use crate::util::time::{SystemTime, UNIX_EPOCH};
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Crash directories kept for the main game before the oldest are removed.
pub const KEPT_CRASH_DIRS: usize = 10;
/// Total crash-directory bytes kept before the oldest are removed.
pub const MAX_CRASH_BYTES: u64 = 200 * 1024 * 1024;
/// Size cap for a single minidump file.
pub const MAX_MINIDUMP_BYTES: u64 = 64 * 1024 * 1024;
/// Crash/session text is metadata, not a log stream. Keep every parser and
/// retention/export decision bounded even if a user edits an artifact.
pub(crate) const MAX_CRASH_TEXT_BYTES: u64 = 256 * 1024;
/// Helper-owned crash dump target and the in-process fallback written after a
/// helper timeout. The fallback uses a separate file so a late helper rename
/// can never overwrite a dump the crashing process has already published.
pub(crate) const MINIDUMP_HELPER_NAME: &str = "minidump.dmp";
pub(crate) const MINIDUMP_FALLBACK_NAME: &str = "minidump-fallback.dmp";

/// Whether a dump file is the primary crash dump. History summaries,
/// diagnostics export and `--crash-summary` share this ordering so a fallback
/// dump always outranks optional hang dumps. Dumps written at crash time may
/// omit the exception stream; the fault recorded in `report.txt` is their hint.
pub(crate) fn is_primary_crash_dump(name: &str) -> bool {
    matches!(name, MINIDUMP_HELPER_NAME | MINIDUMP_FALLBACK_NAME)
}

/// One `write_status=` line shared by the Windows and Unix crash paths so
/// summaries and `--crash-history` parse the same field on every platform.
#[cfg(any(unix, windows))]
pub(crate) fn write_status_line(
    signal_ok: bool,
    report_ok: bool,
    dump_status_ok: bool,
) -> &'static str {
    if signal_ok && report_ok && dump_status_ok {
        "write_status=ok\n"
    } else if report_ok && dump_status_ok && !signal_ok {
        "write_status=failed (signal evidence may be incomplete)\n"
    } else if signal_ok {
        "write_status=failed (report evidence may be incomplete)\n"
    } else {
        "write_status=failed (crash evidence may be incomplete)\n"
    }
}

/// Helper- and capture-owned crash directories older than this are removed by
/// a later main-game or capture start. They never count toward the main game's
/// crash count or size limits.
const CAPTURE_CRASH_KEEP_SECS: u64 = 7 * 24 * 60 * 60;

/// Whether a crash directory belongs to a helper or capture run rather than
/// the main game. Those runs have their own expiry and export budget.
pub(crate) fn is_auxiliary_crash_run(run_id: &str) -> bool {
    run_id.starts_with("capture-") || run_id.starts_with("map-picture-")
}

fn metadata_is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        return crate::util::file_system::is_link(metadata);
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        metadata.file_type().is_symlink()
    }
}

/// Whether this metadata describes a real directory, not a symlink or other
/// reparse point to one elsewhere.
fn is_plain_dir_metadata(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_dir() && !metadata_is_link(metadata)
}

/// Whether this metadata describes a real regular file, not a symlink or
/// other reparse point.
pub(crate) fn is_plain_file_metadata(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_file() && !metadata_is_link(metadata)
}

/// Whether `path` is a real directory, not a symlink to one elsewhere.
fn is_plain_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| is_plain_dir_metadata(&meta))
}

/// Whether `path` is a real regular file (symlinks are rejected).
fn is_plain_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| is_plain_file_metadata(&meta))
}

/// Whether `path` is a real regular file or does not exist yet. Writing must
/// not follow an existing symlink, including a dangling one.
fn plain_file_or_missing(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) => is_plain_file_metadata(&meta),
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

/// Size of a non-empty real regular file; symlinks, reparse points, other
/// file types and empty files return `None`.
pub fn positive_plain_file_len(path: &Path) -> Option<u64> {
    let metadata = fs::symlink_metadata(path).ok()?;
    (is_plain_file_metadata(&metadata) && metadata.len() > 0).then_some(metadata.len())
}

fn not_regular_file(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{} is not a regular file", path.display()),
    )
}

fn create_new_plain_file(path: &Path, append: bool) -> io::Result<fs::File> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        return crate::util::file_system::create_new_regular(path, append);
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        if append {
            options.append(true);
        }
        options.open(path)
    }
}

fn open_regular_plain_file(path: &Path, append: bool, truncate: bool) -> io::Result<fs::File> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        return crate::util::file_system::open_regular_write(path, append, truncate);
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        if !plain_file_or_missing(path) {
            return Err(not_regular_file(path));
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true);
        if append {
            options.append(true);
        }
        if truncate {
            options.truncate(true);
        }
        options.open(path)
    }
}

pub(crate) fn open_append_plain_file(path: &Path, create: bool) -> io::Result<fs::File> {
    match open_regular_plain_file(path, true, false) {
        Ok(file) => Ok(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound && create => {
            match create_new_plain_file(path, true) {
                Ok(file) => Ok(file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    open_regular_plain_file(path, true, false)
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

fn open_truncate_plain_file(path: &Path) -> io::Result<fs::File> {
    match open_regular_plain_file(path, false, true) {
        Ok(file) => Ok(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match create_new_plain_file(path, false) {
                Ok(file) => Ok(file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    open_regular_plain_file(path, false, true)
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

fn write_plain_file(path: &Path, content: &[u8], create: bool) -> io::Result<()> {
    let mut file = match open_regular_plain_file(path, false, true) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound && create => {
            match create_new_plain_file(path, false) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    open_regular_plain_file(path, false, true)?
                }
                Err(error) => return Err(error),
            }
        }
        Err(error) => return Err(error),
    };
    file.write_all(content)?;
    file.flush()
}

fn read_regular_tail(path: &Path, max_bytes: u64) -> io::Result<(Vec<u8>, bool)> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = crate::util::file_system::regular_file(path)?;
        let len = file.metadata()?.len();
        let truncated = len > max_bytes;
        let start = len.saturating_sub(max_bytes);
        if start > 0 {
            file.seek(SeekFrom::Start(start))?;
        }
        let mut bytes = Vec::new();
        file.take(max_bytes).read_to_end(&mut bytes)?;
        return Ok((bytes, truncated));
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        use std::io::{Read, Seek, SeekFrom};
        if !is_plain_file(path) {
            return Err(not_regular_file(path));
        }
        let mut file = fs::File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata_is_link(&metadata) {
            return Err(not_regular_file(path));
        }
        let len = metadata.len();
        let truncated = len > max_bytes;
        let start = len.saturating_sub(max_bytes);
        if start > 0 {
            file.seek(SeekFrom::Start(start))?;
        }
        let mut bytes = Vec::new();
        file.take(max_bytes).read_to_end(&mut bytes)?;
        Ok((bytes, truncated))
    }
}

fn read_regular_text(path: &Path, max_bytes: u64) -> io::Result<String> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        use std::io::Read;
        let file = crate::util::file_system::regular_file(path)?;
        let mut bytes = Vec::new();
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            bytes.truncate(usize::try_from(max_bytes).unwrap_or(usize::MAX));
        }
        return Ok(String::from_utf8_lossy(&bytes).into_owned());
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        use std::io::Read;
        if !is_plain_file(path) {
            return Err(not_regular_file(path));
        }
        let file = fs::File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata_is_link(&metadata) {
            return Err(not_regular_file(path));
        }
        let mut bytes = Vec::new();
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            bytes.truncate(usize::try_from(max_bytes).unwrap_or(usize::MAX));
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn read_plain_text(path: &Path, max_bytes: u64) -> Option<String> {
    is_plain_file(path)
        .then(|| read_regular_text(path, max_bytes).ok())
        .flatten()
}

/// Crash-directory file helpers shared with diagnostics. The file-system
/// helpers hold a no-follow directory chain while opening the final entry, so
/// parent symlink/junction replacement cannot redirect these operations.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn write_text_file(crash_dir: &Path, name: &str, content: &[u8]) -> io::Result<()> {
    if !is_plain_dir(crash_dir) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a plain directory", crash_dir.display()),
        ));
    }
    write_plain_file(&crash_dir.join(name), content, true)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn append_text_file(crash_dir: &Path, name: &str, content: &[u8]) -> io::Result<()> {
    if !is_plain_dir(crash_dir) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a plain directory", crash_dir.display()),
        ));
    }
    let mut file = open_append_plain_file(&crash_dir.join(name), true)?;
    file.write_all(content)?;
    file.flush()
}

pub(crate) fn read_text_file(crash_dir: &Path, name: &str) -> io::Result<String> {
    if !is_plain_dir(crash_dir) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a plain directory", crash_dir.display()),
        ));
    }
    read_regular_text(&crash_dir.join(name), MAX_CRASH_TEXT_BYTES)
}

/// Whether a crash directory holds positive evidence of a crash, hang, panic,
/// or unclean exit. Clean sessions leave their directory behind too, so export
/// and history must not mistake them for crash records. Symlinked directories
/// and files are ignored so external files cannot pose as crash evidence.
pub(crate) fn has_crash_evidence(crash_dir: &Path) -> bool {
    if !is_plain_dir(crash_dir) {
        return false;
    }
    let report =
        read_plain_text(&crash_dir.join("report.txt"), MAX_CRASH_TEXT_BYTES).unwrap_or_default();
    for line in report.lines() {
        let line = line.trim();
        if matches!(line, "status=crash" | "status=panic" | "status=unclean") {
            return true;
        }
        if let Some(rest) = line.strip_prefix("event=") {
            let event = rest.split_whitespace().next().unwrap_or_default();
            if matches!(
                event,
                "native-crash"
                    | "native-signal"
                    | "native-fastfail"
                    | "native-abrupt-exit"
                    | "panic"
            ) {
                return true;
            }
        }
    }
    let Ok(entries) = fs::read_dir(crash_dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let Ok(name) = entry.file_name().into_string() else {
            return false;
        };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return false;
        };
        if !is_plain_file_metadata(&meta) {
            return false;
        }
        if name == "signal.txt" {
            // Every normal launch creates and truncates signal.txt before any
            // handler runs; only a handler actually writing a crash line makes
            // it evidence.
            return read_plain_text(&path, MAX_CRASH_TEXT_BYTES)
                .is_some_and(|text| text.chars().any(|ch| !ch.is_whitespace()));
        }
        if name.ends_with(".dmp") {
            return meta.len() > 0;
        }
        name.ends_with(".txt") && (name.starts_with("hang-") || name.starts_with("panic-"))
    })
}

/// GPU fields recorded in `meta.json` and `session.json` once graphics starts.
#[derive(Clone, Debug, Default)]
pub struct GpuInfo {
    pub name: String,
    pub backend: String,
    pub driver: String,
    pub driver_info: String,
}

struct Runtime {
    run_id: String,
    log_name: String,
    log_path: PathBuf,
    session_path: PathBuf,
    crash_dir: PathBuf,
    tail_path: PathBuf,
    /// False when `logs/crashes` or the run directory is not a real directory
    /// (for example a symlink) or could not be created; crash capture then
    /// stays off instead of writing somewhere outside the log folder.
    crash_writes_allowed: bool,
    started_at: String,
    gpu: Mutex<Option<GpuInfo>>,
    panic_files: Mutex<Vec<String>>,
    panic_seq: AtomicU64,
    /// Whether a player-facing panic dialog was actually shown for this run.
    panic_notified: AtomicBool,
    clean_marked: AtomicBool,
    /// Serializes `meta.json` / `session.json` writes and the clean-state read
    /// that decides what gets written to `session.json`.
    persist_lock: Mutex<()>,
    /// Serializes `report.txt` updates from the panic/crash path and the
    /// background system-event collector.
    report_lock: Mutex<()>,
    /// Live system-event completion already appended to this run's report;
    /// kept so rebuilding the report (clean exit, later refresh) keeps it.
    live_system_events: Mutex<Option<(String, String)>>,
}

/// Result of opening the current run's logging/session state.
pub struct RunStart {
    pub run_id: Option<String>,
    pub crash_dir: Option<PathBuf>,
    pub tail_path: Option<PathBuf>,
    pub warnings: Vec<String>,
    system_events: Option<crate::util::diagnostics::SystemEventRequest>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static STARTUP_WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn session_path_for(log_dir: &Path, log_name: &str) -> PathBuf {
    if log_name == "ra2" {
        log_dir.join("session.json")
    } else {
        log_dir.join(format!("{log_name}-session.json"))
    }
}

fn utc_compact(time: SystemTime) -> String {
    crate::util::logging::utc_timestamp(time)
        .chars()
        .filter(|c| *c != '-' && *c != ':')
        .collect()
}

fn utc_compact_with_millis(time: SystemTime) -> String {
    let millis = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.subsec_millis());
    format!("{}-{millis:03}", utc_compact(time))
}

fn build_hash() -> &'static str {
    option_env!("VERA20K_NETWORK_BUILD").unwrap_or("unknown")
}

fn build_meta_json(runtime: &Runtime) -> serde_json::Value {
    let gpu = runtime
        .gpu
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let gpu_json = gpu.as_ref().map_or(serde_json::Value::Null, |gpu| {
        serde_json::json!({
            "name": gpu.name,
            "backend": gpu.backend,
            "driver": gpu.driver,
            "driver_info": gpu.driver_info,
        })
    });
    serde_json::json!({
        "run_id": runtime.run_id,
        "log_name": runtime.log_name,
        "started_at": runtime.started_at,
        "version": crate::util::version::GAME_VERSION,
        "build_hash": build_hash(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "pid": std::process::id(),
        "log_file": runtime.log_path.file_name().and_then(|n| n.to_str()),
        "diagnostic": crate::util::diagnostics::is_active(),
        "executable": std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
        "gpu": gpu_json,
    })
}

fn build_session_json(runtime: &Runtime, clean: bool, ended_at: Option<&str>) -> serde_json::Value {
    let gpu = runtime
        .gpu
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let mut document = serde_json::json!({
        "run_id": runtime.run_id,
        "log_name": runtime.log_name,
        "pid": std::process::id(),
        "started_at": runtime.started_at,
        "clean": clean,
        "build_version": crate::util::version::GAME_VERSION,
        "build_hash": build_hash(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "log_file": runtime.log_path.file_name().and_then(|n| n.to_str()),
        "diagnostic": crate::util::diagnostics::is_active(),
        "environment": environment_summary(),
        "gpu": gpu.map(|gpu| serde_json::json!({
            "name": gpu.name,
            "backend": gpu.backend,
            "driver": gpu.driver,
            "driver_info": gpu.driver_info,
        })),
    });
    if let Some(ended_at) = ended_at
        && let Some(object) = document.as_object_mut()
    {
        object.insert(
            "ended_at".to_owned(),
            serde_json::Value::String(ended_at.to_owned()),
        );
    }
    document
}

fn environment_summary() -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for key in [
        "XDG_SESSION_TYPE",
        "XDG_CURRENT_DESKTOP",
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "SESSIONNAME",
    ] {
        if let Ok(value) = std::env::var(key) {
            map.insert(key.to_owned(), serde_json::Value::String(value));
        }
    }
    serde_json::Value::Object(map)
}

fn atomic_write(path: &Path, content: &[u8]) -> io::Result<()> {
    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);
    atomic_write_with_seq(path, content, &TEMP_SEQ)
}

fn atomic_write_with_seq(path: &Path, content: &[u8], temp_seq: &AtomicU64) -> io::Result<()> {
    if !plain_file_or_missing(path) {
        return Err(not_regular_file(path));
    }
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "session".to_owned());
    for _ in 0..64 {
        let seq = temp_seq.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_file_name(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));
        let mut file = match create_new_plain_file(&temp, false) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let write_result = file.write_all(content).and_then(|()| file.flush());
        drop(file);
        let result = write_result
            .and_then(|()| crate::util::file_system::replace_regular_from_stage(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        return result;
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("no free temporary name for {}", path.display()),
    ))
}

fn read_previous_session(path: &Path) -> PreviousSession {
    let text = match read_regular_text(path, MAX_CRASH_TEXT_BYTES) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return PreviousSession::Missing,
        Err(error) => return PreviousSession::Corrupt(error.to_string()),
    };
    let value: serde_json::Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => return PreviousSession::Corrupt(error.to_string()),
    };
    let Some(run_id) = value.get("run_id").and_then(|v| v.as_str()) else {
        return PreviousSession::Corrupt("missing run_id".to_owned());
    };
    if value.get("clean").and_then(|v| v.as_bool()) == Some(true) {
        PreviousSession::Clean(run_id.to_owned())
    } else {
        PreviousSession::Unclean(run_id.to_owned())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PreviousSession {
    Missing,
    Clean(String),
    Unclean(String),
    Corrupt(String),
}

/// A previous session's run id names exactly one plain directory below
/// `logs/crashes`. A corrupted session file must not be able to name `.`, a
/// drive-relative path (`C:` / `C:foo` on Windows), a path with separators, or
/// a Windows device name.
fn usable_run_id(run_id: &str) -> bool {
    if run_id.is_empty()
        || run_id.ends_with('.')
        || run_id.ends_with(' ')
        || run_id.starts_with(' ')
        || run_id.chars().any(|ch| {
            ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
    {
        return false;
    }
    let base = run_id
        .split('.')
        .next()
        .unwrap_or(run_id)
        .trim_end_matches(|ch: char| ch == ' ' || ch == '.')
        .to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || matches!(
        base.strip_prefix("COM")
            .or_else(|| base.strip_prefix("LPT")),
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
    ) {
        return false;
    }
    let mut components = Path::new(run_id).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(part)), None) if part.to_str() == Some(run_id)
    )
}

/// Make sure `dir` is an existing real directory, not a symlink or a regular
/// file. A missing directory is created; any other failure disables crash
/// writes instead of following a link.
fn ensure_plain_dir(dir: &Path, warnings: &mut Vec<String>) -> bool {
    match fs::symlink_metadata(dir) {
        Ok(meta) if is_plain_dir_metadata(&meta) => return true,
        Ok(_) => {
            warnings.push(format!(
                "Crash directory {} is not a plain directory; crash capture is disabled",
                dir.display()
            ));
            return false;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            warnings.push(format!(
                "Could not inspect crash directory {}: {error}; crash capture is disabled",
                dir.display()
            ));
            return false;
        }
    }
    if let Err(error) = fs::create_dir_all(dir) {
        warnings.push(format!(
            "Could not create crash directory {}: {error}; crash capture is disabled",
            dir.display()
        ));
        return false;
    }
    if is_plain_dir(dir) {
        true
    } else {
        warnings.push(format!(
            "Crash directory {} is not a plain directory; crash capture is disabled",
            dir.display()
        ));
        false
    }
}

/// Create (or verify) the previous unclean run's real directory and its
/// inferred metadata/report, without following symlinks. Returns true only
/// when `crashes_dir/<run_id>` is a plain directory.
fn ensure_previous_crash_artifacts(
    crashes_dir: &Path,
    run_id: &str,
    log_name: &str,
    warnings: &mut Vec<String>,
) -> bool {
    if !usable_run_id(run_id) {
        warnings.push(format!(
            "previous session has an unusable run_id {run_id:?}"
        ));
        return false;
    }
    if !is_plain_dir(crashes_dir) {
        return false;
    }
    let dir = crashes_dir.join(run_id);
    match fs::symlink_metadata(&dir) {
        Ok(meta) if is_plain_dir_metadata(&meta) => {}
        Ok(_) => {
            warnings.push(format!(
                "Previous crash directory {} is not a plain directory; leaving it alone",
                dir.display()
            ));
            return false;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Err(error) = fs::create_dir(&dir) {
                if error.kind() != io::ErrorKind::AlreadyExists {
                    warnings.push(format!(
                        "could not create previous crash directory {}: {error}",
                        dir.display()
                    ));
                    return false;
                }
            }
        }
        Err(error) => {
            warnings.push(format!(
                "could not inspect previous crash directory {}: {error}",
                dir.display()
            ));
            return false;
        }
    }
    if !is_plain_dir(&dir) {
        warnings.push(format!(
            "Previous crash directory {} is not a plain directory; leaving it alone",
            dir.display()
        ));
        return false;
    }
    let meta = dir.join("meta.json");
    match fs::symlink_metadata(&meta) {
        Ok(entry) if is_plain_file_metadata(&entry) => {}
        Ok(_) => warnings.push(format!(
            "previous crash metadata {} is not a regular file; leaving it alone",
            meta.display()
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let document = serde_json::json!({
                "run_id": run_id,
                "log_name": log_name,
                "inferred": "unclean session; no runtime metadata was written",
            });
            let text = serde_json::to_string_pretty(&document).unwrap_or_default();
            if let Err(error) = write_new_plain_file(&meta, text.as_bytes()) {
                warnings.push(format!(
                    "could not write previous meta.json {}: {error}",
                    meta.display()
                ));
            }
        }
        Err(error) => warnings.push(format!(
            "could not inspect previous meta.json {}: {error}",
            meta.display()
        )),
    }
    let report = dir.join("report.txt");
    let note = "status=unclean\nsummary=Previous run did not exit cleanly; no native crash report was written before exit.\n";
    match fs::symlink_metadata(&report) {
        Ok(entry) if is_plain_file_metadata(&entry) => {
            if let Ok(existing) = read_regular_text(&report, MAX_CRASH_TEXT_BYTES)
                && !existing.contains("status=unclean")
                && !existing.contains("event=native-crash")
                && !existing.contains("event=native-fastfail")
                && !existing.contains("event=native-abrupt-exit")
                && !existing.contains("event=native-signal")
                && !existing.contains("event=panic")
                && let Err(error) = open_append_plain_file(&report, false).and_then(|mut f| {
                    writeln!(f, "\nstatus=unclean\nsummary=Previous run did not exit cleanly; see signal.txt if present.")?;
                    f.flush()
                })
            {
                warnings.push(format!("could not update previous report.txt {}: {error}", report.display()));
            }
        }
        Ok(_) => warnings.push(format!(
            "previous crash report {} is not a regular file; leaving it alone",
            report.display()
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Err(error) = write_new_plain_file(&report, note.as_bytes()) {
                warnings.push(format!(
                    "could not write previous report.txt {}: {error}",
                    report.display()
                ));
            }
        }
        Err(error) => warnings.push(format!(
            "could not inspect previous report.txt {}: {error}",
            report.display()
        )),
    }
    true
}

/// Create a file that must not already exist, so a pre-existing symlink (even
/// a dangling one) cannot redirect the write.
fn write_new_plain_file(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut file = create_new_plain_file(path, false)?;
    file.write_all(content)?;
    file.flush()
}

/// Create a fresh run directory below the verified `crashes` directory. An
/// existing path (directory, file or symlink) is never reused or followed;
/// collisions get a numeric suffix.
fn create_fresh_run_dir(crashes_dir: &Path, base_run_id: &str) -> io::Result<(String, PathBuf)> {
    let mut last_error = None;
    for attempt in 0..64u32 {
        let run_id = if attempt == 0 {
            base_run_id.to_owned()
        } else {
            format!("{base_run_id}-{}", attempt + 1)
        };
        let dir = crashes_dir.join(&run_id);
        match fs::symlink_metadata(&dir) {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        }
        match fs::create_dir(&dir) {
            Ok(()) => {
                if is_plain_dir(&dir) {
                    return Ok((run_id, dir));
                }
                last_error = Some(io::Error::other("created path is not a plain directory"));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| io::Error::other("no unused crash directory name")))
}

fn directory_size(path: &Path) -> u64 {
    if !is_plain_dir(path) {
        return 0;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let entry_path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&entry_path) else {
            continue;
        };
        // Never follow nested symlinks out of the crash directory.
        if metadata_is_link(&meta) {
            continue;
        }
        if meta.file_type().is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.file_type().is_dir() {
            total = total.saturating_add(directory_size(&entry_path));
        }
    }
    total
}

/// Remove only expired helper- or capture-owned crash directories. A helper or
/// capture may run in parallel with the main game or another auxiliary run, so
/// this never touches main crash evidence or a recent auxiliary run.
fn prune_stale_aux_crash_dirs(dir: &Path, now: SystemTime) -> Vec<String> {
    let mut warnings = Vec::new();
    if !is_plain_dir(dir) {
        return warnings;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return warnings;
    };
    let now_secs = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let cutoff = now_secs.saturating_sub(CAPTURE_CRASH_KEEP_SECS);
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !is_auxiliary_crash_run(name) {
            continue;
        }
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !is_plain_dir_metadata(&metadata) {
            continue;
        }
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(u64::MAX, |since| since.as_secs());
        if modified >= cutoff {
            continue;
        }
        if let Err(error) = fs::remove_dir_all(&path) {
            warnings.push(format!(
                "could not remove expired auxiliary crash directory {}: {error}",
                path.display()
            ));
        }
    }
    warnings
}

fn prune_crash_dirs(
    dir: &Path,
    keep_count: usize,
    max_bytes: u64,
    protected_run_id: Option<&str>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    if !is_plain_dir(dir) {
        return warnings;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return warnings;
    };
    let protected = |path: &Path| {
        protected_run_id
            .is_some_and(|run_id| path.file_name().and_then(|name| name.to_str()) == Some(run_id))
    };
    // Clean-session directories are not crash records. Remove them on sight
    // and keep them out of the crash retention budget so normal launches can
    // never push real crash evidence out of history or diagnostics export.
    let mut dirs: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if is_auxiliary_crash_run(name) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !is_plain_dir_metadata(&meta) {
            continue;
        }
        if !has_crash_evidence(&path) {
            let report =
                read_plain_text(&path.join("report.txt"), MAX_CRASH_TEXT_BYTES).unwrap_or_default();
            let status = report
                .lines()
                .filter_map(|line| line.trim().strip_prefix("status="))
                .map(str::trim)
                .next_back()
                .unwrap_or("running");
            if status == "clean" {
                if protected(&path) {
                    continue;
                }
                if let Err(error) = fs::remove_dir_all(&path) {
                    warnings.push(format!(
                        "could not remove clean crash directory {}: {error}",
                        path.display()
                    ));
                }
                continue;
            }
            // A directory still marked running may belong to a live helper;
            // leave it alone and outside the budget. Unclean or report-only
            // crash records are real history and stay under the retention cap.
            if status == "running" {
                continue;
            }
        }
        let size = directory_size(&path);
        dirs.push((path, size, meta.modified().unwrap_or(std::time::UNIX_EPOCH)));
    }
    dirs.sort_by_key(|(path, _, modified)| (*modified, path.file_name().map(|n| n.to_owned())));
    let mut total: u64 = dirs.iter().map(|(_, size, _)| *size).sum();
    while dirs.len() > keep_count || total > max_bytes {
        let Some(index) = dirs.iter().position(|(path, _, _)| !protected(path)) else {
            break;
        };
        let (path, size, _) = dirs.remove(index);
        match fs::remove_dir_all(&path) {
            Ok(()) => total = total.saturating_sub(size),
            Err(error) => {
                warnings.push(format!(
                    "could not remove old crash directory {}: {error}",
                    path.display()
                ));
                break;
            }
        }
    }
    warnings
}

fn system_evidence_hint() -> &'static str {
    #[cfg(windows)]
    {
        "%LOCALAPPDATA%\\CrashDumps and %ProgramData%\\Microsoft\\Windows\\WER"
    }
    #[cfg(target_os = "macos")]
    {
        "~/Library/Logs/DiagnosticReports"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "coredumpctl list / coredumpctl info <pid>"
    }
    #[cfg(not(any(unix, windows)))]
    {
        "none on this platform"
    }
}

fn build_report(runtime: &Runtime, event: &str, dump_status: &str, panic_summary: &str) -> String {
    let heartbeat = crate::util::observability::heartbeat_json();
    let panics = runtime
        .panic_files
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let mut report = String::new();
    let live_system_events = runtime
        .live_system_events
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let system_events = match read_text_file(&runtime.crash_dir, "system.txt") {
        Ok(text) => {
            if text.lines().any(|line| line.trim() == "status=ok") {
                "written (see system.txt)"
            } else {
                "unavailable (see system.txt)"
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match live_system_events.as_ref() {
                Some((collection, _)) if collection.starts_with("written") => {
                    "written (see system.txt)"
                }
                Some((collection, _)) if collection.starts_with("unavailable") => "unavailable",
                _ => "pending (collected on next startup when available)",
            }
        }
        Err(_) => "unavailable (see system.txt)",
    };
    let status = match event {
        "running" => "running",
        "clean-exit" => "clean",
        "panic" => "panic",
        _ => "crash",
    };
    let replay = if is_plain_file(&runtime.crash_dir.join("replay.txt")) {
        "recorded (see replay.txt)"
    } else {
        "none recorded yet"
    };
    report.push_str(&format!(
        "run_id={}\nlog_name={}\nstarted_at={}\nversion={}\nbuild_hash={}\nos={}\narch={}\npid={}\nstatus={}\nevent={}\ndump_status={}\ndiagnostic={}\ntail_note=tail mirror is appended by the log writer and may miss the last buffered batch\nsystem_events={}\nsystem_evidence={}\nreplay={}\npanic_notified={}\n",
        runtime.run_id,
        runtime.log_name,
        runtime.started_at,
        crate::util::version::GAME_VERSION,
        build_hash(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::process::id(),
        status,
        event,
        dump_status,
        crate::util::diagnostics::is_active(),
        system_events,
        system_evidence_hint(),
        replay,
        runtime.panic_notified.load(Ordering::Acquire),
    ));
    let integrity = crate::util::logging::log_integrity();
    report.push_str(&format!(
        "log_incomplete={}\nlog_dropped_records={}\nlog_error_overflow={}\nlog_write_failures={}\nlog_lost_write_lines={}\nlog_emergency_capped={}\nlog_emergency_failed={}\nlog_writer_panicked={}\n",
        integrity.incomplete(),
        integrity.dropped,
        integrity.error_overflow,
        integrity.write_failures,
        integrity.lost_write_lines,
        integrity.emergency_capped,
        integrity.emergency_failed,
        integrity.writer_panicked,
    ));
    report.push_str("heartbeat=");
    report.push_str(&heartbeat);
    report.push('\n');
    report.push_str(&breadcrumb_lines());
    if !panic_summary.is_empty() {
        report.push_str("panic_summary=\n");
        report.push_str(panic_summary);
        if !panic_summary.ends_with('\n') {
            report.push('\n');
        }
    }
    report.push_str(&format!("panic_files={}\n", panics.join(",")));
    if let Some((collection, summary)) = &live_system_events {
        report.push_str("system_collection=");
        report.push_str(collection);
        report.push('\n');
        report.push_str("system_summary=");
        report.push_str(summary);
        report.push('\n');
    }
    report
}

fn refresh_report(runtime: &Runtime, event: &str, dump_status: &str, panic_summary: &str) {
    let _guard = runtime
        .report_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    write_report_locked(runtime, event, dump_status, panic_summary);
}

fn write_report_locked(runtime: &Runtime, event: &str, dump_status: &str, panic_summary: &str) {
    if !runtime.crash_dir_writable() {
        return;
    }
    let path = runtime.crash_dir.join("report.txt");
    if !plain_file_or_missing(&path) {
        return;
    }
    let report = build_report(runtime, event, dump_status, panic_summary);
    let _ = write_plain_file(&path, report.as_bytes(), true);
}

/// Remember the live run's system-event completion fields so a later report
/// rebuild for the same run keeps them. Call while holding `report_lock`.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn record_live_system_events(collection: &str, summary: &str) {
    if let Some(runtime) = RUNTIME.get() {
        let mut recorded = runtime
            .live_system_events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *recorded = Some((collection.to_owned(), summary.to_owned()));
    }
}

/// Run `action` while holding the current run's report lock, so a panic report
/// rewrite and the background system-event patch cannot overwrite each other.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn with_report_lock(crash_dir: &Path, action: impl FnOnce()) {
    if let Some(runtime) = RUNTIME.get()
        && runtime.crash_dir == crash_dir
    {
        let _guard = runtime
            .report_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        action();
    } else {
        action();
    }
}

impl Runtime {
    fn crash_dir_writable(&self) -> bool {
        self.crash_writes_allowed && is_plain_dir(&self.crash_dir)
    }

    fn write_meta(&self) {
        let _guard = self
            .persist_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.write_meta_locked();
    }

    fn write_meta_locked(&self) {
        if !self.crash_dir_writable() {
            return;
        }
        let path = self.crash_dir.join("meta.json");
        if !plain_file_or_missing(&path) {
            return;
        }
        let document = build_meta_json(self);
        if let Ok(text) = serde_json::to_string_pretty(&document)
            && let Err(error) = atomic_write(&path, text.as_bytes())
        {
            log::warn!("Could not write crash metadata: {error}");
        }
    }

    fn write_session(&self, clean: bool) {
        let _guard = self
            .persist_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.write_session_locked(clean);
    }

    /// Write `session.json` and `meta.json` while holding `persist_lock`.
    /// `always_session` keeps the callers that refresh status records even
    /// after a clean exit; otherwise a clean session is never rewritten.
    /// `clean_marked` is read under the lock, so a background status refresh
    /// cannot turn a clean exit into an unclean one.
    fn persist_state(&self, always_session: bool) {
        let _guard = self
            .persist_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let clean = self.clean_marked.load(Ordering::Acquire);
        if always_session || !clean {
            self.write_session_locked(clean);
        }
        self.write_meta_locked();
    }

    fn write_session_locked(&self, clean: bool) {
        let ended = if clean {
            Some(crate::util::logging::utc_timestamp(SystemTime::now()))
        } else {
            None
        };
        let document = build_session_json(self, clean, ended.as_deref());
        if let Ok(text) = serde_json::to_string_pretty(&document)
            && let Err(error) = atomic_write(&self.session_path, text.as_bytes())
        {
            log::warn!(
                "Could not write session record {}: {error}",
                self.session_path.display()
            );
        }
    }

    fn record_panic_file(
        &self,
        info: &str,
        backtrace: &str,
        thread_name: &str,
        first: bool,
    ) -> Option<PathBuf> {
        if !self.crash_dir_writable() {
            return None;
        }
        let now = SystemTime::now();
        let tid = current_tid();
        let seq = self.panic_seq.fetch_add(1, Ordering::Relaxed);
        let stamp = utc_compact_with_millis(now);
        let file_name = if seq == 0 {
            format!("panic-{tid}-{stamp}.txt")
        } else {
            format!("panic-{tid}-{stamp}-{seq}.txt")
        };
        let path = self.crash_dir.join(&file_name);
        let gpu = self.gpu.try_lock().ok().and_then(|gpu| gpu.clone());
        let gpu_text = gpu.map_or_else(
            || "unknown".to_owned(),
            |gpu| {
                format!(
                    "{} ({}, driver {} {})",
                    gpu.name, gpu.backend, gpu.driver, gpu.driver_info
                )
            },
        );
        let body = format!(
            "VERA20k panic\nrun_id={}\nlog_name={}\ntime={}\nthread={}\ntid={}\ngpu={}\nheartbeat={}\n{}\nfirst_panic={}\n\n{}\n\n{}",
            self.run_id,
            self.log_name,
            crate::util::logging::utc_timestamp(now),
            if thread_name.is_empty() {
                "unnamed"
            } else {
                thread_name
            },
            tid,
            gpu_text,
            crate::util::observability::heartbeat_json(),
            breadcrumb_lines(),
            first,
            info,
            backtrace,
        );
        let written = create_new_plain_file(&path, false)
            .and_then(|mut file| {
                file.write_all(body.as_bytes())?;
                file.flush()
            })
            .is_ok();
        if !written {
            // A same-millisecond collision must not drop the record.
            let fallback = self.crash_dir.join(format!(
                "panic-{tid}-{stamp}-{seq}-{}.txt",
                std::process::id()
            ));
            if create_new_plain_file(&fallback, false)
                .and_then(|mut file| {
                    file.write_all(body.as_bytes())?;
                    file.flush()
                })
                .is_err()
            {
                return None;
            }
            self.panic_files
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(
                    fallback
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                );
            return Some(fallback);
        }
        self.panic_files
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(file_name);
        Some(path)
    }

    fn write_except_copy(&self, report: &str) {
        if !self.crash_dir_writable() {
            return;
        }
        let path = self.crash_dir.join("except.txt");
        let _ = write_plain_file(&path, report.as_bytes(), true);
    }

    fn mark_clean(&self) {
        if self
            .clean_marked
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        // A normal exit must not leave the armed minidump template behind;
        // after this point a late fatal signal reports dump_status=unavailable.
        breadcrumb("run/clean_exit", 0);
        #[cfg(all(unix, not(target_os = "horizon")))]
        unix::discard_pending_dump();
        self.write_session(true);
        // Record the clean exit in this run's report so diagnostics exported
        // after the game closes do not show it as still running. A panic
        // report, even from a worker that the main thread survived, stays a
        // panic report and is never overwritten by a clean exit.
        let _guard = self
            .report_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let has_panic = !self
            .panic_files
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty();
        if !has_panic {
            write_report_locked(self, "clean-exit", "not-needed", "");
        }
    }
}

/// Numeric OS thread id for panic filenames and signal reports.
pub fn current_tid() -> u64 {
    #[cfg(windows)]
    let tid = windows::current_tid();
    #[cfg(all(unix, not(target_os = "horizon")))]
    let tid = unix::current_tid();
    #[cfg(not(any(windows, all(unix, not(target_os = "horizon")))))]
    let tid = std::process::id() as u64;
    tid
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CrashRetention {
    /// The main game owns global crash-directory retention.
    Main,
    /// Hidden helpers use per-run session markers and never prune crashes.
    Helper,
    /// Captures leave the main game's crash evidence alone and only expire
    /// their own old directories.
    Capture,
}

fn start_in(
    log_dir: &Path,
    log_name: &str,
    session_name: &str,
    log_path: &Path,
    now: SystemTime,
) -> (Runtime, RunStart) {
    start_in_with(
        log_dir,
        log_name,
        session_name,
        log_path,
        now,
        CrashRetention::Main,
    )
}

fn start_in_with(
    log_dir: &Path,
    log_name: &str,
    session_name: &str,
    log_path: &Path,
    now: SystemTime,
    retention: CrashRetention,
) -> (Runtime, RunStart) {
    let session_path = session_path_for(log_dir, session_name);
    let crashes_dir = log_dir.join("crashes");
    let now_epoch = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let previous_last_seen = fs::metadata(log_path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(now_epoch, |since| since.as_secs());
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let previous_last_seen = now_epoch;
    let mut warnings = Vec::new();
    let crashes_root_ok = ensure_plain_dir(&crashes_dir, &mut warnings);
    let mut pending_system_events = None;
    let mut protect_previous: Option<String> = None;
    let previous = if retention == CrashRetention::Helper {
        // Parallel helpers are allowed, so another helper's live session file
        // must never be mistaken for a previous crashed run.
        PreviousSession::Missing
    } else {
        read_previous_session(&session_path)
    };
    match previous {
        PreviousSession::Missing | PreviousSession::Clean(_) => {}
        PreviousSession::Unclean(run_id) => {
            warnings.push(format!("Previous run {run_id} did not exit cleanly"));
            let recovered = crashes_root_ok
                && ensure_previous_crash_artifacts(&crashes_dir, &run_id, log_name, &mut warnings);
            if recovered && usable_run_id(&run_id) {
                let previous_dir = crashes_dir.join(&run_id);
                protect_previous = Some(run_id.clone());
                if plain_file_or_missing(&previous_dir.join("report.txt"))
                    && plain_file_or_missing(&previous_dir.join("system.txt"))
                {
                    pending_system_events = Some(crate::util::diagnostics::SystemEventRequest {
                        run_id: run_id.clone(),
                        crash_dir: previous_dir,
                        trigger: "unclean-session".to_owned(),
                        window_start: previous_last_seen.saturating_sub(60),
                        window_end: now_epoch.saturating_add(30),
                    });
                } else {
                    warnings.push(format!(
                        "Previous crash directory {} contains symlinked report files; skipping system event collection",
                        previous_dir.display()
                    ));
                }
            }
        }
        PreviousSession::Corrupt(error) => {
            warnings.push(format!(
                "Previous session record could not be read ({error}); treating the previous exit as unknown"
            ));
        }
    }
    // Prune after preserving the previous unclean run: otherwise newer hidden
    // capture runs can push its minidump and signal files out of retention
    // before the next main launch reports them. Only the main game prunes the
    // global crash directories; helpers leave retention to it, and captures
    // only expire their own old directories.
    match retention {
        CrashRetention::Main if crashes_root_ok => {
            warnings.extend(prune_crash_dirs(
                &crashes_dir,
                KEPT_CRASH_DIRS,
                MAX_CRASH_BYTES,
                protect_previous.as_deref(),
            ));
            // Helper and capture directories have their own budget and
            // expiry, so they never push main-game crash evidence out.
            warnings.extend(prune_stale_aux_crash_dirs(&crashes_dir, now));
        }
        CrashRetention::Main | CrashRetention::Helper => {}
        CrashRetention::Capture if crashes_root_ok => {
            warnings.extend(prune_stale_aux_crash_dirs(&crashes_dir, now));
        }
        CrashRetention::Capture => {}
    }
    let started_at = crate::util::logging::utc_timestamp(now);
    let base_run_id = format!("{log_name}-{}-{}", utc_compact(now), std::process::id());
    let (run_id, crash_dir, crash_writes_allowed) = if crashes_root_ok {
        match create_fresh_run_dir(&crashes_dir, &base_run_id) {
            Ok((run_id, crash_dir)) => (run_id, crash_dir, true),
            Err(error) => {
                let crash_dir = crashes_dir.join(&base_run_id);
                warnings.push(format!(
                    "Could not create crash directory {}: {error}; crash capture is disabled",
                    crash_dir.display()
                ));
                (base_run_id, crash_dir, false)
            }
        }
    } else {
        (base_run_id.clone(), crashes_dir.join(&base_run_id), false)
    };
    let tail_path = crash_dir.join(format!("{log_name}-tail.log"));
    let runtime = Runtime {
        run_id,
        log_name: log_name.to_owned(),
        log_path: log_path.to_path_buf(),
        session_path,
        crash_dir,
        tail_path,
        crash_writes_allowed,
        started_at,
        gpu: Mutex::new(None),
        panic_files: Mutex::new(Vec::new()),
        panic_seq: AtomicU64::new(0),
        panic_notified: AtomicBool::new(false),
        clean_marked: AtomicBool::new(false),
        persist_lock: Mutex::new(()),
        report_lock: Mutex::new(()),
        live_system_events: Mutex::new(None),
    };
    runtime.write_meta();
    refresh_report(&runtime, "running", "pending", "");
    runtime.write_session(false);
    let run_start = RunStart {
        run_id: Some(runtime.run_id.clone()),
        crash_dir: crash_writes_allowed.then(|| runtime.crash_dir.clone()),
        tail_path: crash_writes_allowed.then(|| runtime.tail_path.clone()),
        warnings: warnings.clone(),
        system_events: pending_system_events,
    };
    *STARTUP_WARNINGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = warnings;
    (runtime, run_start)
}

fn finish_start((runtime, mut start): (Runtime, RunStart)) -> RunStart {
    let pending_events = start.system_events.take();
    let _ = RUNTIME.set(runtime);
    breadcrumb("run/start", 0);
    if let Some(request) = pending_events {
        crate::util::diagnostics::spawn_system_event_collection(request);
    }
    start
}

/// Open the main game's session and crash directory before rotating the log.
/// The main game owns global crash-directory retention.
pub fn begin_run(
    log_dir: &Path,
    log_name: &str,
    session_name: &str,
    log_path: &Path,
    now: SystemTime,
) -> RunStart {
    finish_start(start_in(log_dir, log_name, session_name, log_path, now))
}

/// Open a hidden helper run (`--map-picture`) with a per-run session marker
/// and without pruning the main game's crash directories. Parallel helpers
/// never share a log stream or session file; helpers do not perform
/// previous-session recovery because another helper's live session is
/// indistinguishable from a crashed one without cross-process liveness checks.
pub fn begin_helper_run(
    log_dir: &Path,
    log_name: &str,
    session_name: &str,
    log_path: &Path,
    now: SystemTime,
) -> RunStart {
    finish_start(start_in_with(
        log_dir,
        log_name,
        session_name,
        log_path,
        now,
        CrashRetention::Helper,
    ))
}

/// Open a capture harness run without touching the main game's crash retention
/// or its session. Capture session names are unique per run, so there is no
/// previous capture session to recover; crash directories still use the
/// `capture-<UTC>-<pid>` run id, and only expired capture-owned directories
/// are removed.
pub fn begin_capture_run(
    log_dir: &Path,
    session_name: &str,
    log_path: &Path,
    now: SystemTime,
) -> RunStart {
    finish_start(start_in_with(
        log_dir,
        "capture",
        session_name,
        log_path,
        now,
        CrashRetention::Capture,
    ))
}

/// Rewrite the session and metadata diagnostic flag after diagnostic mode
/// disables itself; crash reports read the flag again when they are written.
pub fn refresh_diagnostic_state() {
    let Some(runtime) = RUNTIME.get() else {
        return;
    };
    runtime.persist_state(false);
}

/// Warnings gathered before the logger existed; log them once a logger is installed.
pub fn take_startup_warnings() -> Vec<String> {
    std::mem::take(
        &mut *STARTUP_WARNINGS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// Record a Rust panic in this run's crash directory. Returns the per-panic file.
pub fn record_panic(
    info: &str,
    backtrace: &str,
    thread_name: &str,
    first: bool,
) -> Option<PathBuf> {
    let runtime = RUNTIME.get()?;
    let path = runtime.record_panic_file(info, backtrace, thread_name, first);
    let summary = format!(
        "thread={} first={} file={}",
        if thread_name.is_empty() {
            "unnamed"
        } else {
            thread_name
        },
        first,
        path.as_ref().and_then(|p| p.file_name()).map_or_else(
            || "unwritten".to_owned(),
            |n| n.to_string_lossy().into_owned()
        ),
    );
    refresh_report(
        runtime,
        "panic",
        "skipped: rust panic (no minidump requested)",
        &summary,
    );
    path
}

fn append_panic_notified(report_path: &Path) -> io::Result<()> {
    if let Some(dir) = report_path.parent()
        && !is_plain_dir(dir)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "report directory is not a plain directory",
        ));
    }
    let mut file = open_append_plain_file(report_path, true)?;
    writeln!(file, "panic_notified=true")?;
    file.flush()
}

/// Note that the panic reporter actually showed a player-facing fatal box.
/// `report.txt` can then be recognized by the crash helper as already
/// explained, instead of treating every `event=panic` (including a worker
/// panic that showed nothing) as if the player had been notified.
pub fn note_panic_notified() {
    let Some(runtime) = RUNTIME.get() else {
        return;
    };
    if !runtime.crash_dir_writable() {
        return;
    }
    if runtime.panic_notified.swap(true, Ordering::AcqRel) {
        return;
    }
    let _guard = runtime
        .report_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let report_path = runtime.crash_dir.join("report.txt");
    if let Err(error) = append_panic_notified(&report_path) {
        log::warn!("Could not update crash report panic notification state: {error}");
    }
}

/// Copy the retail-compatible `except.txt` text into the crash directory.
pub fn write_except_copy(report: &str) {
    if let Some(runtime) = RUNTIME.get() {
        runtime.write_except_copy(report);
    }
}

/// Record GPU identity in `meta.json` and `session.json`.
pub fn set_gpu_info(name: &str, backend: &str, driver: &str, driver_info: &str) {
    let Some(runtime) = RUNTIME.get() else {
        return;
    };
    *runtime
        .gpu
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(GpuInfo {
        name: name.to_owned(),
        backend: backend.to_owned(),
        driver: driver.to_owned(),
        driver_info: driver_info.to_owned(),
    });
    runtime.persist_state(true);
}

/// Mark this run's session file clean and record its end time.
pub fn mark_run_clean() {
    if let Some(runtime) = RUNTIME.get() {
        runtime.mark_clean();
    }
}

/// Directory for the current run's crash artifacts, when one is active.
pub fn crash_directory() -> Option<PathBuf> {
    RUNTIME
        .get()
        .filter(|runtime| runtime.crash_dir_writable())
        .map(|runtime| runtime.crash_dir.clone())
}

/// Whether a file name is a saved VERA replay that diagnostics may include.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn is_replay_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".vrep")
        || lower.ends_with(".json")
        || lower.ends_with(".json.gz")
        || lower.ends_with(".rep")
}

/// Resolve `path` inside the game's `replays/` directory and return a portable
/// reference relative to the game root (`replays/...`). Missing files, empty
/// files, paths outside `replays/` and non-replay names are refused.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn replay_relative_reference(path: &Path, game_root: &Path) -> Option<String> {
    let root = fs::canonicalize(game_root.join("replays")).ok()?;
    let candidate = fs::canonicalize(path).ok()?;
    let relative = candidate.strip_prefix(&root).ok()?;
    let meta = fs::metadata(&candidate).ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let mut parts = Vec::new();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return None;
        };
        let part = part.to_str()?;
        if part.is_empty() || part.contains(['/', '\\']) {
            return None;
        }
        parts.push(part);
    }
    if parts.is_empty() || !parts.last().is_some_and(|name| is_replay_file_name(name)) {
        return None;
    }
    let mut reference = String::from("replays");
    for part in parts {
        reference.push('/');
        reference.push_str(part);
    }
    Some(reference)
}

/// Append the replay status line to an existing run report. Replay export
/// reads the path from the separate `replay.txt` reference; this line only
/// records that a replay was saved, and a later clean-exit or panic rewrite
/// replaces it with the report's current `replay=` state.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn append_replay_recorded_to_report(crash_dir: &Path) {
    if !is_plain_dir(crash_dir) {
        return;
    }
    let report = crash_dir.join("report.txt");
    if !is_plain_file(&report) {
        return;
    }
    let Ok(mut file) = open_append_plain_file(&report, false) else {
        return;
    };
    if let Err(error) =
        writeln!(file, "replay=recorded (see replay.txt)").and_then(|()| file.flush())
    {
        log::warn!("Could not update crash report replay line: {error}");
    }
}

/// Record the latest saved replay for diagnostics export. The reference is
/// relative to the game root so it leaks no user names and export can confine
/// inclusion to the game's own `replays/` directory.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn record_replay_reference(replay_path: &Path) {
    let Some(log_path) = crate::util::logging::log_file() else {
        return;
    };
    let Some(log_dir) = log_path.parent() else {
        return;
    };
    let Some(game_root) = log_dir.parent() else {
        return;
    };
    let Some(relative) = replay_relative_reference(replay_path, game_root) else {
        log::warn!(
            "Could not record replay reference for {} (must be a non-empty file under replays/)",
            replay_path.display()
        );
        return;
    };
    let text = format!("replay={relative}\n");
    if let Err(error) = atomic_write(&log_dir.join("replay.txt"), text.as_bytes()) {
        log::warn!("Could not write logs/replay.txt: {error}");
    }
    if let Some(runtime) = RUNTIME.get()
        && runtime.crash_dir_writable()
        && plain_file_or_missing(&runtime.crash_dir.join("replay.txt"))
    {
        match atomic_write(&runtime.crash_dir.join("replay.txt"), text.as_bytes()) {
            Ok(()) => with_report_lock(&runtime.crash_dir, || {
                append_replay_recorded_to_report(&runtime.crash_dir);
            }),
            Err(error) => log::warn!("Could not write crash replay.txt: {error}"),
        }
    }
}

static HANG_SEQ: AtomicU32 = AtomicU32::new(1);

/// Per-run cap on live hang dumps. A game stuck in a stall/recover loop can
/// otherwise fill the current run's crash directory before the next launch
/// prunes old runs.
#[cfg(windows)]
const MAX_HANG_DUMPS_PER_RUN: usize = 3;
/// Per-run payload budget for hang dumps. A new dump is only started when the
/// existing hang dumps plus [`MAX_MINIDUMP_BYTES`] stay within this budget.
#[cfg(windows)]
const MAX_HANG_DUMP_BYTES_PER_RUN: u64 = 128 * 1024 * 1024;

#[cfg(windows)]
fn hang_dump_budget_reason_with(
    crash_dir: &Path,
    max_dumps: usize,
    max_single_bytes: u64,
    max_bytes: u64,
) -> Option<String> {
    let mut count = 0usize;
    let mut total = 0u64;
    let Ok(entries) = fs::read_dir(crash_dir) else {
        return None;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !(name.starts_with("hang-") && name.ends_with(".dmp")) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&entry.path()) else {
            continue;
        };
        if !is_plain_file_metadata(&meta) {
            continue;
        }
        count = count.saturating_add(1);
        total = total.saturating_add(meta.len());
    }
    if count >= max_dumps {
        return Some(format!(
            "skipped_run_limit reason=max {max_dumps} hang dumps per run"
        ));
    }
    if total.saturating_add(max_single_bytes) > max_bytes {
        return Some("skipped_run_limit reason=hang dump bytes budget reached".to_owned());
    }
    None
}

#[cfg(windows)]
fn hang_dump_budget_reason(crash_dir: &Path) -> Option<String> {
    hang_dump_budget_reason_with(
        crash_dir,
        MAX_HANG_DUMPS_PER_RUN,
        MAX_MINIDUMP_BYTES,
        MAX_HANG_DUMP_BYTES_PER_RUN,
    )
}

fn build_hang_report(
    time: &str,
    run_id: &str,
    log_name: &str,
    kind: &str,
    age: std::time::Duration,
    stall_line: &str,
    heartbeat: &str,
) -> String {
    format!(
        "status=hang\nevent=main-loop-stall\ntime={time}\nrun_id={run_id}\nlog_name={log_name}\nkind={kind}\nstalled_s={:.3}\nstall={stall_line}\nheartbeat={heartbeat}\n{}",
        age.as_secs_f64(),
        breadcrumb_lines()
    )
}

/// Record one persistent main-loop/sim/GPU stall and ask the platform helper
/// for a live-process dump. The game keeps running; files are
/// `hang-<seq>.txt` (metadata written first) and, on Windows, `hang-<seq>.dmp`.
/// Returns a one-line description for the watchdog log.
pub fn capture_hang(
    kind: &str,
    age: std::time::Duration,
    stall_line: &str,
) -> Result<String, String> {
    let runtime = RUNTIME
        .get()
        .ok_or_else(|| "no active crash session".to_owned())?;
    if !runtime.crash_dir_writable() {
        return Err(format!(
            "crash directory {} is unavailable",
            runtime.crash_dir.display()
        ));
    }
    let seq = HANG_SEQ.fetch_add(1, Ordering::Relaxed);
    let report_path = runtime.crash_dir.join(format!("hang-{seq}.txt"));
    // Drain queued log lines so `ra2-tail.log` in this directory holds the
    // stall warning before the helper snapshots the live process.
    log::logger().flush();
    let heartbeats = crate::util::observability::heartbeat_json();
    let header = build_hang_report(
        &crate::util::logging::utc_timestamp(SystemTime::now()),
        &runtime.run_id,
        &runtime.log_name,
        kind,
        age,
        stall_line,
        &heartbeats,
    );
    let mut file = create_new_plain_file(&report_path, false)
        .map_err(|error| format!("create hang metadata {}: {error}", report_path.display()))?;
    file.write_all(header.as_bytes())
        .and_then(|()| file.flush())
        .map_err(|error| format!("write hang metadata {}: {error}", report_path.display()))?;
    #[cfg(windows)]
    let dump = windows::request_hang_dump(&runtime.crash_dir, seq);
    #[cfg(not(windows))]
    let dump = format!("unavailable platform={}", std::env::consts::OS);
    let dump_file = dump
        .starts_with("ok (")
        .then(|| format!("dump_file=hang-{seq}.dmp\n"))
        .unwrap_or_default();
    writeln!(file, "{dump_file}dump_status={dump}")
        .map_err(|error| format!("write hang dump status {}: {error}", report_path.display()))?;
    let _ = file.flush();
    Ok(format!(
        "hang diagnostics hang-{seq}.txt: dump_status={dump}"
    ))
}

/// What the pre-started Windows crash helper gives the dialog callback after
/// it has written the minidump. It is read from the shared block the crashing
/// process filled before signalling the helper.
#[derive(Clone, Debug)]
pub struct CrashDialogInfo {
    pub crash_dir: PathBuf,
    pub exception_code: u32,
    pub exception_address: u64,
    pub thread_id: u32,
    /// `1` or `2` when the helper wrote `minidump.dmp`, `3` when it skipped
    /// the dump over the size limit, and `-1` when writing failed.
    pub dump_status: i32,
    pub dump_size: u64,
}

/// What the helper gives the hang window after writing `hang-<seq>.dmp` for a
/// still-running game. The watchdog already wrote `hang-<seq>.txt`.
#[derive(Clone, Debug)]
pub struct HangDialogInfo {
    pub crash_dir: PathBuf,
    pub sequence: u32,
    pub kind: String,
    pub stalled_s: f64,
    pub dump_status: i32,
    pub dump_size: u64,
}

/// Install the platform native crash handler for the current run.
/// `show_dialog` is true only for an interactive player launch; the Windows
/// helper uses it to decide whether to show the crash dialog after writing the
/// dump. Captures, spawn and headless launches leave it false.
pub fn install_native_handlers(show_dialog: bool) {
    let Some(runtime) = RUNTIME.get() else {
        return;
    };
    if !runtime.crash_dir_writable() {
        return;
    }
    #[cfg(all(unix, not(target_os = "horizon")))]
    {
        let _ = show_dialog;
        unix::install(&runtime.crash_dir);
    }
    #[cfg(windows)]
    windows::install(&runtime.crash_dir, show_dialog);
    #[cfg(not(any(windows, all(unix, not(target_os = "horizon")))))]
    let _ = (runtime, show_dialog);
}

/// Run the Windows pre-started crash helper when the process was launched
/// with `--crash-helper <pid> <crash-dir>`. Returns the helper exit code, or
/// `None` for an ordinary launch. Other platforms never have a helper.
/// After a crash dump was written, `show_crash_dialog` is called when the
/// crashing launch was interactive; after a hang dump was written,
/// `show_hang_dialog` is called for an interactive launch. Both callbacks run
/// inside the helper loop and must return promptly (the app spawns windows on
/// their own threads); they never run in the game's exception handler.
pub fn run_crash_helper_from_args(
    show_crash_dialog: impl FnMut(&CrashDialogInfo),
    show_hang_dialog: impl FnMut(&HangDialogInfo),
) -> Option<i32> {
    #[cfg(windows)]
    {
        let mut show_crash_dialog = show_crash_dialog;
        let mut show_hang_dialog = show_hang_dialog;
        let request = windows::helper_request_from_args()?;
        return Some(match request {
            Ok((parent_pid, crash_dir)) => windows::run_helper(
                parent_pid,
                &crash_dir,
                &mut show_crash_dialog,
                &mut show_hang_dialog,
            ),
            // The flag alone selects helper mode; bad arguments must not start
            // a second game window or take the instance lock.
            Err(()) => 2,
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (show_crash_dialog, show_hang_dialog);
        None
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    fn temp_log_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-crash-{tag}-{}-{}",
            std::process::id(),
            utc_compact_with_millis(SystemTime::now()).replace([':', '-', '.'], "")
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn crash_write_status_uses_one_shared_failure_format() {
        assert_eq!(write_status_line(true, true, true), "write_status=ok\n");
        assert_eq!(
            write_status_line(false, true, true),
            "write_status=failed (signal evidence may be incomplete)\n"
        );
        assert_eq!(
            write_status_line(true, false, true),
            "write_status=failed (report evidence may be incomplete)\n"
        );
        assert_eq!(
            write_status_line(true, true, false),
            "write_status=failed (report evidence may be incomplete)\n"
        );
        assert_eq!(
            write_status_line(false, false, false),
            "write_status=failed (crash evidence may be incomplete)\n"
        );
    }

    #[test]
    fn session_paths_are_isolated_for_the_hidden_map_picture_run() {
        let dir = Path::new("/tmp/logs");
        assert_eq!(session_path_for(dir, "ra2"), dir.join("session.json"));
        assert_eq!(
            session_path_for(dir, "map-picture-20261224T112857Z-42"),
            dir.join("map-picture-20261224T112857Z-42-session.json")
        );
        assert_eq!(
            session_path_for(dir, "capture-20261224T112857Z-073-42"),
            dir.join("capture-20261224T112857Z-073-42-session.json")
        );
    }

    #[test]
    fn previous_clean_and_unclean_sessions_are_distinguished() {
        let dir = temp_log_dir("session-read");
        let path = dir.join("session.json");
        assert_eq!(read_previous_session(&path), PreviousSession::Missing);

        atomic_write(&path, br#"{"run_id":"ra2-1","clean":true}"#).unwrap();
        assert_eq!(
            read_previous_session(&path),
            PreviousSession::Clean("ra2-1".to_owned())
        );
        atomic_write(&path, br#"{"run_id":"ra2-2","clean":false}"#).unwrap();
        assert_eq!(
            read_previous_session(&path),
            PreviousSession::Unclean("ra2-2".to_owned())
        );
        atomic_write(&path, b"{not json").unwrap();
        assert!(matches!(
            read_previous_session(&path),
            PreviousSession::Corrupt(_)
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unclean_start_creates_the_previous_crash_directory_and_warns() {
        let dir = temp_log_dir("unclean");
        let log_path = dir.join("ra2.log");
        let session = session_path_for(&dir, "ra2");
        atomic_write(
            &session,
            br#"{"run_id":"ra2-20260101T000000Z-99","clean":false}"#,
        )
        .unwrap();
        let (_runtime, start) = start_in(&dir, "ra2", "ra2", &log_path, SystemTime::now());
        assert!(
            start
                .warnings
                .iter()
                .any(|w| w.contains("did not exit cleanly"))
        );
        let previous = dir.join("crashes/ra2-20260101T000000Z-99");
        assert!(previous.join("meta.json").exists());
        assert!(previous.join("report.txt").exists());
        let request = start
            .system_events
            .as_ref()
            .expect("unclean start should queue system event collection");
        assert_eq!(request.run_id, "ra2-20260101T000000Z-99");
        assert_eq!(request.trigger, "unclean-session");
        assert_eq!(request.crash_dir, previous);
        assert!(request.window_start <= request.window_end);
        let current: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&session).unwrap()).unwrap();
        assert_eq!(current["clean"], false);
        assert_eq!(current["diagnostic"], false);
        let meta: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(start.crash_dir.as_ref().unwrap().join("meta.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(meta["diagnostic"], false);
        assert_eq!(current["run_id"], start.run_id.unwrap());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_previous_run_ids_cannot_escape_the_crash_directory() {
        assert!(usable_run_id("ra2-20261226T000000Z-123"));
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "C:",
            "C:foo",
            "a:b",
            "CON",
            "nul.txt",
            "COM1",
            "lpt9.log",
            "trailing.",
            "trailing ",
            " leading",
            "bad|name",
            "bad\0name",
        ] {
            assert!(!usable_run_id(bad), "{bad:?} must be refused");
        }

        let dir = temp_log_dir("unusable-run-id");
        let log_path = dir.join("ra2.log");
        let session = session_path_for(&dir, "ra2");
        atomic_write(&session, br#"{"run_id":".","clean":false}"#).unwrap();
        let (_runtime, start) = start_in(&dir, "ra2", "ra2", &log_path, SystemTime::now());
        assert!(
            start
                .warnings
                .iter()
                .any(|warning| warning.contains("unusable run_id"))
        );
        assert!(start.system_events.is_none());
        assert!(!dir.join("crashes/meta.json").exists());
        assert!(!dir.join("crashes/report.txt").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_crash_root_disables_capture_without_writing_through_it() {
        use std::os::unix::fs::symlink;

        let dir = temp_log_dir("symlink-root");
        let outside = temp_log_dir("symlink-root-outside");
        let log_path = dir.join("ra2.log");
        symlink(&outside, dir.join("crashes")).unwrap();
        let (runtime, start) = start_in(&dir, "ra2", "ra2", &log_path, SystemTime::now());
        assert!(!runtime.crash_writes_allowed);
        assert!(start.crash_dir.is_none());
        assert!(start.tail_path.is_none());
        assert!(
            start
                .warnings
                .iter()
                .any(|warning| warning.contains("not a plain directory")),
            "{:?}",
            start.warnings
        );
        runtime.write_meta();
        refresh_report(&runtime, "running", "pending", "");
        runtime.write_except_copy("exception");
        assert!(
            runtime
                .record_panic_file("panic", "backtrace", "main", true)
                .is_none()
        );
        assert!(
            fs::read_dir(&outside).unwrap().next().is_none(),
            "crash capture must not write into the symlink target"
        );
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn previous_unclean_crash_run_symlink_is_not_followed() {
        use std::os::unix::fs::symlink;

        let dir = temp_log_dir("symlink-previous-run");
        let outside = temp_log_dir("symlink-previous-run-outside");
        let crashes = dir.join("crashes");
        fs::create_dir(&crashes).unwrap();
        let previous = "ra2-20261226T000000Z-42";
        symlink(&outside, crashes.join(previous)).unwrap();
        fs::write(
            session_path_for(&dir, "ra2"),
            format!(r#"{{"run_id":"{previous}","clean":false}}"#),
        )
        .unwrap();
        let (_runtime, start) =
            start_in(&dir, "ra2", "ra2", &dir.join("ra2.log"), SystemTime::now());
        assert!(start.system_events.is_none());
        assert!(
            start
                .warnings
                .iter()
                .any(|warning| warning.contains("is not a plain directory")),
            "{:?}",
            start.warnings
        );
        assert!(
            fs::read_dir(&outside).unwrap().next().is_none(),
            "previous run recovery must not write through a symlinked run directory"
        );
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_crash_evidence_is_ignored_and_not_appended() {
        use std::os::unix::fs::symlink;

        let dir = temp_log_dir("symlink-evidence");
        let outside = temp_log_dir("symlink-evidence-outside");
        let outside_report = outside.join("report.txt");
        fs::write(&outside_report, "status=crash\n").unwrap();
        let outside_dump = outside.join("dump.dmp");
        fs::write(&outside_dump, [1u8; 8]).unwrap();

        let linked_report_run = dir.join("linked-report");
        fs::create_dir(&linked_report_run).unwrap();
        symlink(&outside_report, linked_report_run.join("report.txt")).unwrap();
        assert!(!has_crash_evidence(&linked_report_run));

        let linked_dump_run = dir.join("linked-dump");
        fs::create_dir(&linked_dump_run).unwrap();
        symlink(&outside_dump, linked_dump_run.join("minidump.dmp")).unwrap();
        assert!(!has_crash_evidence(&linked_dump_run));

        let real_run = dir.join("real-run");
        fs::create_dir(&real_run).unwrap();
        symlink(&real_run, dir.join("linked-dir")).unwrap();
        fs::write(real_run.join("signal.txt"), "signal=11\n").unwrap();
        assert!(has_crash_evidence(&real_run));
        assert!(
            !has_crash_evidence(&dir.join("linked-dir")),
            "a symlinked crash directory is not evidence"
        );

        // A previous unclean session whose report.txt is a symlink must not
        // append to the target outside the crash directory.
        let crashes = dir.join("crashes");
        fs::create_dir(&crashes).unwrap();
        let previous = crashes.join("real-run");
        fs::create_dir(&previous).unwrap();
        let previous_id = previous.file_name().unwrap().to_string_lossy().into_owned();
        symlink(&outside_dump, previous.join("minidump.dmp")).unwrap();
        symlink(&outside_report, previous.join("report.txt")).unwrap();
        fs::write(
            session_path_for(&dir, "ra2"),
            format!(r#"{{"run_id":"{previous_id}","clean":false}}"#),
        )
        .unwrap();
        let (_runtime, start) =
            start_in(&dir, "ra2", "ra2", &dir.join("ra2.log"), SystemTime::now());
        assert!(start.system_events.is_none());
        assert_eq!(
            fs::read_to_string(&outside_report).unwrap(),
            "status=crash\n"
        );
        assert_eq!(fs::read(&outside_dump).unwrap(), [1u8; 8]);
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_session_file_is_not_read_as_previous_run() {
        use std::os::unix::fs::symlink;

        let dir = temp_log_dir("symlink-session");
        let outside = temp_log_dir("symlink-session-outside");
        let existing = dir.join("crashes").join("existing-run");
        fs::create_dir_all(&existing).unwrap();
        fs::write(
            existing.join("report.txt"),
            "status=clean\nevent=clean-exit\n",
        )
        .unwrap();
        fs::write(existing.join("signal.txt"), "signal=11\n").unwrap();
        let outside_session = outside.join("session.json");
        fs::write(
            &outside_session,
            r#"{"run_id":"existing-run","clean":false}"#,
        )
        .unwrap();
        symlink(&outside_session, session_path_for(&dir, "ra2")).unwrap();

        let (_runtime, start) =
            start_in(&dir, "ra2", "ra2", &dir.join("ra2.log"), SystemTime::now());
        assert!(start.system_events.is_none());
        assert!(
            start
                .warnings
                .iter()
                .any(|warning| warning.contains("Previous session record could not be read")),
            "{:?}",
            start.warnings
        );
        assert_eq!(
            fs::read_to_string(existing.join("report.txt")).unwrap(),
            "status=clean\nevent=clean-exit\n"
        );
        assert_eq!(
            fs::read_to_string(&outside_session).unwrap(),
            r#"{"run_id":"existing-run","clean":false}"#
        );
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_skips_a_precreated_temporary_symlink() {
        use std::os::unix::fs::symlink;

        let dir = temp_log_dir("atomic-temp-symlink");
        let outside = temp_log_dir("atomic-temp-symlink-outside");
        let outside_file = outside.join("target");
        fs::write(&outside_file, b"keep me").unwrap();
        let target = dir.join("meta.json");
        let temp = dir.join(format!(".meta.json.{}.1.tmp", std::process::id()));
        symlink(&outside_file, &temp).unwrap();

        atomic_write_with_seq(&target, b"new content", &AtomicU64::new(1)).unwrap();
        assert_eq!(fs::read(&outside_file).unwrap(), b"keep me");
        assert_eq!(fs::read(&target).unwrap(), b"new content");
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn positive_plain_file_len_requires_a_non_empty_regular_file() {
        let dir = temp_log_dir("positive-file-len");
        let file = dir.join("minidump-fallback.dmp");
        assert_eq!(positive_plain_file_len(&file), None);

        fs::write(&file, b"dump").unwrap();
        assert_eq!(positive_plain_file_len(&file), Some(4));

        fs::write(&file, b"").unwrap();
        assert_eq!(positive_plain_file_len(&file), None);

        let directory = dir.join("directory");
        fs::create_dir(&directory).unwrap();
        assert_eq!(positive_plain_file_len(&directory), None);

        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn positive_plain_file_len_refuses_symbolic_links() {
        use std::os::unix::fs::symlink;

        let dir = temp_log_dir("positive-file-len-symlink");
        let target = dir.join("target");
        fs::write(&target, b"dump").unwrap();
        let link = dir.join("minidump-fallback.dmp");
        symlink(&target, &link).unwrap();
        assert_eq!(positive_plain_file_len(&link), None);
        let dangling = dir.join("dangling.dmp");
        symlink(dir.join("missing.dmp"), &dangling).unwrap();
        assert_eq!(positive_plain_file_len(&dangling), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn crash_text_helpers_refuse_symlinked_targets() {
        use std::os::unix::fs::symlink;

        let dir = temp_log_dir("text-helper-symlink");
        let outside = temp_log_dir("text-helper-symlink-outside");
        let outside_file = outside.join("target");
        fs::write(&outside_file, b"keep me").unwrap();
        symlink(&outside_file, dir.join("system.txt")).unwrap();
        symlink(&outside_file, dir.join("report.txt")).unwrap();
        symlink(&outside_file, dir.join("replay.txt")).unwrap();

        assert!(write_text_file(&dir, "system.txt", b"bad").is_err());
        assert!(append_text_file(&dir, "report.txt", b"bad").is_err());
        assert!(read_text_file(&dir, "report.txt").is_err());
        assert!(atomic_write(&dir.join("replay.txt"), b"bad").is_err());
        assert_eq!(fs::read(&outside_file).unwrap(), b"keep me");
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn new_run_skips_a_precreated_run_directory_symlink() {
        use std::os::unix::fs::symlink;

        let dir = temp_log_dir("symlink-new-run");
        let outside = temp_log_dir("symlink-new-run-outside");
        let crashes = dir.join("crashes");
        fs::create_dir(&crashes).unwrap();
        let now = SystemTime::now();
        let base = format!("ra2-{}-{}", utc_compact(now), std::process::id());
        symlink(&outside, crashes.join(&base)).unwrap();
        let (runtime, start) = start_in(&dir, "ra2", "ra2", &dir.join("ra2.log"), now);
        assert!(runtime.crash_writes_allowed);
        assert_ne!(runtime.run_id, base);
        assert!(runtime.run_id.starts_with(&base));
        assert!(is_plain_dir(&runtime.crash_dir));
        assert!(start.crash_dir.is_some());
        assert!(
            fs::read_dir(&outside).unwrap().next().is_none(),
            "the collision suffix must not reuse the symlinked run directory"
        );
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn crash_report_records_whether_a_panic_dialog_was_shown() {
        let dir = temp_log_dir("panic-notified");
        let log_path = dir.join("ra2.log");
        let (runtime, _start) = start_in(&dir, "ra2", "ra2", &log_path, SystemTime::now());
        let report = fs::read_to_string(runtime.crash_dir.join("report.txt")).unwrap();
        assert!(report.lines().any(|line| line == "panic_notified=false"));
        runtime.panic_notified.store(true, Ordering::Release);
        append_panic_notified(&runtime.crash_dir.join("report.txt")).unwrap();
        let appended = fs::read_to_string(runtime.crash_dir.join("report.txt")).unwrap();
        assert!(appended.lines().any(|line| line == "panic_notified=true"));
        refresh_report(&runtime, "panic", "skipped", "thread=MainThread");
        let report = fs::read_to_string(runtime.crash_dir.join("report.txt")).unwrap();
        assert!(report.lines().any(|line| line == "panic_notified=true"));
        assert!(!report.lines().any(|line| line == "panic_notified=false"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn concurrent_panics_write_independent_files_and_except_copy() {
        let dir = temp_log_dir("panic");
        let log_path = dir.join("ra2.log");
        let (runtime, _start) = start_in(&dir, "ra2", "ra2", &log_path, SystemTime::now());
        let runtime = Arc::new(runtime);
        let handles: Vec<_> = (0..2)
            .map(|index| {
                let runtime = Arc::clone(&runtime);
                std::thread::spawn(move || {
                    runtime.record_panic_file(
                        &format!("panic number {index}"),
                        "backtrace",
                        "worker",
                        index == 0,
                    )
                })
            })
            .collect();
        let paths: Vec<_> = handles
            .into_iter()
            .map(|h| h.join().unwrap().unwrap())
            .collect();
        assert_eq!(paths.len(), 2);
        assert_ne!(paths[0], paths[1]);
        for path in &paths {
            assert!(path.exists());
            let text = fs::read_to_string(path).unwrap();
            assert!(text.contains("run_id="));
            assert!(text.contains("heartbeat="));
        }
        runtime.write_except_copy("exception\r\n");
        assert_eq!(
            fs::read_to_string(runtime.crash_dir.join("except.txt")).unwrap(),
            "exception\r\n"
        );
        refresh_report(&runtime, "panic", "skipped: rust panic", "summary");
        let report = fs::read_to_string(runtime.crash_dir.join("report.txt")).unwrap();
        assert!(report.contains("status=panic\n"));
        assert!(report.contains("event=panic"));
        assert!(report.contains("panic_files="));
        assert!(report.contains("panic-"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn main_and_map_picture_runs_keep_separate_sessions() {
        let dir = temp_log_dir("isolation");
        let now = SystemTime::now();
        let (main, main_start) = start_in(&dir, "ra2", "ra2", &dir.join("ra2.log"), now);
        let (picture, picture_start) = start_in(
            &dir,
            "map-picture",
            "map-picture",
            &dir.join("map-picture.log"),
            now,
        );
        assert!(main_start.warnings.is_empty());
        assert!(picture_start.warnings.is_empty());
        let main_session: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(main.session_path.clone()).unwrap()).unwrap();
        let picture_session: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(picture.session_path.clone()).unwrap())
                .unwrap();
        assert_eq!(main_session["log_name"], "ra2");
        assert_eq!(picture_session["log_name"], "map-picture");
        assert_ne!(main_start.run_id, picture_start.run_id);
        assert!(main.crash_dir.join("meta.json").exists());
        assert!(picture.crash_dir.join("meta.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn capture_runs_keep_their_session_apart_from_the_main_game() {
        let dir = temp_log_dir("capture-session");
        let now = SystemTime::now();
        let (capture, capture_start) = start_in(&dir, "ra2", "capture", &dir.join("ra2.log"), now);
        assert_eq!(capture.session_path, dir.join("capture-session.json"));
        assert!(!dir.join("session.json").exists());
        assert_eq!(
            capture_start
                .run_id
                .as_deref()
                .map(|id| id.starts_with("ra2-")),
            Some(true)
        );

        let (_main, main_start) = start_in(&dir, "ra2", "ra2", &dir.join("ra2.log"), now);
        assert!(main_start.warnings.is_empty());
        assert!(dir.join("session.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn capture_runs_do_not_prune_the_main_games_crash_directories() {
        let dir = temp_log_dir("capture-no-prune");
        let crashes = dir.join("crashes");
        std::fs::create_dir_all(&crashes).unwrap();
        for index in 0..=KEPT_CRASH_DIRS {
            let run = crashes.join(format!("main-run-{index:02}"));
            std::fs::create_dir_all(&run).unwrap();
            std::fs::write(run.join("report.txt"), b"report").unwrap();
        }
        let (capture, start) = start_in_with(
            &dir,
            "capture",
            "capture-20261224T112857Z-073-42",
            &dir.join("capture-20261224T112857Z-073-42.log"),
            SystemTime::now(),
            CrashRetention::Capture,
        );
        for index in 0..=KEPT_CRASH_DIRS {
            assert!(
                crashes.join(format!("main-run-{index:02}")).exists(),
                "capture start must keep main crash directory {index}"
            );
        }
        assert!(capture.crash_dir.exists());
        assert_eq!(
            capture.session_path,
            dir.join("capture-20261224T112857Z-073-42-session.json")
        );
        assert!(start.run_id.unwrap().starts_with("capture-"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn auxiliary_runs_prune_only_expired_auxiliary_crash_directories() {
        let dir = temp_log_dir("capture-crash-prune");
        let crashes = dir.join("crashes");
        let capture_dir = crashes.join("capture-20261224T112857Z-073-42");
        let helper_dir = crashes.join("map-picture-20261224T112857Z-42");
        let main_dir = crashes.join("main-run-01");
        fs::create_dir_all(&capture_dir).unwrap();
        fs::create_dir_all(&helper_dir).unwrap();
        fs::create_dir_all(&main_dir).unwrap();
        fs::write(capture_dir.join("report.txt"), b"capture").unwrap();
        fs::write(helper_dir.join("report.txt"), b"helper").unwrap();
        fs::write(main_dir.join("report.txt"), b"main").unwrap();

        let now = SystemTime::now();
        assert!(prune_stale_aux_crash_dirs(&crashes, now).is_empty());
        assert!(
            capture_dir.exists() && helper_dir.exists(),
            "recent auxiliary crash directories stay"
        );

        let expired = now + Duration::from_secs(CAPTURE_CRASH_KEEP_SECS + 1);
        assert!(prune_stale_aux_crash_dirs(&crashes, expired).is_empty());
        assert!(!capture_dir.exists(), "an expired capture run is pruned");
        assert!(!helper_dir.exists(), "an expired helper run is pruned");
        assert!(
            main_dir.exists(),
            "main crash directories are never touched"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn auxiliary_crash_directories_do_not_count_against_main_retention() {
        let dir = temp_log_dir("aux-retention");
        let crashes = dir.join("crashes");
        let main_dir = crashes.join("ra2-20260101T000000Z-99");
        fs::create_dir_all(&main_dir).unwrap();
        fs::write(
            main_dir.join("report.txt"),
            "status=crash\nevent=native-crash\n",
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        for index in 0..=KEPT_CRASH_DIRS {
            let helper = crashes.join(format!("map-picture-20260102T0000{index:02}Z-{index}"));
            fs::create_dir_all(&helper).unwrap();
            fs::write(helper.join("report.txt"), b"helper").unwrap();
        }
        let capture = crashes.join("capture-20260102T000000Z-100");
        fs::create_dir_all(&capture).unwrap();
        fs::write(capture.join("report.txt"), b"capture").unwrap();

        assert!(prune_crash_dirs(&crashes, KEPT_CRASH_DIRS, MAX_CRASH_BYTES, None).is_empty());
        assert!(
            main_dir.exists(),
            "newer auxiliary directories must not consume main retention slots"
        );
        assert!(
            crashes.join("map-picture-20260102T000000Z-0").exists() && capture.exists(),
            "pruning main runs leaves auxiliary directories to their own expiry"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn helper_runs_use_unique_sessions_without_pruning_or_polluting_parallel_runs() {
        let dir = temp_log_dir("helper-no-prune");
        let crashes = dir.join("crashes");
        fs::create_dir_all(&crashes).unwrap();
        for index in 0..=KEPT_CRASH_DIRS {
            let run = crashes.join(format!("main-run-{index:02}"));
            fs::create_dir_all(&run).unwrap();
            fs::write(run.join("report.txt"), b"report").unwrap();
        }
        // Another helper is still running: its session is unclean while it
        // runs, and its report still says status=running.
        let live_run = "map-picture-20261224T112857Z-42";
        let live_session = dir.join("map-picture-20261224T112857Z-42-session.json");
        fs::write(
            &live_session,
            format!(r#"{{"run_id":"{live_run}","clean":false}}"#),
        )
        .unwrap();
        let live_report = crashes.join(live_run).join("report.txt");
        fs::create_dir_all(live_report.parent().unwrap()).unwrap();
        fs::write(&live_report, "status=running\n").unwrap();

        let now = UNIX_EPOCH + Duration::from_secs(1_796_742_000);
        let (_runtime, start) = start_in_with(
            &dir,
            "map-picture",
            "map-picture-20261224T112900Z-43",
            &dir.join("map-picture.log"),
            now,
            CrashRetention::Helper,
        );
        for index in 0..=KEPT_CRASH_DIRS {
            assert!(
                crashes.join(format!("main-run-{index:02}")).exists(),
                "helper start must keep main crash directory {index}"
            );
        }
        assert!(
            start
                .warnings
                .iter()
                .all(|warning| !warning.contains("did not exit cleanly"))
        );
        assert!(start.system_events.is_none());
        assert_eq!(
            fs::read_to_string(&live_report).unwrap(),
            "status=running\n",
            "a parallel helper's live report must not be marked unclean"
        );
        let own_session = dir.join("map-picture-20261224T112900Z-43-session.json");
        assert!(own_session.exists());
        assert_ne!(own_session, live_session);
        assert!(
            fs::read_to_string(&live_session)
                .unwrap()
                .contains("\"clean\":false")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clean_exit_is_not_reported_as_unclean_on_the_next_start() {
        let dir = temp_log_dir("clean");
        let log_path = dir.join("ra2.log");
        let now = SystemTime::now();
        let (runtime, start) = start_in(&dir, "ra2", "ra2", &log_path, now);
        let report = fs::read_to_string(runtime.crash_dir.join("report.txt")).unwrap();
        assert!(report.contains("status=running\n"));
        assert!(report.contains("event=running\n"));
        runtime.mark_clean();
        let report = fs::read_to_string(runtime.crash_dir.join("report.txt")).unwrap();
        assert!(report.contains("status=clean\n"));
        assert!(report.contains("event=clean-exit\n"));
        let session: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&runtime.session_path).unwrap()).unwrap();
        assert_eq!(session["clean"], true);
        assert!(session.get("ended_at").is_some());
        assert_eq!(session["run_id"], start.run_id.unwrap());

        let (_next, next_start) =
            start_in(&dir, "ra2", "ra2", &log_path, now + Duration::from_secs(2));
        assert!(
            next_start
                .warnings
                .iter()
                .all(|warning| !warning.contains("did not exit cleanly"))
        );
        assert!(next_start.system_events.is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clean_exit_keeps_a_worker_panic_report() {
        let dir = temp_log_dir("clean-after-panic");
        let log_path = dir.join("ra2.log");
        let (runtime, _start) = start_in(&dir, "ra2", "ra2", &log_path, SystemTime::now());
        let panic_file = runtime
            .record_panic_file("worker panic", "backtrace", "worker", true)
            .expect("panic file");
        assert!(panic_file.exists());
        refresh_report(
            &runtime,
            "panic",
            "skipped: rust panic (no minidump requested)",
            "thread=worker first=true",
        );
        runtime.mark_clean();
        let report = fs::read_to_string(runtime.crash_dir.join("report.txt")).unwrap();
        assert!(report.contains("status=panic\n"));
        assert!(report.contains("event=panic\n"));
        assert!(!report.contains("event=clean-exit"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn native_signal_report_is_not_downgraded_to_unclean() {
        let dir = temp_log_dir("native-signal");
        let log_path = dir.join("ra2.log");
        let now = SystemTime::now();
        let (runtime, _start) = start_in(&dir, "ra2", "ra2", &log_path, now);
        let report_path = runtime.crash_dir.join("report.txt");
        let mut report = fs::read_to_string(&report_path).unwrap();
        report.push_str("\nstatus=crash\nevent=native-signal signal=11\n");
        fs::write(&report_path, report).unwrap();
        let (_next, next_start) =
            start_in(&dir, "ra2", "ra2", &log_path, now + Duration::from_secs(2));
        assert!(
            next_start
                .warnings
                .iter()
                .any(|warning| warning.contains("did not exit cleanly"))
        );
        let report = fs::read_to_string(&report_path).unwrap();
        assert!(report.contains("event=native-signal"));
        assert!(!report.contains("status=unclean"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn status_refreshes_do_not_turn_a_clean_session_unclean() {
        let dir = temp_log_dir("clean-status");
        let log_path = dir.join("ra2.log");
        let (runtime, _start) = start_in(&dir, "ra2", "ra2", &log_path, SystemTime::now());
        runtime.mark_clean();
        // These mirror the GPU-info update and the watchdog diagnostic-mode
        // refresh racing with a clean exit.
        runtime.persist_state(true);
        runtime.persist_state(false);
        let session: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&runtime.session_path).unwrap()).unwrap();
        assert_eq!(session["clean"], true);
        assert!(session.get("ended_at").is_some());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn atomic_session_write_replaces_without_leaving_temp_files() {
        let dir = temp_log_dir("atomic");
        let path = dir.join("session.json");
        atomic_write(&path, b"first").unwrap();
        atomic_write(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("session.json")]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crash_directories_are_pruned_by_count_and_size() {
        let dir = temp_log_dir("prune");
        let crashes = dir.join("crashes");
        for index in 0..3 {
            let run = crashes.join(format!("ra2-0{index}"));
            fs::create_dir_all(&run).unwrap();
            fs::write(run.join("minidump.dmp"), vec![b'x'; 64]).unwrap();
            fs::write(run.join("report.txt"), "status=crash\nevent=native-crash\n").unwrap();
        }
        assert!(prune_crash_dirs(&crashes, 2, 1_000_000, None).is_empty());
        assert_eq!(fs::read_dir(&crashes).unwrap().count(), 2);
        assert!(!crashes.join("ra2-00").exists());

        let warnings = prune_crash_dirs(&crashes, 10, 100, None);
        assert!(warnings.is_empty());
        assert!(directory_size(&crashes) <= 100);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn empty_signal_and_clean_reports_are_not_crash_evidence() {
        let dir = temp_log_dir("evidence");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("report.txt"), "status=clean\nevent=clean-exit\n").unwrap();
        fs::write(dir.join("signal.txt"), "").unwrap();
        assert!(!has_crash_evidence(&dir));
        fs::write(dir.join("signal.txt"), " \r\n\t").unwrap();
        assert!(!has_crash_evidence(&dir));
        fs::write(dir.join("minidump.dmp"), []).unwrap();
        assert!(!has_crash_evidence(&dir));

        fs::write(
            dir.join("signal.txt"),
            "event=native-crash code=0xc0000005 addr=0x1 tid=1\n",
        )
        .unwrap();
        assert!(has_crash_evidence(&dir));
        fs::write(dir.join("signal.txt"), "").unwrap();
        fs::write(dir.join("minidump.dmp"), [1u8]).unwrap();
        assert!(has_crash_evidence(&dir));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clean_run_directories_do_not_evict_crash_evidence() {
        let dir = temp_log_dir("prune-clean");
        let crashes = dir.join("crashes");
        let crash = crashes.join("ra2-20260101T000000Z-1");
        fs::create_dir_all(&crash).unwrap();
        fs::write(
            crash.join("report.txt"),
            "status=crash\nevent=native-crash\n",
        )
        .unwrap();
        fs::write(
            crash.join("signal.txt"),
            "event=native-crash code=0xc0000005\n",
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        for index in 0..=KEPT_CRASH_DIRS {
            let clean = crashes.join(format!("ra2-20260201T0000{index:02}Z-{index}"));
            fs::create_dir_all(&clean).unwrap();
            fs::write(clean.join("report.txt"), "status=clean\nevent=clean-exit\n").unwrap();
            fs::write(clean.join("signal.txt"), "").unwrap();
        }

        let warnings = prune_crash_dirs(&crashes, KEPT_CRASH_DIRS, MAX_CRASH_BYTES, None);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(
            crash.exists(),
            "normal clean runs must not evict old crash evidence"
        );
        assert_eq!(
            fs::read_dir(&crashes).unwrap().count(),
            1,
            "clean directories are removed instead of occupying crash history"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unclean_report_only_directories_stay_under_the_retention_cap() {
        let dir = temp_log_dir("prune-unclean");
        let crashes = dir.join("crashes");
        let mut names = Vec::new();
        for index in 0..3 {
            let run = crashes.join(format!("ra2-20260101T00000{index}Z-{index}"));
            fs::create_dir_all(&run).unwrap();
            fs::write(run.join("report.txt"), "status=unclean\n").unwrap();
            names.push(run);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let warnings = prune_crash_dirs(&crashes, 2, MAX_CRASH_BYTES, None);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(
            !names[0].exists(),
            "the oldest unclean record must be pruned"
        );
        assert!(names[1].exists() && names[2].exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn replay_reference_is_confined_to_the_replays_directory() {
        let dir = temp_log_dir("replay-reference");
        let game = dir.join("game");
        let replay = game.join("replays/recent/run/match.json.gz");
        fs::create_dir_all(replay.parent().unwrap()).unwrap();
        fs::write(&replay, b"replay").unwrap();
        assert_eq!(
            replay_relative_reference(&replay, &game).as_deref(),
            Some("replays/recent/run/match.json.gz")
        );
        let packed_vrep = game.join("replays/replay_tick123_1760000000.vrep");
        fs::write(&packed_vrep, b"VREP").unwrap();
        assert_eq!(
            replay_relative_reference(&packed_vrep, &game).as_deref(),
            Some("replays/replay_tick123_1760000000.vrep")
        );
        let outside = dir.join("outside.rep");
        fs::write(&outside, b"outside").unwrap();
        assert!(replay_relative_reference(&outside, &game).is_none());
        let wrong_ext = game.join("replays/notes.txt");
        fs::write(&wrong_ext, b"notes").unwrap();
        assert!(replay_relative_reference(&wrong_ext, &game).is_none());
        let empty = game.join("replays/empty.json");
        fs::write(&empty, []).unwrap();
        assert!(replay_relative_reference(&empty, &game).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn replay_recorded_line_is_appended_to_the_live_report() {
        let dir = temp_log_dir("replay-report");
        let crash_dir = dir.join("crash");
        fs::create_dir_all(&crash_dir).unwrap();
        fs::write(
            crash_dir.join("report.txt"),
            "status=running\nevent=session-start\nreplay=none recorded yet\n",
        )
        .unwrap();
        append_replay_recorded_to_report(&crash_dir);
        let report = fs::read_to_string(crash_dir.join("report.txt")).unwrap();
        assert!(
            report.starts_with("status=running\nevent=session-start\nreplay=none recorded yet\n")
        );
        let last_replay = report
            .lines()
            .filter(|line| line.starts_with("replay="))
            .last();
        assert_eq!(last_replay, Some("replay=recorded (see replay.txt)"));
        // A missing report is left alone; saving a replay never creates one.
        std::fs::remove_file(crash_dir.join("report.txt")).unwrap();
        append_replay_recorded_to_report(&crash_dir);
        assert!(!crash_dir.join("report.txt").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn previous_unclean_crash_evidence_survives_startup_pruning() {
        let dir = temp_log_dir("protect-unclean");
        let crashes = dir.join("crashes");
        let previous_id = "ra2-20260101T000000Z-99";
        let previous = crashes.join(previous_id);
        fs::create_dir_all(&previous).unwrap();
        fs::write(previous.join("meta.json"), "{}").unwrap();
        fs::write(previous.join("minidump.dmp"), b"evidence").unwrap();
        fs::write(
            previous.join("report.txt"),
            "status=crash\nevent=native-crash code=0xc0000005\n",
        )
        .unwrap();
        for index in 0..=KEPT_CRASH_DIRS {
            let newer = crashes.join(format!("ra2-20260102T0000{index:02}Z-{index}"));
            fs::create_dir_all(&newer).unwrap();
            fs::write(newer.join("report.txt"), b"newer").unwrap();
        }
        let session = session_path_for(&dir, "ra2");
        atomic_write(
            &session,
            br#"{"run_id":"ra2-20260101T000000Z-99","clean":false}"#,
        )
        .unwrap();

        let (_runtime, start) =
            start_in(&dir, "ra2", "ra2", &dir.join("ra2.log"), SystemTime::now());
        assert!(
            start
                .warnings
                .iter()
                .any(|warning| warning.contains("did not exit cleanly"))
        );
        assert_eq!(
            fs::read(previous.join("minidump.dmp")).unwrap(),
            b"evidence"
        );
        let report = fs::read_to_string(previous.join("report.txt")).unwrap();
        assert!(report.contains("event=native-crash"));
        assert!(!report.contains("status=unclean"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hang_report_records_stall_metadata() {
        let report = build_hang_report(
            "2026-12-25T00:00:00.000Z",
            "ra2-20261225T000000Z-1",
            "ra2",
            "gpu-acquire",
            Duration::from_millis(10_500),
            "main loop stalled 10.5s (gpu-acquire): frame=42 tick=7 phase=Acquire",
            r#"{"frame_seq":42,"main_phase":"Acquire"}"#,
        );
        assert!(report.starts_with("status=hang\nevent=main-loop-stall\n"));
        assert!(report.contains("kind=gpu-acquire\n"));
        assert!(report.contains("stalled_s=10.500\n"));
        assert!(report.contains("heartbeat={\"frame_seq\":42,\"main_phase\":\"Acquire\"}\n"));
        assert!(!report.contains("dump_status="));
    }

    #[test]
    fn crash_text_readers_bound_session_and_report_inputs() {
        let root = std::env::current_dir()
            .expect("current directory")
            .join(".local_runtime")
            .join(format!("crash-text-cap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("crashes/run")).unwrap();
        fs::write(
            root.join("session.json"),
            vec![b'x'; (MAX_CRASH_TEXT_BYTES + 4096) as usize],
        )
        .unwrap();
        assert!(matches!(
            read_previous_session(&root.join("session.json")),
            PreviousSession::Corrupt(_)
        ));
        fs::write(
            root.join("crashes/run/report.txt"),
            vec![b'x'; (MAX_CRASH_TEXT_BYTES + 4096) as usize],
        )
        .unwrap();
        let text = read_text_file(&root.join("crashes/run"), "report.txt").unwrap();
        assert!(text.len() <= MAX_CRASH_TEXT_BYTES as usize);
        assert!(!has_crash_evidence(&root.join("crashes/run")));
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn hang_dump_budget_counts_only_hang_dumps_and_caps_count_and_bytes() {
        let dir = temp_log_dir("hang-budget-count");
        assert!(hang_dump_budget_reason_with(&dir, 3, 10, 25).is_none());
        fs::write(dir.join("hang-1.dmp"), [1u8; 5]).unwrap();
        fs::write(dir.join("hang-2.dmp"), [1u8; 5]).unwrap();
        fs::write(dir.join("minidump.dmp"), [0u8; 100]).unwrap();
        fs::write(dir.join("hang-1-helper.tmp"), [0u8; 100]).unwrap();
        assert!(hang_dump_budget_reason_with(&dir, 3, 10, 25).is_none());
        fs::write(dir.join("hang-3.dmp"), [1u8; 5]).unwrap();
        let reason = hang_dump_budget_reason_with(&dir, 3, 10, 25).expect("count budget");
        assert!(reason.contains("skipped_run_limit"));
        assert!(reason.contains("max 3 hang dumps"));
        fs::remove_dir_all(dir).unwrap();

        let bytes_dir = temp_log_dir("hang-budget-bytes");
        fs::write(bytes_dir.join("hang-1.dmp"), [1u8; 16]).unwrap();
        let reason = hang_dump_budget_reason_with(&bytes_dir, 5, 10, 25).expect("byte budget");
        assert!(reason.contains("skipped_run_limit"));
        assert!(reason.contains("bytes budget"));
        fs::remove_dir_all(bytes_dir).unwrap();
    }

    #[test]
    fn rebuilt_report_keeps_live_system_events_and_marks_unavailable_status() {
        let dir = temp_log_dir("system-events-rebuild");
        let log_path = dir.join("ra2.log");
        let (runtime, _start) = start_in(&dir, "ra2", "ra2", &log_path, SystemTime::now());
        write_plain_file(
            &runtime.crash_dir.join("system.txt"),
            b"VERA20k system events\nstatus=unavailable\nreason=access denied\n",
            true,
        )
        .unwrap();
        runtime.live_system_events.lock().unwrap().replace((
            "unavailable reason=access denied".to_owned(),
            "access denied".to_owned(),
        ));
        let report = build_report(&runtime, "clean-exit", "not-needed", "");
        assert!(report.contains("system_events=unavailable (see system.txt)"));
        assert!(!report.contains("system_events=written"));
        assert!(report.contains("system_collection=unavailable reason=access denied\n"));
        assert!(report.contains("system_summary=access denied\n"));
        fs::remove_dir_all(dir).unwrap();
    }
}
