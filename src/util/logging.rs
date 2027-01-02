//! Logging initialization helpers.
//!
//! Binaries route `log` records into a file under `logs/` in the current
//! working directory, or to stderr. Each record is one line:
//!
//! ```text
//! [2026-12-22T21:24:31.482Z +8493.412 I main f=234772 t=119252 vera_ai] message
//! ```
//!
//! The wall-clock timestamp is UTC with milliseconds, the second field is
//! monotonic seconds since the process origin, the letter is the level
//! (`E`/`W`/`I`/`D`/`T`), followed by the thread name and optional frame/tick
//! context when a frame or simulation tick has run. The live log stays at
//! `logs/<name>.log`, like Forge's `latest.log`, so readers that follow one
//! path keep working. Each start-up slices the previous run into
//! `logs/<name>-<UTC stamp>.log.gz`; a log that grows past 10 MB is sliced the
//! same way mid-run. Only a bounded number of archives is kept, and the oldest
//! are deleted.
//!
//! Records enter a bounded queue. When it fills, `Info`/`Debug`/`Trace` lines
//! are dropped and summarised later as `dropped N`; `Error`/`Fatal` use a
//! separate priority queue and, if that is full too, are appended directly to
//! `logs/<name>-emergency.log` and flagged via `error_overflow=true`.
//!
//! `RUST_LOG` filters records as env_logger did: comma-separated directives,
//! each a level (`warn`), a target prefix (`vera20k_core::sim`, all levels) or
//! both (`wgpu_hal=error`); the longest matching prefix wins. A `/text` suffix
//! keeps only messages containing `text`.

use crate::util::time::{Instant, SystemTime, UNIX_EPOCH};
use std::backtrace::Backtrace;
use std::cell::Cell;
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::{JoinHandle, ThreadId};
use std::time::Duration;

use log::{Level, LevelFilter, Log, Metadata, Record};

/// Panics currently inside the hook; independent of the thread-local recursion
/// guard so one stuck panic cannot disable the 5-second flush timeout for
/// another thread's panic.
static PANIC_ACTIVE_COUNT: AtomicUsize = AtomicUsize::new(0);
/// Only the first panic writes the retail-compatible root `except.txt`.
/// On Horizon (Switch), verbose SD-card info logging and periodic diagnostic
/// scans default to off to avoid SD I/O jitter; players can enable them in
/// Options -> Experimental (`[VERA] DiagnosticLogs=yes`). Warnings and errors
/// always remain enabled.
#[cfg(target_os = "horizon")]
static HORIZON_DIAGNOSTIC_LOGS: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "horizon")]
pub fn set_horizon_diagnostic_logs(enabled: bool) {
    HORIZON_DIAGNOSTIC_LOGS.store(enabled, Ordering::Relaxed);
}

#[cfg(target_os = "horizon")]
pub fn horizon_diagnostic_logs_enabled() -> bool {
    HORIZON_DIAGNOSTIC_LOGS.load(Ordering::Relaxed)
}

static FIRST_PANIC_CLAIMED: AtomicBool = AtomicBool::new(false);
/// Held by the main game once it takes `ra2.lock`; cleared before a restart
/// spawns the next copy.
static LOG_INSTANCE_LOCK: Mutex<Option<crate::util::single_instance::LogLock>> = Mutex::new(None);
/// The active file writer, stopped before a restart releases the lock.
static FILE_WRITER: OnceLock<Arc<LineWriter>> = OnceLock::new();
/// The file [`init_file_logger`] opened, for messages that point the player
/// at it.
static LOG_FILE: OnceLock<PathBuf> = OnceLock::new();
/// Direct overflow path for records that could not enter the bounded queues.
static EMERGENCY_LOG: OnceLock<PathBuf> = OnceLock::new();
/// Queue counters of the installed file logger, read by crash reports and the
/// watchdog.
static LOG_QUEUE_STATS: OnceLock<Arc<QueueStats>> = OnceLock::new();
/// Thread that initialized the logger; unnamed threads checking this id are
/// reported as `main`, while unnamed third-party threads stay `unnamed`.
static MAIN_THREAD_ID: OnceLock<ThreadId> = OnceLock::new();

#[cfg(feature = "telemetry")]
#[path = "logging_telemetry.rs"]
mod telemetry;
#[cfg(feature = "telemetry")]
pub use telemetry::{enable_telemetry_capture, ring};

/// Install a logger that appends to `logs/<name>.log`.
///
/// Honors `RUST_LOG` and defaults to `info` when the variable is unset.
/// Returns the resolved log file path on success. When `take_instance_lock`
/// is true, acquires `logs/ra2.lock` before touching the previous session or
/// rotating the live log; a second main game process gets an `AlreadyExists`-style
/// refusal reported as `io::ErrorKind::WouldBlock`.
pub fn init_file_logger(
    name: &str,
    take_instance_lock: bool,
    on_session_ready: &mut dyn FnMut(&Path),
) -> io::Result<PathBuf> {
    mark_main_thread();
    // A platform that hands the engine a data directory (Android) keeps its
    // logs there; desktop launches keep the working-directory convention.
    let mut log_dir = match crate::util::platform_dir::get() {
        // The path Android gives can lead through a system link, which the
        // checks on log files refuse.
        Some(dir) if cfg!(target_os = "android") => {
            std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
        }
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir()?,
    };
    log_dir.push("logs");
    fs::create_dir_all(&log_dir)?;
    let log_dir = canonical_log_dir(&log_dir).unwrap_or(log_dir);

    if take_instance_lock {
        let lock = crate::util::single_instance::acquire_log_lock(&log_dir)?;
        if hold_instance_lock(lock).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "VERA20k is already running",
            ));
        }
    }

    let now = SystemTime::now();
    let capture = is_capture_stream(name, take_instance_lock);
    let helper = is_helper_stream(name);
    let stream = if capture {
        capture_stream_name(now, std::process::id())
    } else if helper {
        helper_stream_name(name, now, std::process::id())
    } else {
        name.to_owned()
    };
    let log_path = log_dir.join(format!("{stream}.log"));
    // Read the previous session and create this run's crash directory before
    // the live log is rotated so a crash during startup still has an owner.
    let start = if capture {
        crate::util::crash::begin_capture_run(&log_dir, &stream, &log_path, now)
    } else if helper {
        crate::util::crash::begin_helper_run(&log_dir, name, &stream, &log_path, now)
    } else {
        crate::util::crash::begin_run(&log_dir, name, name, &log_path, now)
    };
    crate::util::crash::breadcrumb("startup/log_session", 0);
    // Publish the crash session's owner before touching the live log so the
    // panic hook, native handlers and watchdog already cover log rotation and
    // the rest of startup.
    on_session_ready(&log_path);

    if !capture && !helper {
        // `ra2.log` is the live file, like Forge's `latest.log`: every reader in
        // the game, the docs and the tooling follows this one path. Slice the
        // previous run aside before opening a fresh one so the name is stable.
        if let Err(error) = archive_live_log(&log_path, name, now) {
            eprintln!("Could not archive the previous log: {error}");
        }
        prune_old_logs(&log_dir, name, KEPT_LOG_RUNS);
    }
    // Captures and helpers own fresh streams and never rotate or prune the
    // main game's `ra2.log`, its emergency file or its archives; every launch
    // cleans up expired run artifacts.
    prune_stale_capture_logs(&log_dir, now);

    let file = RollingFile::open(log_path.clone(), stream.clone(), LOG_ROLL_OVER_BYTES)?;
    let tail =
        start.tail_path.as_deref().and_then(|path| {
            match crate::util::crash::TailMirror::open(path) {
                Ok(tail) => Some(tail),
                Err(error) => {
                    eprintln!(
                        "Could not open the crash tail log {}: {error}",
                        path.display()
                    );
                    None
                }
            }
        });
    let emergency_path = log_dir.join(format!("{stream}-emergency.log"));
    // The emergency path only holds this run's overflow records; start it
    // fresh so a broken writer in one run cannot grow the file forever.
    let _ = fs::remove_file(&emergency_path);
    let _ = EMERGENCY_LOG.set(emergency_path.clone());
    let writer = LineWriter::spawn_with_tail(file, tail, emergency_path)?;
    let _ = LOG_QUEUE_STATS.set(Arc::clone(&writer.queues.stats));

    // Suppress wgpu_hal's per-frame "Suboptimal present" warnings which
    // flood the log (~100K+ lines per session on AMD Vulkan).
    install("info,wgpu_hal=error", Destination::File(Arc::new(writer)))
        .map_err(|error| io::Error::other(error.to_string()))?;

    let _ = LOG_FILE.set(log_path.clone());
    for warning in crate::util::crash::take_startup_warnings() {
        log::warn!(target: "crash", "{warning}");
    }
    crate::util::crash::breadcrumb("startup/logging_ready", 0);
    Ok(log_path)
}

/// Put a freshly acquired lock under the process-wide gate.
fn hold_instance_lock(lock: crate::util::single_instance::LogLock) -> io::Result<()> {
    let mut held = LOG_INSTANCE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if held.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "VERA20k is already running",
        ));
    }
    *held = Some(lock);
    Ok(())
}

/// Stop the file writer and release `logs/ra2.lock` before the restart spawns
/// the next copy. The old process stays alive until `finish` returns; without
/// releasing here the child would refuse startup as a second game instance.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn close_file_logger_for_restart() {
    if let Some(writer) = FILE_WRITER.get() {
        writer.stop();
    }
    let mut held = LOG_INSTANCE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    drop(held.take());
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn close_file_logger_for_restart() {}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn format_final_log_line(level: Level, target: &str, message: &str) -> String {
    let target = canonical_target(target);
    format_log_line(
        level,
        &current_thread_name(),
        &target,
        message,
        SystemTime::now(),
        crate::util::observability::monotonic_millis(),
        crate::util::observability::log_context(),
    )
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn append_final_log_line(path: &Path, line: &str) -> io::Result<()> {
    let mut file = crate::util::crash::open_append_plain_file(path, true)?;
    file.write_all(line.as_bytes())?;
    file.flush()
}

/// Record a restart outcome after [`close_file_logger_for_restart`] stopped
/// the writer thread. Normal `log::` macros would enqueue into a queue that
/// no longer has a reader, so append the final record directly to the live
/// log file instead (falling back to stderr when there is no file logger).
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn log_after_file_writer_stop(level: Level, target: &str, message: &str) {
    let line = format_final_log_line(level, target, message);
    let written = LOG_FILE
        .get()
        .is_some_and(|path| append_final_log_line(path, &line).is_ok());
    if !written {
        let _ = io::stderr().lock().write_all(line.as_bytes());
    }
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn log_after_file_writer_stop(_level: Level, _target: &str, _message: &str) {}

#[cfg(windows)]
pub(crate) fn canonical_log_dir(log_dir: &Path) -> io::Result<PathBuf> {
    Ok(strip_verbatim_prefix(std::fs::canonicalize(log_dir)?))
}

/// Keep log paths as ordinary drive/UNC paths when short enough, while
/// retaining `\\?\` for long paths that the raw Win32 directory walk needs.
#[cfg(windows)]
fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let Some(rest) = wide.strip_prefix(&[92, 92, 63, 92]) else {
        return path;
    };
    let (prefix, rest): (&[u16], &[u16]) = if rest.starts_with(&[85, 78, 67, 92]) {
        (&[92, 92], &rest[4..])
    } else if rest.len() >= 2 && matches!(rest[0], 0x41..=0x5a | 0x61..=0x7a) && rest[1] == 58 {
        (&[], rest)
    } else {
        return path;
    };
    let mut simplified = Vec::with_capacity(prefix.len() + rest.len());
    simplified.extend_from_slice(prefix);
    simplified.extend_from_slice(rest);
    if simplified.len() < 240 {
        PathBuf::from(OsString::from_wide(&simplified))
    } else {
        path
    }
}

#[cfg(not(windows))]
pub(crate) fn canonical_log_dir(log_dir: &Path) -> io::Result<PathBuf> {
    Ok(log_dir.to_path_buf())
}

/// Only an unlocked `ra2` run is a capture harness: it gets a fresh stream
/// name so parallel captures and the main game never share a live log.
fn is_capture_stream(name: &str, take_instance_lock: bool) -> bool {
    name == "ra2" && !take_instance_lock
}

/// The hidden map-picture helper gets a fresh per-run log stream and session
/// but never owns global crash-directory retention.
fn is_helper_stream(name: &str) -> bool {
    name == "map-picture"
}

fn capture_stream_name(now: SystemTime, pid: u32) -> String {
    let stamp: String = utc_timestamp(now)
        .chars()
        .filter(|character| *character != '-' && *character != ':')
        .collect();
    let millis = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.subsec_millis());
    format!("capture-{stamp}-{millis:03}-{pid}")
}

fn helper_stream_name(name: &str, now: SystemTime, pid: u32) -> String {
    let stamp: String = utc_timestamp(now)
        .chars()
        .filter(|character| *character != '-' && *character != ':')
        .collect();
    format!("{name}-{stamp}-{pid}")
}

/// Capture and helper streams and per-run helper session markers stay for this
/// long, then the next launch removes them.
const CAPTURE_LOG_KEEP_SECS: u64 = 7 * 24 * 60 * 60;

fn is_expired_run_artifact(name: &str) -> bool {
    if name == "capture-session.json"
        || name == "map-picture-session.json"
        || name == "map-picture.log"
        || name == "map-picture-emergency.log"
    {
        return true;
    }
    if name.starts_with("map-picture-")
        && (name.ends_with(".log") || name.ends_with(".log.gz") || name.ends_with("-session.json"))
    {
        return true;
    }
    let Some(rest) = name.strip_prefix("capture-") else {
        return false;
    };
    rest.ends_with(".log") || rest.ends_with(".log.gz") || rest.ends_with("-session.json")
}

fn prune_stale_capture_logs(dir: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now_secs = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let cutoff = now_secs.saturating_sub(CAPTURE_LOG_KEEP_SECS);
    for path in entries.flatten().map(|entry| entry.path()) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !is_expired_run_artifact(name) {
            continue;
        }
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(u64::MAX, |since| since.as_secs());
        if modified < cutoff {
            let _ = fs::remove_file(&path);
        }
    }
}

/// A live log past this size is sliced aside and a fresh `<name>.log` starts.
const LOG_ROLL_OVER_BYTES: u64 = 10 * 1024 * 1024;
/// Direct overflow records stop at this size per run; the ordinary log already
/// reports `error queue overflowed` when it recovers.
const EMERGENCY_LOG_MAX_BYTES: u64 = 1024 * 1024;
/// At most this many gzipped slices stay in `logs/`.
const KEPT_LOG_RUNS: usize = 20;

/// Slice the live `<name>.log` into `<name>-<UTC stamp>.log.gz`, the Forge
/// `latest.log` rotation. A missing or empty log is left alone; a name
/// collision adds `-n`. The clock is passed in so each slice carries the time
/// it was closed, and a test can pin it.
fn archive_live_log(path: &Path, name: &str, now: SystemTime) -> io::Result<Option<PathBuf>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !crate::util::crash::is_plain_file_metadata(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a regular file", path.display()),
        ));
    }
    if metadata.len() == 0 {
        return Ok(None);
    }
    let stamp: String = utc_timestamp(now)
        .chars()
        .filter(|character| *character != '-' && *character != ':')
        .collect();
    for attempt in 0..1000 {
        let file = if attempt == 0 {
            format!("{name}-{stamp}.log")
        } else {
            format!("{name}-{stamp}-{attempt}.log")
        };
        let archived = path.with_file_name(file);
        let gzipped = crate::util::gzip::archive_path(&archived);
        if fs::symlink_metadata(&archived).is_ok() || fs::symlink_metadata(&gzipped).is_ok() {
            continue;
        }
        fs::rename(path, &archived)?;
        return crate::util::gzip::gzip_file(&archived);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free log archive name",
    ))
}

/// Whether a file name is one of our dated `<name>-...log[.gz]` slices.
/// The stamp starts with an ASCII digit; this keeps files such as
/// `<name>-emergency.log` out of the retention count.
fn is_log_archive(file: &str, name: &str) -> bool {
    let prefix = format!("{name}-");
    let Some(stem) = file.strip_prefix(&prefix) else {
        return false;
    };
    let stem = stem.strip_suffix(".gz").unwrap_or(stem);
    let Some(stem) = stem.strip_suffix(".log") else {
        return false;
    };
    stem.as_bytes().first().is_some_and(u8::is_ascii_digit)
}

fn log_archive_order(file: &str, name: &str) -> (String, u32) {
    let prefix = format!("{name}-");
    let stem = file.strip_prefix(&prefix).unwrap_or(file);
    let stem = stem.strip_suffix(".gz").unwrap_or(stem);
    let stem = stem.strip_suffix(".log").unwrap_or(stem);
    match stem.split_once('-') {
        Some((stamp, attempt)) => (stamp.to_owned(), attempt.parse().unwrap_or(0)),
        None => (stem.to_owned(), 0),
    }
}

/// Delete the oldest slices past `keep`; the live `<name>.log` is never a
/// candidate. Dated names sort in run order without relying on filesystem
/// timestamps; the `-N` suffix orders same-second slices after the first one.
fn prune_old_logs(dir: &Path, name: &str, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut runs: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|file| file.to_str())
                .is_some_and(|file| is_log_archive(file, name))
        })
        .collect();
    if runs.len() <= keep {
        return;
    }
    runs.sort_by_key(|path| {
        path.file_name()
            .and_then(|file| file.to_str())
            .map_or_else(|| (String::new(), 0), |file| log_archive_order(file, name))
    });
    for path in &runs[..runs.len() - keep] {
        if let Err(error) = fs::remove_file(path) {
            eprintln!("Could not remove old log {}: {error}", path.display());
        }
    }
}

/// The live `<name>.log`, sliced to a gz archive once a write passes `limit`.
struct RollingFile {
    /// None while the old log is being closed and compressed.
    file: Option<File>,
    path: PathBuf,
    name: String,
    len: u64,
    limit: u64,
    /// The clock used to stamp a slice; injectable so a test can pin the name.
    clock: fn() -> SystemTime,
    /// Injectable slicer; production uses [`archive_live_log`].
    archive: fn(&Path, &str, SystemTime) -> io::Result<Option<PathBuf>>,
    /// After a failed slice, wait for `limit` new bytes before trying again
    /// instead of retrying every write against the same busy file.
    retry_after_len: u64,
    rollover_error_reported: bool,
}

impl RollingFile {
    fn open(path: PathBuf, name: String, limit: u64) -> io::Result<Self> {
        Self::open_with_clock(path, name, limit, SystemTime::now)
    }

    fn open_with_clock(
        path: PathBuf,
        name: String,
        limit: u64,
        clock: fn() -> SystemTime,
    ) -> io::Result<Self> {
        let file = crate::util::crash::open_append_plain_file(&path, true)?;
        let len = file.metadata().map_or(0, |meta| meta.len());
        Ok(Self {
            file: Some(file),
            path,
            name,
            len,
            limit,
            clock,
            archive: archive_live_log,
            retry_after_len: 0,
            rollover_error_reported: false,
        })
    }

    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        if self.file.is_none() {
            self.reopen()?;
        }
        if let Some(file) = self.file.as_mut() {
            file.write_all(line)?;
            self.len += line.len() as u64;
        }
        if self.len <= self.limit || self.len < self.retry_after_len {
            return Ok(());
        }
        // Close first: Windows refuses to rename a file still held open.
        self.file = None;
        match (self.archive)(&self.path, &self.name, (self.clock)()) {
            Ok(Some(_)) => {
                self.retry_after_len = 0;
                self.rollover_error_reported = false;
                if let Some(dir) = self.path.parent() {
                    prune_old_logs(dir, &self.name, KEPT_LOG_RUNS);
                }
            }
            Ok(None) => {
                self.retry_after_len = 0;
                self.rollover_error_reported = false;
            }
            Err(error) => {
                self.retry_after_len = self.len.saturating_add(self.limit.max(1));
                if !self.rollover_error_reported {
                    self.rollover_error_reported = true;
                    let _ = writeln!(io::stderr(), "Could not slice the live log: {error}");
                }
            }
        }
        // Reopen in append mode: a failed slice leaves the old bytes in place
        // and they must not be lost; a successful one leaves a fresh file.
        if let Err(error) = self.reopen() {
            // The bytes just written are already on disk; the next call retries
            // this open and reports an error if the file is still unavailable.
            let _ = writeln!(io::stderr(), "Could not reopen the live log: {error}");
        }
        Ok(())
    }

    fn reopen(&mut self) -> io::Result<()> {
        let file = crate::util::crash::open_append_plain_file(&self.path, true)?;
        self.len = file.metadata().map_or(0, |meta| meta.len());
        self.file = Some(file);
        Ok(())
    }

    /// Write a batch with one `write_all` per rollover slice. A line that
    /// crosses the limit closes the slice exactly as [`Self::write_line`] does.
    fn write_lines(&mut self, lines: &[String]) -> io::Result<()> {
        let mut chunk = Vec::new();
        let rollover_at = self.limit.max(self.retry_after_len);
        for line in lines {
            chunk.extend_from_slice(line.as_bytes());
            if self.len.saturating_add(chunk.len() as u64) > rollover_at {
                self.write_line(&chunk)?;
                chunk.clear();
            }
        }
        if !chunk.is_empty() {
            self.write_line(&chunk)?;
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().map_or(Ok(()), |file| file.flush())
    }
}

/// The log file [`init_file_logger`] opened; None when the log goes to stderr.
pub fn log_file() -> Option<&'static Path> {
    LOG_FILE.get().map(PathBuf::as_path)
}

/// Install a logger that writes to stderr, filtered by `RUST_LOG` or else
/// `default_filter`. Fails when a logger is already installed.
pub fn init_stderr_logger(default_filter: &str) -> Result<(), log::SetLoggerError> {
    install(default_filter, Destination::Stderr)
}

fn install(default_filter: &str, destination: Destination) -> Result<(), log::SetLoggerError> {
    let spec = std::env::var("RUST_LOG").unwrap_or_else(|_| default_filter.to_owned());
    let filter = Filter::parse(&spec);
    let max_level = filter.max_level();
    let logger = Box::leak(Box::new(Logger {
        filter,
        destination,
    }));
    if let Err(error) = log::set_logger(logger) {
        if let Destination::File(writer) = &logger.destination {
            writer.stop();
        }
        return Err(error);
    }
    if let Destination::File(writer) = &logger.destination {
        let _ = FILE_WRITER.set(Arc::clone(writer));
    }
    log::set_max_level(max_level);
    Ok(())
}

/// How long the panic hook waits for queued log records to drain so a stalled
/// disk or file scanner cannot hang crash reporting indefinitely.
const PANIC_FLUSH_TIMEOUT: Duration = Duration::from_secs(5);
/// Bounded wait for ordinary flush/stop requests.
const NORMAL_FLUSH_TIMEOUT: Duration = Duration::from_secs(2);
/// Fixed capacity of the normal queue; overflow drops `Info`/`Debug`/`Trace`.
const NORMAL_QUEUE_LINES: usize = 8192;
/// Separate priority queue for `Error`/`Fatal` records.
const PRIORITY_QUEUE_LINES: usize = 64;
const WRITER_BATCH_LINES: usize = 128;
const WRITER_BATCH_BYTES: usize = 32 * 1024;
const WRITER_FLUSH_INTERVAL: Duration = Duration::from_millis(50);
const WRITER_IDLE_WAIT: Duration = Duration::from_millis(50);

thread_local! {
    /// True on the `log-writer` thread itself so `flush()` never waits on itself.
    static IN_LOG_WRITER: Cell<bool> = const { Cell::new(false) };
}

enum Destination {
    Stderr,
    /// Written on the `log-writer` thread. Records arrive here through the
    /// process-wide logger's `&self` from every thread, the simulation thread
    /// included, and a file write on the caller's thread stalls whichever
    /// thread logged.
    File(Arc<LineWriter>),
    /// Browser/embedded bounded ring plus console callback.
    Memory(MemorySink),
}

#[derive(Default)]
struct QueueStats {
    /// Records offered to either bounded queue, including ones resolved as
    /// dropped or emergency-written; `enqueued - written` is the backlog.
    enqueued: AtomicU64,
    /// Records processed or resolved by the writer path.
    written: AtomicU64,
    /// Per-queue offered and resolved counts. A flush must wait for the
    /// normal and priority queues independently: draining priority errors may
    /// not acknowledge a flush whose earlier normal records are still queued.
    /// Counts are reserved before `try_send`, so a concurrent flush snapshot
    /// cannot slip between accepting a record and accounting for it.
    normal_enqueued: AtomicU64,
    priority_enqueued: AtomicU64,
    normal_written: AtomicU64,
    priority_written: AtomicU64,
    /// Bytes of records and notices handed to the writer.
    written_bytes: AtomicU64,
    /// Normal records dropped since the last `dropped N` summary.
    dropped: AtomicUsize,
    /// Normal records dropped for the lifetime of this logger.
    total_dropped: AtomicU64,
    /// Error overflow pending a summary on the writer path.
    error_overflow: AtomicBool,
    /// Error overflow ever happened; crash reports mark the log incomplete.
    ever_error_overflow: AtomicBool,
    /// First stderr notice for a failed emergency append.
    emergency_failed: AtomicBool,
    /// The log-writer thread panicked and stopped draining the queues.
    writer_panicked: AtomicBool,
    /// Failed log file writes or flushes; the records may be missing on disk.
    write_failures: AtomicU64,
    /// Records in batches whose `RollingFile::write_lines` returned an error.
    lost_write_lines: AtomicU64,
    /// The emergency log reached its size cap and stopped accepting lines.
    emergency_capped: AtomicBool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FlushTargets {
    normal: u64,
    priority: u64,
}

impl QueueStats {
    fn flush_targets(&self) -> FlushTargets {
        FlushTargets {
            normal: self.normal_enqueued.load(Ordering::Relaxed),
            priority: self.priority_enqueued.load(Ordering::Relaxed),
        }
    }

    fn flush_ready(&self, targets: FlushTargets) -> bool {
        self.normal_written.load(Ordering::Relaxed) >= targets.normal
            && self.priority_written.load(Ordering::Relaxed) >= targets.priority
    }
}

/// Bounded queues and counters shared by logging threads and the writer.
struct LogQueues {
    normal: mpsc::SyncSender<String>,
    priority: mpsc::SyncSender<String>,
    wake: mpsc::SyncSender<()>,
    stats: Arc<QueueStats>,
    emergency_path: PathBuf,
}

struct QueueReceivers {
    normal: mpsc::Receiver<String>,
    priority: mpsc::Receiver<String>,
    wake: mpsc::Receiver<()>,
}

impl LogQueues {
    fn new(
        normal_capacity: usize,
        priority_capacity: usize,
        emergency_path: PathBuf,
    ) -> (Self, QueueReceivers) {
        let (normal_tx, normal_rx) = mpsc::sync_channel(normal_capacity.max(1));
        let (priority_tx, priority_rx) = mpsc::sync_channel(priority_capacity.max(1));
        let (wake_tx, wake_rx) = mpsc::sync_channel(1);
        (
            Self {
                normal: normal_tx,
                priority: priority_tx,
                wake: wake_tx,
                stats: Arc::new(QueueStats::default()),
                emergency_path,
            },
            QueueReceivers {
                normal: normal_rx,
                priority: priority_rx,
                wake: wake_rx,
            },
        )
    }

    fn enqueue(&self, level: Level, line: String) {
        if level <= Level::Error {
            self.stats.priority_enqueued.fetch_add(1, Ordering::Relaxed);
            self.stats.enqueued.fetch_add(1, Ordering::Relaxed);
            match self.priority.try_send(line) {
                Ok(()) => self.wake(),
                Err(mpsc::TrySendError::Full(line) | mpsc::TrySendError::Disconnected(line)) => {
                    self.emergency(&line);
                    // The overflow record was resolved synchronously; a flush
                    // snapshot that saw it must not wait for the writer.
                    self.stats.priority_written.fetch_add(1, Ordering::Relaxed);
                    self.stats.written.fetch_add(1, Ordering::Relaxed);
                    self.wake();
                }
            }
        } else {
            self.stats.normal_enqueued.fetch_add(1, Ordering::Relaxed);
            self.stats.enqueued.fetch_add(1, Ordering::Relaxed);
            match self.normal.try_send(line) {
                Ok(()) => self.wake(),
                Err(_) => {
                    self.stats.dropped.fetch_add(1, Ordering::Relaxed);
                    self.stats.total_dropped.fetch_add(1, Ordering::Relaxed);
                    // Dropped records are resolved too: no writer will ever
                    // process them, so they must not hold up a flush.
                    self.stats.normal_written.fetch_add(1, Ordering::Relaxed);
                    self.stats.written.fetch_add(1, Ordering::Relaxed);
                    self.wake();
                }
            }
        }
    }

    fn wake(&self) {
        let _ = self.wake.try_send(());
    }

    /// Error/Fatal overflow bypasses the queues and appends directly.
    fn emergency(&self, line: &str) {
        self.stats.error_overflow.store(true, Ordering::Release);
        self.stats
            .ever_error_overflow
            .store(true, Ordering::Release);
        let emitted = match append_emergency(&self.emergency_path, line) {
            Ok(true) => true,
            Ok(false) => {
                if !self.stats.emergency_capped.swap(true, Ordering::AcqRel) {
                    let _ = writeln!(
                        io::stderr(),
                        "VERA20k emergency log {} reached its 1 MiB limit; further overflow records go to stderr",
                        self.emergency_path.display()
                    );
                }
                false
            }
            Err(error) => {
                if !self.stats.emergency_failed.swap(true, Ordering::AcqRel) {
                    let _ = writeln!(
                        io::stderr(),
                        "VERA20k could not write the emergency log {}: {error}; writing records to stderr",
                        self.emergency_path.display()
                    );
                }
                false
            }
        };
        if !emitted {
            let _ = writeln!(io::stderr(), "{}", line.trim_end());
        }
    }
}

enum LineControl {
    /// Every record accepted into each queue at or before this snapshot is
    /// written and flushed.
    Flush {
        targets: FlushTargets,
        ack: mpsc::SyncSender<()>,
    },
    /// Drain queued records, flush and exit the writer thread.
    Stop { ack: mpsc::SyncSender<()> },
}

/// Writes the file log on its own thread, so `log!` never waits for the disk.
struct LineWriter {
    queues: Arc<LogQueues>,
    control: mpsc::Sender<LineControl>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl LineWriter {
    #[cfg(test)]
    fn spawn(file: RollingFile) -> io::Result<Self> {
        let emergency = file
            .path
            .with_file_name(format!("{}-emergency.log", file.name));
        Self::spawn_with_tail(file, None, emergency)
    }

    fn spawn_with_tail(
        file: RollingFile,
        tail: Option<crate::util::crash::TailMirror>,
        emergency_path: PathBuf,
    ) -> io::Result<Self> {
        Self::spawn_inner(
            file,
            tail,
            emergency_path,
            NORMAL_QUEUE_LINES,
            PRIORITY_QUEUE_LINES,
            false,
        )
    }

    fn spawn_inner(
        file: RollingFile,
        tail: Option<crate::util::crash::TailMirror>,
        emergency_path: PathBuf,
        normal_capacity: usize,
        priority_capacity: usize,
        panic_first: bool,
    ) -> io::Result<Self> {
        let (queues, receivers) =
            LogQueues::new(normal_capacity, priority_capacity, emergency_path);
        let queues = Arc::new(queues);
        let (control_tx, control_rx) = mpsc::channel::<LineControl>();
        let writer_queues = Arc::clone(&queues);
        let thread = std::thread::Builder::new()
            .name("log-writer".to_owned())
            .spawn(move || {
                IN_LOG_WRITER.set(true);
                let result = catch_unwind(AssertUnwindSafe(|| {
                    if panic_first {
                        panic!("simulated log writer panic");
                    }
                    run_writer(file, tail, receivers, control_rx, &writer_queues);
                }));
                if result.is_err() {
                    writer_queues
                        .stats
                        .writer_panicked
                        .store(true, Ordering::Release);
                    let notice = format_log_line(
                        Level::Error,
                        "log-writer",
                        "vera20k::log_writer",
                        "log writer panicked; overflow records go to the emergency log",
                        SystemTime::now(),
                        crate::util::observability::monotonic_millis(),
                        crate::util::observability::log_context(),
                    );
                    let path = &writer_queues.emergency_path;
                    match append_emergency(path, &notice) {
                        Ok(true) => {
                            let _ = writeln!(
                                io::stderr(),
                                "VERA20k log writer panicked; see {}",
                                path.display()
                            );
                        }
                        Ok(false) => {
                            writer_queues
                                .stats
                                .emergency_capped
                                .store(true, Ordering::Release);
                            let _ = writeln!(io::stderr(), "{}", notice.trim_end());
                            let _ = writeln!(
                                io::stderr(),
                                "VERA20k log writer panicked; the emergency log {} reached its 1 MiB limit",
                                path.display()
                            );
                        }
                        Err(error) => {
                            writer_queues
                                .stats
                                .emergency_failed
                                .store(true, Ordering::Release);
                            let _ = writeln!(io::stderr(), "{}", notice.trim_end());
                            let _ = writeln!(
                                io::stderr(),
                                "VERA20k log writer panicked; could not write the emergency log {}: {error}",
                                path.display()
                            );
                        }
                    }
                }
            })?;
        Ok(Self {
            queues,
            control: control_tx,
            thread: Mutex::new(Some(thread)),
        })
    }

    /// Bounded enqueue: normal records drop when full; errors go to the
    /// priority queue and finally to the emergency file.
    fn send(&self, level: Level, line: String) {
        self.queues.enqueue(level, line);
    }

    fn flush(&self) {
        if IN_LOG_WRITER.get() {
            return;
        }
        let targets = self.queues.stats.flush_targets();
        let (ack, wait) = mpsc::sync_channel(1);
        if self
            .control
            .send(LineControl::Flush { targets, ack })
            .is_ok()
        {
            self.queues.wake();
            let timeout = if PANIC_ACTIVE_COUNT.load(Ordering::Acquire) > 0 {
                PANIC_FLUSH_TIMEOUT
            } else {
                NORMAL_FLUSH_TIMEOUT
            };
            let _ = wait.recv_timeout(timeout);
        }
    }

    fn stop(&self) {
        if IN_LOG_WRITER.get() {
            return;
        }
        let (ack, wait) = mpsc::sync_channel(1);
        if self.control.send(LineControl::Stop { ack }).is_ok() {
            self.queues.wake();
            let _ = wait.recv_timeout(NORMAL_FLUSH_TIMEOUT);
        }
        if let Some(thread) = self
            .thread
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = thread.join();
        }
    }
}

/// Append one record directly. `Ok(false)` means the file already reached its
/// per-run size cap and the caller must report the record elsewhere.
fn append_emergency(path: &Path, line: &str) -> io::Result<bool> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut data = Vec::with_capacity(line.len() + 1);
    data.extend_from_slice(line.as_bytes());
    if !line.ends_with('\n') {
        data.push(b'\n');
    }
    let mut file = crate::util::crash::open_append_plain_file(path, true)?;
    let existing = file.metadata()?.len();
    if existing.saturating_add(data.len() as u64) > EMERGENCY_LOG_MAX_BYTES {
        return Ok(false);
    }
    file.write_all(&data)?;
    file.flush()?;
    Ok(true)
}

fn flush_output(
    file: &mut RollingFile,
    tail: &mut Option<crate::util::crash::TailMirror>,
    last_flush: &mut Instant,
    dirty: &mut bool,
    queues: &LogQueues,
) {
    let _flushing = crate::util::observability::LogFlushGuard::enter();
    if let Err(error) = file.flush() {
        queues.stats.write_failures.fetch_add(1, Ordering::Relaxed);
        let _ = writeln!(io::stderr(), "Could not flush the log file: {error}");
    }
    if let Some(tail) = tail.as_mut() {
        let _ = tail.flush();
    }
    *last_flush = Instant::now();
    *dirty = false;
}

fn run_writer(
    mut file: RollingFile,
    mut tail: Option<crate::util::crash::TailMirror>,
    receivers: QueueReceivers,
    control_rx: mpsc::Receiver<LineControl>,
    queues: &LogQueues,
) {
    let QueueReceivers {
        normal,
        priority,
        wake,
    } = receivers;
    let mut stop_ack: Option<mpsc::SyncSender<()>> = None;
    let mut flush_requests: Vec<(FlushTargets, mpsc::SyncSender<()>)> = Vec::new();
    let mut last_flush = Instant::now();
    let mut dirty = false;
    let mut write_error_reported = false;
    loop {
        while let Ok(control) = control_rx.try_recv() {
            match control {
                LineControl::Flush { targets, ack } => flush_requests.push((targets, ack)),
                LineControl::Stop { ack } => stop_ack = Some(ack),
            }
        }

        let mut records: Vec<String> = Vec::new();
        let mut batch_bytes = 0usize;
        let mut lines = 0usize;
        let mut normal_lines = 0u64;
        let mut priority_lines = 0u64;
        let mut urgent = false;
        while lines < WRITER_BATCH_LINES && batch_bytes < WRITER_BATCH_BYTES {
            let (line, is_priority) = match priority.try_recv() {
                Ok(line) => {
                    urgent = true;
                    (line, true)
                }
                Err(mpsc::TryRecvError::Empty) => match normal.try_recv() {
                    Ok(line) => (line, false),
                    Err(_) => break,
                },
                Err(mpsc::TryRecvError::Disconnected) => break,
            };
            batch_bytes += line.len();
            records.push(line);
            lines += 1;
            if is_priority {
                priority_lines += 1;
            } else {
                normal_lines += 1;
            }
        }

        let mut notices = 0usize;
        let dropped = queues.stats.dropped.swap(0, Ordering::AcqRel);
        if dropped > 0 {
            let notice = format!("dropped {dropped} log records (log queue full)");
            records.push(format_log_line(
                Level::Warn,
                "log-writer",
                "vera20k::log_writer",
                &notice,
                SystemTime::now(),
                crate::util::observability::monotonic_millis(),
                crate::util::observability::log_context(),
            ));
            notices += 1;
        }
        if queues.stats.error_overflow.swap(false, Ordering::AcqRel) {
            let notice = format!(
                "error queue overflowed; overflow records were written to {}",
                queues.emergency_path.display()
            );
            records.push(format_log_line(
                Level::Warn,
                "log-writer",
                "vera20k::log_writer",
                &notice,
                SystemTime::now(),
                crate::util::observability::monotonic_millis(),
                crate::util::observability::log_context(),
            ));
            notices += 1;
        }

        if !records.is_empty() {
            let batch_bytes_total: usize = records.iter().map(String::len).sum();
            match file.write_lines(&records) {
                Ok(()) => write_error_reported = false,
                Err(error) => {
                    queues.stats.write_failures.fetch_add(1, Ordering::Relaxed);
                    queues
                        .stats
                        .lost_write_lines
                        .fetch_add(records.len() as u64, Ordering::Relaxed);
                    if !write_error_reported {
                        write_error_reported = true;
                        let _ = writeln!(
                            io::stderr(),
                            "Could not write the log file {}: {error}",
                            file.path.display()
                        );
                    }
                }
            }
            if let Some(tail) = tail.as_mut() {
                for line in &records {
                    tail.write_line(line.as_bytes());
                }
            }
            queues
                .stats
                .normal_written
                .fetch_add(normal_lines, Ordering::Relaxed);
            queues
                .stats
                .priority_written
                .fetch_add(priority_lines, Ordering::Relaxed);
            queues
                .stats
                .written
                .fetch_add(lines as u64, Ordering::Relaxed);
            queues
                .stats
                .written_bytes
                .fetch_add(batch_bytes_total as u64, Ordering::Relaxed);
            crate::util::observability::bump_log_writer();
            dirty = true;
            if urgent {
                flush_output(&mut file, &mut tail, &mut last_flush, &mut dirty, queues);
            }
        }

        if !flush_requests.is_empty() {
            let ready: Vec<bool> = flush_requests
                .iter()
                .map(|(targets, _)| queues.stats.flush_ready(*targets))
                .collect();
            if ready.iter().any(|ready| *ready) {
                flush_output(&mut file, &mut tail, &mut last_flush, &mut dirty, queues);
            }
            let mut remaining = Vec::with_capacity(flush_requests.len());
            for ((targets, ack), is_ready) in flush_requests.into_iter().zip(ready) {
                if is_ready {
                    let _ = ack.send(());
                } else {
                    remaining.push((targets, ack));
                }
            }
            flush_requests = remaining;
        }

        if dirty && last_flush.elapsed() >= WRITER_FLUSH_INTERVAL {
            flush_output(&mut file, &mut tail, &mut last_flush, &mut dirty, queues);
        }

        if stop_ack.is_some() && lines == 0 && notices == 0 {
            flush_output(&mut file, &mut tail, &mut last_flush, &mut dirty, queues);
            for (_, pending) in flush_requests.drain(..) {
                let _ = pending.send(());
            }
            if let Some(ack) = stop_ack.take() {
                let _ = ack.send(());
            }
            return;
        }

        if lines == 0 && notices == 0 {
            match wake.recv_timeout(WRITER_IDLE_WAIT) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if stop_ack.is_none() {
                        return;
                    }
                }
            }
        }
    }
}

fn mark_main_thread() {
    let _ = MAIN_THREAD_ID.set(std::thread::current().id());
}

fn current_thread_name() -> String {
    if let Some(name) = std::thread::current().name()
        && !name.is_empty()
    {
        return sanitize_thread_name(name);
    }
    if MAIN_THREAD_ID.get() == Some(&std::thread::current().id()) {
        "main".to_owned()
    } else {
        "unnamed".to_owned()
    }
}

fn sanitize_thread_name(name: &str) -> String {
    name.chars()
        .take(32)
        .map(|character| {
            if character.is_ascii_whitespace() {
                '_'
            } else {
                character
            }
        })
        .collect()
}

fn level_tag(level: Level) -> char {
    match level {
        Level::Error => 'E',
        Level::Warn => 'W',
        Level::Info => 'I',
        Level::Debug => 'D',
        Level::Trace => 'T',
    }
}

/// One log line in the format documented at the top of this module.
pub(crate) fn format_log_line(
    level: Level,
    thread: &str,
    target: &str,
    message: &str,
    now: SystemTime,
    monotonic_millis: u64,
    context: Option<(u64, u64)>,
) -> String {
    let thread = if thread.is_empty() {
        "unnamed".to_owned()
    } else {
        sanitize_thread_name(thread)
    };
    let seconds = monotonic_millis / 1000;
    let millis = monotonic_millis % 1000;
    let mut line = format!(
        "[{} +{seconds}.{millis:03} {} {thread} ",
        utc_timestamp_millis(now),
        level_tag(level),
    );
    if let Some((frame, tick)) = context {
        if frame != 0 {
            line.push_str(&format!("f={frame} "));
        }
        if tick != 0 {
            line.push_str(&format!("t={tick} "));
        }
    }
    line.push_str(target);
    line.push_str("] ");
    line.push_str(message);
    line.push('\n');
    line
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` in UTC, matching the order of
/// [`utc_timestamp`].
pub(crate) fn utc_timestamp_millis(time: SystemTime) -> String {
    let millis = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.subsec_millis());
    let seconds = utc_timestamp(time);
    let base = seconds.strip_suffix('Z').unwrap_or(&seconds);
    format!("{base}.{millis:03}Z")
}

/// Lightweight rate limiter for repeated warnings: the first call and one call
/// per `interval_ms` pass, and each passing call reports how many calls were
/// suppressed since the previous one. Atomic and allocation-free so a hot path
/// can call it without formatting a message.
pub struct RateLimited {
    interval_ms: u64,
    last_ms: AtomicU64,
    suppressed: AtomicUsize,
}

impl RateLimited {
    pub const fn new(interval_ms: u64) -> Self {
        Self {
            interval_ms,
            last_ms: AtomicU64::new(0),
            suppressed: AtomicUsize::new(0),
        }
    }

    /// Returns `Some(suppressed_since_last)` when a line should be logged.
    pub fn check(&self, now_ms: u64) -> Option<usize> {
        loop {
            let last = self.last_ms.load(Ordering::Relaxed);
            if last != 0 && now_ms.saturating_sub(last) < self.interval_ms {
                self.suppressed.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            if self
                .last_ms
                .compare_exchange_weak(last, now_ms.max(1), Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                return Some(self.suppressed.swap(0, Ordering::AcqRel));
            }
        }
    }

    pub fn suppressed(&self) -> usize {
        self.suppressed.load(Ordering::Relaxed)
    }
}

/// Logs a one-time warning without formatting the message on later calls.
pub struct LogOnce {
    logged: AtomicBool,
}

impl LogOnce {
    pub const fn new() -> Self {
        Self {
            logged: AtomicBool::new(false),
        }
    }

    pub fn should_log(&self) -> bool {
        !self.logged.swap(true, Ordering::AcqRel)
    }
}

/// Fixed-size browser/embedded log ring. Unlike the desktop file logger it
/// never touches the filesystem or starts a thread.
pub struct LogRing {
    max_bytes: usize,
    max_lines: usize,
    inner: Mutex<LogRingInner>,
}

struct LogRingInner {
    lines: VecDeque<String>,
    bytes: usize,
}

impl LogRing {
    pub const fn new(max_bytes: usize, max_lines: usize) -> Self {
        Self {
            max_bytes,
            max_lines,
            inner: Mutex::new(LogRingInner {
                lines: VecDeque::new(),
                bytes: 0,
            }),
        }
    }

    pub fn push(&self, line: &str) {
        let max_bytes = self.max_bytes.max(1);
        // Reserve one byte for the newline `text` adds back, so the line we
        // just pushed is never larger than the whole ring by itself.
        let line_limit = max_bytes - 1;
        let mut text = line.trim_end_matches(['\r', '\n']).to_owned();
        if text.len() > line_limit {
            let mut end = line_limit;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.bytes = inner.bytes.saturating_add(text.len() + 1);
        inner.lines.push_back(text);
        let max_lines = self.max_lines.max(1);
        while inner.bytes > max_bytes || inner.lines.len() > max_lines {
            let Some(removed) = inner.lines.pop_front() else {
                break;
            };
            inner.bytes = inner.bytes.saturating_sub(removed.len() + 1);
        }
    }

    pub fn text(&self) -> String {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut text = String::with_capacity(inner.bytes);
        for line in &inner.lines {
            text.push_str(line);
            text.push('\n');
        }
        text
    }

    pub fn clear(&self) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.lines.clear();
        inner.bytes = 0;
    }

    pub fn bytes(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .bytes
    }

    pub fn line_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .lines
            .len()
    }
}

static MEMORY_LOG: LogRing = LogRing::new(256 * 1024, 4096);

/// Copy of the browser log ring for the page's diagnostics UI.
pub fn memory_log_text() -> String {
    MEMORY_LOG.text()
}

pub fn clear_memory_log() {
    MEMORY_LOG.clear();
}

/// Append a line to the browser log ring without going through `log` (the
/// panic hook uses this so a panic is visible in the page's exported log).
pub fn append_memory_log(line: &str) {
    MEMORY_LOG.push(line);
}

/// Install the memory-ring logger for browser builds. `console` receives each
/// complete line; the same line is kept in the bounded ring.
pub fn init_memory_logger(
    default_filter: &str,
    console: fn(&str),
) -> Result<(), log::SetLoggerError> {
    mark_main_thread();
    let filter = Filter::parse(default_filter);
    let max_level = filter.max_level();
    let logger = Box::leak(Box::new(Logger {
        filter,
        destination: Destination::Memory(MemorySink { console }),
    }));
    log::set_logger(logger)?;
    log::set_max_level(max_level);
    Ok(())
}

/// What the writer had to drop for this process, for crash reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LogIntegrity {
    pub dropped: u64,
    pub error_overflow: bool,
    /// Log file write or flush failures; the affected records may be missing.
    pub write_failures: u64,
    /// Records in batches whose file write failed.
    pub lost_write_lines: u64,
    /// The emergency log stopped accepting records at its 1 MiB cap.
    pub emergency_capped: bool,
    /// The emergency log could not be written at all.
    pub emergency_failed: bool,
    /// The log-writer thread panicked; queued and later records are missing.
    pub writer_panicked: bool,
}

impl LogIntegrity {
    pub fn incomplete(self) -> bool {
        self.dropped > 0
            || self.error_overflow
            || self.write_failures > 0
            || self.emergency_capped
            || self.emergency_failed
            || self.writer_panicked
    }
}

fn integrity_of(stats: &QueueStats) -> LogIntegrity {
    LogIntegrity {
        dropped: stats.total_dropped.load(Ordering::Relaxed),
        error_overflow: stats.ever_error_overflow.load(Ordering::Relaxed),
        write_failures: stats.write_failures.load(Ordering::Relaxed),
        lost_write_lines: stats.lost_write_lines.load(Ordering::Relaxed),
        emergency_capped: stats.emergency_capped.load(Ordering::Relaxed),
        emergency_failed: stats.emergency_failed.load(Ordering::Relaxed),
        writer_panicked: stats.writer_panicked.load(Ordering::Relaxed),
    }
}

pub fn log_integrity() -> LogIntegrity {
    LOG_QUEUE_STATS
        .get()
        .map_or_else(LogIntegrity::default, |stats| integrity_of(stats))
}

/// Bytes of log lines the file writer has accepted for this process.
pub fn log_bytes_written() -> u64 {
    LOG_QUEUE_STATS
        .get()
        .map_or(0, |stats| stats.written_bytes.load(Ordering::Relaxed))
}

/// Accepted records still waiting for the writer thread.
pub fn log_queue_backlog() -> u64 {
    LOG_QUEUE_STATS.get().map_or(0, |stats| {
        let enqueued = stats.enqueued.load(Ordering::Relaxed);
        let written = stats.written.load(Ordering::Relaxed);
        enqueued.saturating_sub(written)
    })
}

/// Watchdog fallback: append straight to the emergency file, bypassing every
/// queue and the writer thread (stderr when no file logger owns a path).
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn write_watchdog_emergency(message: &str) {
    let line = format_log_line(
        Level::Error,
        "watchdog",
        "watchdog",
        message,
        SystemTime::now(),
        crate::util::observability::monotonic_millis(),
        crate::util::observability::log_context(),
    );
    match EMERGENCY_LOG.get() {
        Some(path) => match append_emergency(path, &line) {
            Ok(true) => {}
            Ok(false) => {
                if let Some(stats) = LOG_QUEUE_STATS.get()
                    && !stats.emergency_capped.swap(true, Ordering::AcqRel)
                {
                    let _ = writeln!(
                        io::stderr(),
                        "VERA20k emergency log {} reached its 1 MiB limit; further watchdog records go to stderr",
                        path.display()
                    );
                }
                let _ = writeln!(io::stderr(), "{}", line.trim_end());
            }
            Err(error) => {
                if let Some(stats) = LOG_QUEUE_STATS.get()
                    && !stats.emergency_failed.swap(true, Ordering::AcqRel)
                {
                    let _ = writeln!(
                        io::stderr(),
                        "VERA20k could not write the emergency log {}: {error}; writing records to stderr",
                        path.display()
                    );
                }
                let _ = writeln!(io::stderr(), "{}", line.trim_end());
            }
        },
        None => {
            let _ = writeln!(io::stderr(), "{}", line.trim_end());
        }
    }
}

struct MemorySink {
    console: fn(&str),
}

struct Logger {
    filter: Filter,
    destination: Destination,
}

/// The crates split out of `vera20k-core` and the client, by the target
/// prefix their records carry, and the prefix they had as their modules. A record keeps its
/// old target (`vera20k_util::util::logging` reads `vera20k_core::util::logging`),
/// so `RUST_LOG` directives, log lines and the dashboard read as before.
const SPLIT_CRATES: &[(&str, &str)] = &[
    ("vera20k_util::", "vera20k_core::"),
    ("vera20k_assets::", "vera20k_core::"),
    ("vera20k_rules::", "vera20k_core::"),
    ("vera20k_map::", "vera20k_core::"),
    ("vera20k_i18n::", "vera20k::"),
    ("vera20k_ui::", "vera20k::"),
    ("vera20k_audio::", "vera20k::"),
    ("vera20k_render::", "vera20k::"),
    ("vera20k_app_leaf::", "vera20k::"),
    ("vera20k_app_match::", "vera20k::"),
    ("vera20k_app_services::", "vera20k::"),
    ("vera20k_app_input::", "vera20k::"),
    ("vera20k_app_presentation::", "vera20k::"),
    ("vera20k_app_menus::", "vera20k::"),
    ("vera20k_app_frontend::", "vera20k::"),
    ("vera20k_app_online::", "vera20k::"),
    ("vera20k_app_tactical_capture::", "vera20k::"),
    ("vera20k_app_shell_capture::", "vera20k::"),
    ("vera20k_asset_tools::", "vera20k::"),
    (
        "vera20k::app::in_game_dispatch::",
        "vera20k::app::input::dispatch::",
    ),
];

/// `target` as it read before the crates were split (see [`SPLIT_CRATES`]).
fn canonical_target(target: &str) -> std::borrow::Cow<'_, str> {
    if target == "vera20k::app::in_game_dispatch" {
        return "vera20k::app::input::dispatch".into();
    }
    for (split, home) in SPLIT_CRATES {
        if let Some(rest) = target.strip_prefix(split) {
            return format!("{home}{rest}").into();
        }
    }
    target.into()
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        #[cfg(target_os = "horizon")]
        if metadata.level() > Level::Warn && !HORIZON_DIAGNOSTIC_LOGS.load(Ordering::Relaxed) {
            return false;
        }
        metadata.level() <= self.filter.level_for(&canonical_target(metadata.target()))
    }

    fn log(&self, record: &Record<'_>) {
        #[cfg(target_os = "horizon")]
        if record.level() > Level::Warn && !HORIZON_DIAGNOSTIC_LOGS.load(Ordering::Relaxed) {
            return;
        }
        let target = canonical_target(record.target());
        if record.level() > self.filter.level_for(&target) {
            return;
        }
        let message = record.args().to_string();
        if let Some(text) = &self.filter.message_contains
            && !message.contains(text.as_str())
        {
            return;
        }
        #[cfg(feature = "telemetry")]
        telemetry::record(record.level(), &target, &message);
        let line = format_log_line(
            record.level(),
            &current_thread_name(),
            &target,
            &message,
            SystemTime::now(),
            crate::util::observability::monotonic_millis(),
            crate::util::observability::log_context(),
        );
        // A failed log write has nowhere to be reported.
        let _ = match &self.destination {
            Destination::Stderr => io::stderr().lock().write_all(line.as_bytes()),
            Destination::File(writer) => {
                writer.send(record.level(), line);
                Ok(())
            }
            Destination::Memory(sink) => {
                MEMORY_LOG.push(&line);
                (sink.console)(&line);
                Ok(())
            }
        };
    }

    fn flush(&self) {
        match &self.destination {
            Destination::Stderr => {
                let _ = io::stderr().flush();
            }
            Destination::File(writer) => writer.flush(),
            Destination::Memory(_) => {}
        }
    }
}

/// A parsed `RUST_LOG` value.
struct Filter {
    /// `(target prefix, level)`, shortest prefix first; `None` is the default.
    directives: Vec<(Option<String>, LevelFilter)>,
    message_contains: Option<String>,
}

impl Filter {
    fn parse(spec: &str) -> Self {
        let (directives_text, message_contains) = match spec.split_once('/') {
            Some((directives, text)) => (directives, Some(text.to_owned())),
            None => (spec, None),
        };
        let mut directives: Vec<(Option<String>, LevelFilter)> = Vec::new();
        for directive in directives_text.split(',').map(str::trim) {
            if directive.is_empty() {
                continue;
            }
            let (target, level) = match directive.split_once('=') {
                None => match directive.parse() {
                    Ok(level) => (None, level),
                    Err(_) => (Some(directive), LevelFilter::Trace),
                },
                Some((target, level)) if level.trim().is_empty() => {
                    (Some(target.trim()), LevelFilter::Trace)
                }
                Some((target, level)) => match level.trim().parse() {
                    Ok(level) => (Some(target.trim()), level),
                    Err(_) => {
                        eprintln!("warning: invalid logging spec '{level}', ignoring it");
                        continue;
                    }
                },
            };
            let target = target.map(str::to_owned);
            // A repeated target keeps its last level.
            directives.retain(|(existing, _)| *existing != target);
            directives.push((target, level));
        }
        if directives.is_empty() {
            directives.push((None, LevelFilter::Error));
        }
        directives.sort_by_key(|(target, _)| target.as_ref().map_or(0, String::len));
        Self {
            directives,
            message_contains,
        }
    }

    /// The level of the longest directive prefix of `target`; `Off` when none match.
    fn level_for(&self, target: &str) -> LevelFilter {
        let level = self
            .directives
            .iter()
            .rev()
            .find(|(prefix, _)| {
                prefix
                    .as_deref()
                    .is_none_or(|prefix| target.starts_with(prefix))
            })
            .map_or(LevelFilter::Off, |&(_, level)| level);
        // ureq and tungstenite TRACE include unredacted HTTP and WebSocket
        // wire data (the lobby stream's bearer and frames). This logger owns
        // every destination (including telemetry); RUST_LOG must never expose
        // account passwords, bearer tokens or relay grants. Keep diagnostic
        // errors without accepting dependency wire/debug logs.
        // https://docs.rs/ureq/3.5.0/ureq/#unversioned
        if matches!(
            target.split("::").next(),
            Some("ureq" | "ureq_proto" | "tungstenite")
        ) {
            level.min(LevelFilter::Info)
        } else {
            level
        }
    }

    fn max_level(&self) -> LevelFilter {
        self.directives
            .iter()
            .map(|&(_, level)| level)
            .max()
            .unwrap_or(LevelFilter::Off)
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ` for `time`, in UTC; the epoch for earlier times.
pub(crate) fn utc_timestamp(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, second_of_day) = (seconds / 86_400, seconds % 86_400);
    // Gregorian date from days since 1970-01-01 (Howard Hinnant's civil_from_days).
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second_of_day / 3_600,
        second_of_day / 60 % 60,
        second_of_day % 60
    )
}

thread_local! {
    /// True while this thread is inside the panic hook; recursive hook entry
    /// skips the reporting work and forwards to the previous hook.
    static IN_PANIC_HOOK: Cell<bool> = const { Cell::new(false) };
}

struct PanicRecursionGuard;

impl Drop for PanicRecursionGuard {
    fn drop(&mut self) {
        IN_PANIC_HOOK.with(|flag| flag.set(false));
    }
}

struct PanicActiveGuard;

impl Drop for PanicActiveGuard {
    fn drop(&mut self) {
        PANIC_ACTIVE_COUNT.fetch_sub(1, Ordering::Release);
    }
}

/// Register a panic hook that writes the panic info and backtrace to the log
/// file when one is available. Every panic writes its own timestamped file in
/// the current run's crash directory; the first panic also creates retail's
/// root `except.txt` report in the current working directory and copies it to
/// the crash directory. Recursive hook entry on one thread is suppressed while
/// panics on different threads write independent files. An online match's note
/// says that it crashed ([`super::match_exit`]). The default stderr hook is
/// preserved so terminal users still see output. `notify` runs last, once all
/// of that is written, so a player without a terminal can be told; it must not
/// panic.
pub fn install_panic_hook(
    log_path: Option<&Path>,
    notify: Option<fn(&std::panic::PanicHookInfo<'_>)>,
) {
    let prev_hook = std::panic::take_hook();
    let log_path = log_path.map(Path::to_owned);

    std::panic::set_hook(Box::new(move |info| {
        if IN_PANIC_HOOK.with(|flag| flag.replace(true)) {
            prev_hook(info);
            return;
        }
        let _thread_guard = PanicRecursionGuard;
        PANIC_ACTIVE_COUNT.fetch_add(1, Ordering::AcqRel);
        let _active_guard = PanicActiveGuard;

        // Capture while the panic stack is still live.
        let backtrace = Backtrace::force_capture();

        // Records still queued for the writer thread would die with the process.
        log::logger().flush();

        if let Some(log_path) = &log_path
            && let Ok(mut file) = crate::util::crash::open_append_plain_file(log_path, false)
        {
            let _ = writeln!(file, "\n========== PANIC ==========");
            let _ = writeln!(file, "{info}");
            let _ = writeln!(file, "\n{backtrace}");
            let _ = writeln!(file, "===========================");
            let _ = file.flush();
        }

        let first = FIRST_PANIC_CLAIMED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        let report = exception_dump_report(info, &backtrace);
        if first {
            let _ = write_exception_dump_text(Path::new("except.txt"), &report);
            crate::util::crash::write_except_copy(&report);
        }
        let thread_name = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        crate::util::crash::record_panic(
            &info.to_string(),
            &backtrace.to_string(),
            &thread_name,
            first,
        );
        super::match_exit::leaving(super::match_exit::Ended::Crashed);

        // Preserve default stderr output for terminal users.
        prev_hook(info);

        if let Some(notify) = notify {
            notify(info);
        }
    }));
}

#[allow(dead_code)]
struct ExceptionDumpGuard<'a> {
    active: &'a AtomicBool,
}

impl Drop for ExceptionDumpGuard<'_> {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

#[allow(dead_code)]
#[inline]
fn claim_exception_dump(active: &AtomicBool) -> Option<ExceptionDumpGuard<'_>> {
    active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .ok()
        .map(|_| ExceptionDumpGuard { active })
}

fn exception_dump_report(info: &std::panic::PanicHookInfo<'_>, backtrace: &Backtrace) -> String {
    normalize_crlf(&format!(
        "{info}\nInternal Version {}\n\n{backtrace}\n",
        crate::util::version::retail_internal_version()
    ))
}

fn write_exception_dump_text(path: &Path, report: &str) -> io::Result<()> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a regular file", path.display()),
        )
    };
    if let Ok(metadata) = fs::symlink_metadata(path)
        && !crate::util::crash::is_plain_file_metadata(&metadata)
    {
        return Err(invalid());
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Keep other processes from reading a half-written except.txt, and
        // open a final reparse point itself so the handle check can refuse it.
        options
            .share_mode(0)
            .attributes(0x80)
            .custom_flags(0x0020_0000);
    }
    #[cfg(all(unix, not(target_os = "horizon")))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = options.open(path)?;
    if !crate::util::crash::is_plain_file_metadata(&file.metadata()?) {
        return Err(invalid());
    }
    file.write_all(report.as_bytes())?;
    file.flush()
}

fn normalize_crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

#[cfg(all(test, tests_util))]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use log::{Level, LevelFilter};

    use crate::util::time::Instant;

    use super::{
        CAPTURE_LOG_KEEP_SECS, EMERGENCY_LOG_MAX_BYTES, Filter, FlushTargets, KEPT_LOG_RUNS,
        LogOnce, LogQueues, LogRing, QueueStats, RateLimited, RollingFile, append_emergency,
        archive_live_log, capture_stream_name, claim_exception_dump, format_log_line,
        helper_stream_name, integrity_of, is_capture_stream, is_helper_stream, prune_old_logs,
        prune_stale_capture_logs, utc_timestamp, utc_timestamp_millis, write_exception_dump_text,
    };

    #[test]
    fn capture_runs_get_unique_stream_names_instead_of_ra2() {
        assert!(!is_capture_stream("ra2", true));
        assert!(is_capture_stream("ra2", false));
        assert!(!is_capture_stream("map-picture", false));
        assert!(is_helper_stream("map-picture"));
        assert!(!is_helper_stream("ra2"));
        let first = capture_stream_name(pinned_time(), 42);
        assert_eq!(first, "capture-20261018T202436Z-000-42");
        assert_ne!(first, capture_stream_name(pinned_time(), 43));
        assert_ne!(
            first,
            capture_stream_name(pinned_time() + Duration::from_millis(7), 42)
        );
        let helper = helper_stream_name("map-picture", pinned_time(), 42);
        assert_eq!(helper, "map-picture-20261018T202436Z-42");
        assert_ne!(helper, helper_stream_name("map-picture", pinned_time(), 43));
        assert_ne!(
            helper,
            helper_stream_name("map-picture", pinned_time() + Duration::from_secs(1), 42)
        );
    }

    #[test]
    fn stale_capture_logs_are_pruned_without_touching_the_main_game_logs() {
        let dir =
            std::env::temp_dir().join(format!("vera20k-capture-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "capture-20261224T112857Z-073-42.log",
            "capture-20261224T112857Z-073-42-emergency.log",
            "capture-20261224T112857Z-073-42-20261224T113000Z.log.gz",
            "capture-20261224T112857Z-073-42-session.json",
            "map-picture-20261224T112857Z-42.log",
            "map-picture-20261224T112857Z-42-emergency.log",
            "map-picture-20261224T112857Z-42-20261224T113000Z.log.gz",
            "map-picture-20261224T112857Z-42-session.json",
            "map-picture-session.json",
            "map-picture.log",
            "map-picture-emergency.log",
            "ra2.log",
            "ra2-emergency.log",
            "session.json",
            "notes.txt",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        prune_stale_capture_logs(&dir, SystemTime::now());
        assert!(dir.join("capture-20261224T112857Z-073-42.log").exists());
        assert!(
            dir.join("map-picture-20261224T112857Z-42-session.json")
                .exists()
        );

        let expired = SystemTime::now() + Duration::from_secs(CAPTURE_LOG_KEEP_SECS + 1);
        prune_stale_capture_logs(&dir, expired);
        for name in [
            "capture-20261224T112857Z-073-42.log",
            "capture-20261224T112857Z-073-42-emergency.log",
            "capture-20261224T112857Z-073-42-20261224T113000Z.log.gz",
            "capture-20261224T112857Z-073-42-session.json",
            "map-picture-20261224T112857Z-42.log",
            "map-picture-20261224T112857Z-42-emergency.log",
            "map-picture-20261224T112857Z-42-20261224T113000Z.log.gz",
            "map-picture-20261224T112857Z-42-session.json",
            "map-picture-session.json",
            "map-picture.log",
            "map-picture-emergency.log",
        ] {
            assert!(!dir.join(name).exists(), "{name} should be pruned");
        }
        for name in ["ra2.log", "ra2-emergency.log", "session.json", "notes.txt"] {
            assert!(dir.join(name).exists(), "{name} must be kept");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn pinned_time() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_792_355_076)
    }

    #[test]
    fn the_live_log_is_sliced_to_a_dated_gz_and_old_slices_are_pruned() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("vera20k-log-archive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        std::fs::write(&live, b"previous run").unwrap();

        let archived = archive_live_log(&live, "ra2", pinned_time())
            .unwrap()
            .unwrap();
        assert_eq!(archived, dir.join("ra2-20261018T202436Z.log.gz"));
        assert!(!live.exists(), "the live path is freed for the new run");
        let mut decoder = flate2::read::GzDecoder::new(std::fs::File::open(&archived).unwrap());
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, b"previous run");

        // An empty or missing live log leaves no archive behind.
        std::fs::write(&live, b"").unwrap();
        assert_eq!(archive_live_log(&live, "ra2", pinned_time()).unwrap(), None);
        assert!(live.exists());
        std::fs::remove_file(&live).unwrap();
        assert_eq!(archive_live_log(&live, "ra2", pinned_time()).unwrap(), None);

        // Oldest slices go once there are more than `keep`; the live path is
        // never a candidate.
        let older = dir.join("ra2-20260101T000000Z.log.gz");
        let newer = dir.join("ra2-20260102T000000Z.log.gz");
        std::fs::write(&older, b"old").unwrap();
        std::fs::write(&newer, b"new").unwrap();
        std::fs::write(&live, b"live run").unwrap();
        prune_old_logs(&dir, "ra2", 2);
        assert!(!older.exists());
        assert!(newer.exists());
        assert!(archived.exists());
        assert_eq!(std::fs::read(&live).unwrap(), b"live run");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn archiving_rejects_a_directory_without_renaming_it() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-log-archive-directory-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let live = dir.join("ra2.log");
        std::fs::create_dir_all(&live).unwrap();
        assert!(archive_live_log(&live, "ra2", pinned_time()).is_err());
        assert!(live.is_dir());
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(leftovers, vec![std::ffi::OsString::from("ra2.log")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn log_writers_archive_and_except_txt_refuse_symbolic_links() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-log-symlink-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("outside.txt");
        std::fs::write(&target, b"keep").unwrap();

        let live = dir.join("ra2.log");
        std::os::unix::fs::symlink(&target, &live).unwrap();
        assert!(
            RollingFile::open_with_clock(live.clone(), "ra2".to_owned(), 1024, pinned_time)
                .is_err()
        );
        assert!(archive_live_log(&live, "ra2", pinned_time()).is_err());
        assert!(
            std::fs::symlink_metadata(&live)
                .unwrap()
                .file_type()
                .is_symlink(),
            "a rejected live log must stay where the player put it"
        );

        let emergency = dir.join("ra2-emergency.log");
        std::os::unix::fs::symlink(&target, &emergency).unwrap();
        assert!(append_emergency(&emergency, "emergency").is_err());

        let except = dir.join("except.txt");
        std::os::unix::fs::symlink(&target, &except).unwrap();
        assert!(write_exception_dump_text(&except, "panic report").is_err());

        let normal = dir.join("plain-except.txt");
        write_exception_dump_text(&normal, "panic report").unwrap();
        assert_eq!(std::fs::read(&normal).unwrap(), b"panic report");
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn same_second_slices_use_a_fresh_name_and_prune_in_run_order() {
        let dir =
            std::env::temp_dir().join(format!("vera20k-log-same-second-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        std::fs::write(&live, b"first").unwrap();
        let first = archive_live_log(&live, "ra2", pinned_time())
            .unwrap()
            .unwrap();
        assert_eq!(first, dir.join("ra2-20261018T202436Z.log.gz"));
        std::fs::write(&live, b"second").unwrap();
        let second = archive_live_log(&live, "ra2", pinned_time())
            .unwrap()
            .unwrap();
        assert_eq!(second, dir.join("ra2-20261018T202436Z-1.log.gz"));
        assert!(!dir.join("ra2-20261018T202436Z.log").exists());

        // The `-1` slice is newer than the unsuffixed slice at the same
        // timestamp, and an older day still goes first.
        let oldest = dir.join("ra2-20260101T000000Z.log.gz");
        std::fs::write(&oldest, b"old").unwrap();
        prune_old_logs(&dir, "ra2", 2);
        assert!(!oldest.exists());
        assert!(first.exists());
        assert!(second.exists());
        prune_old_logs(&dir, "ra2", 1);
        assert!(!first.exists());
        assert!(second.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pruning_keeps_the_emergency_log_out_of_the_archive_retention() {
        let dir =
            std::env::temp_dir().join(format!("vera20k-log-emergency-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let emergency = dir.join("ra2-emergency.log");
        std::fs::write(&emergency, b"emergency").unwrap();
        for day in 1..=3 {
            std::fs::write(dir.join(format!("ra2-2026010{day}T000000Z.log.gz")), b"old").unwrap();
        }
        prune_old_logs(&dir, "ra2", 2);
        assert!(emergency.exists(), "emergency log must not be pruned");
        let kept: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| super::is_log_archive(name, "ra2"))
            .collect();
        assert_eq!(kept.len(), 2);
        assert!(!dir.join("ra2-20260101T000000Z.log.gz").exists());
        assert!(dir.join("ra2-20260103T000000Z.log.gz").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    static FAILING_ARCHIVE_CALLS: AtomicUsize = AtomicUsize::new(0);

    fn failing_archive(
        _path: &std::path::Path,
        _name: &str,
        _now: SystemTime,
    ) -> std::io::Result<Option<std::path::PathBuf>> {
        FAILING_ARCHIVE_CALLS.fetch_add(1, Ordering::Relaxed);
        Err(std::io::Error::other("log file is busy"))
    }

    #[test]
    fn a_failed_slice_backs_off_instead_of_retrying_every_write() {
        let dir = std::env::temp_dir().join(format!("vera20k-log-retry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        FAILING_ARCHIVE_CALLS.store(0, Ordering::Relaxed);
        let live = dir.join("ra2.log");
        let mut file =
            RollingFile::open_with_clock(live.clone(), "ra2".to_owned(), 8, pinned_time).unwrap();
        file.archive = failing_archive;
        file.write_line(b"123456789").unwrap();
        assert_eq!(FAILING_ARCHIVE_CALLS.load(Ordering::Relaxed), 1);
        // Failed slicing keeps the bytes in the live log and does not retry
        // until another limit's worth of bytes has been written.
        file.write_line(b"a").unwrap();
        file.write_line(b"bcdefg").unwrap();
        assert_eq!(
            FAILING_ARCHIVE_CALLS.load(Ordering::Relaxed),
            1,
            "fewer than eight new bytes after the failure must not retry the slice"
        );
        file.write_line(b"h").unwrap();
        assert_eq!(FAILING_ARCHIVE_CALLS.load(Ordering::Relaxed), 2);
        file.write_line(b"i").unwrap();
        assert_eq!(FAILING_ARCHIVE_CALLS.load(Ordering::Relaxed), 2);
        assert_eq!(std::fs::read(&live).unwrap(), b"123456789abcdefghi");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_full_live_log_prunes_old_slices_during_play() {
        let dir =
            std::env::temp_dir().join(format!("vera20k-log-prune-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for index in 0..KEPT_LOG_RUNS {
            let name = format!("ra2-20260101T0000{index:02}Z.log.gz");
            std::fs::write(dir.join(name), b"old").unwrap();
        }
        let live = dir.join("ra2.log");
        let mut file =
            RollingFile::open_with_clock(live.clone(), "ra2".to_owned(), 8, pinned_time).unwrap();
        file.write_line(b"123456789").unwrap();
        assert!(!dir.join("ra2-20260101T000000Z.log.gz").exists());
        let archives = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| super::is_log_archive(name, "ra2"))
            })
            .count();
        assert_eq!(archives, KEPT_LOG_RUNS);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_full_live_log_is_sliced_and_writing_continues_in_a_fresh_one() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("vera20k-log-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        let mut file =
            RollingFile::open_with_clock(live.clone(), "ra2".to_owned(), 8, pinned_time).unwrap();
        file.write_line(b"12345678").unwrap();
        assert_eq!(std::fs::read(&live).unwrap(), b"12345678");

        // The line that crossed the limit belongs to the archived slice; the
        // fresh live log starts with the following line.
        file.write_line(b"9").unwrap();
        let archive = dir.join("ra2-20261018T202436Z.log.gz");
        assert!(archive.exists());
        assert!(std::fs::read(&live).unwrap().is_empty());
        file.write_line(b"next").unwrap();
        assert_eq!(std::fs::read(&live).unwrap(), b"next");

        let mut decoder = flate2::read::GzDecoder::new(std::fs::File::open(&archive).unwrap());
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, b"123456789");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_line_after_a_closed_live_log_is_written_after_reopening() {
        let dir = std::env::temp_dir().join(format!("vera20k-log-reopen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        let mut file =
            RollingFile::open_with_clock(live.clone(), "ra2".to_owned(), 1024, pinned_time)
                .unwrap();
        // A rollover whose reopen failed leaves the handle closed; the next
        // line must reopen and be written instead of being dropped.
        file.file = None;
        file.len = 0;
        file.write_line(b"after reopen\n").unwrap();
        assert_eq!(std::fs::read(&live).unwrap(), b"after reopen\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn split_crates_keep_the_targets_they_had_as_engine_modules() {
        use super::canonical_target;
        assert_eq!(
            canonical_target("vera20k_util::util::logging"),
            "vera20k_core::util::logging"
        );
        assert_eq!(
            canonical_target("vera20k_core::sim::world"),
            "vera20k_core::sim::world"
        );
        assert_eq!(
            canonical_target("vera20k_rules::rules::ruleset"),
            "vera20k_core::rules::ruleset"
        );
        assert_eq!(
            canonical_target("vera20k_map::map::theater"),
            "vera20k_core::map::theater"
        );
        assert_eq!(
            canonical_target("vera20k_ui::ui::shell"),
            "vera20k::ui::shell"
        );
        assert_eq!(canonical_target("vera20k_i18n::i18n"), "vera20k::i18n");
        assert_eq!(
            canonical_target("vera20k_audio::audio::sfx"),
            "vera20k::audio::sfx"
        );
        assert_eq!(
            canonical_target("vera20k_render::render::gpu"),
            "vera20k::render::gpu"
        );
        assert_eq!(
            canonical_target("vera20k_app_leaf::app::config"),
            "vera20k::app::config"
        );
        assert_eq!(
            canonical_target("vera20k_app_match::app::match_bootstrap"),
            "vera20k::app::match_bootstrap"
        );
        assert_eq!(
            canonical_target("vera20k_app_services::app::shell_wol::live_service::http"),
            "vera20k::app::shell_wol::live_service::http"
        );
        assert_eq!(
            canonical_target("vera20k_app_input::app::input::camera"),
            "vera20k::app::input::camera"
        );
        assert_eq!(
            canonical_target("vera20k_app_presentation::app::presentation::render"),
            "vera20k::app::presentation::render"
        );
        assert_eq!(
            canonical_target("vera20k_app_menus::app::input::pause_menu"),
            "vera20k::app::input::pause_menu"
        );
        assert_eq!(
            canonical_target("vera20k_app_frontend::app::shell_skirmish"),
            "vera20k::app::shell_skirmish"
        );
        assert_eq!(
            canonical_target("vera20k_app_online::app::shell_wol::lobby"),
            "vera20k::app::shell_wol::lobby"
        );
        assert_eq!(
            canonical_target("vera20k::app::in_game_dispatch"),
            "vera20k::app::input::dispatch"
        );
        assert_eq!(
            canonical_target("vera20k::app::in_game_dispatch::hotkeys"),
            "vera20k::app::input::dispatch::hotkeys"
        );
        assert_eq!(
            Filter::parse("warn,vera20k::app::input::dispatch=info")
                .level_for(&canonical_target("vera20k::app::in_game_dispatch::hotkeys")),
            LevelFilter::Info
        );
        assert_eq!(
            canonical_target(
                "vera20k_app_tactical_capture::app::diagnostics::tactical_capture::session"
            ),
            "vera20k::app::diagnostics::tactical_capture::session"
        );
        assert_eq!(
            canonical_target("vera20k_app_shell_capture::app::diagnostics::shell_capture::movies"),
            "vera20k::app::diagnostics::shell_capture::movies"
        );
        assert_eq!(
            canonical_target("vera20k_asset_tools::asset_tools::verb_ls"),
            "vera20k::asset_tools::verb_ls"
        );
        assert_eq!(canonical_target("vera20k::app"), "vera20k::app");
        assert_eq!(canonical_target("wgpu_hal::metal"), "wgpu_hal::metal");
        // The crate's own records reach a directive written for the old path.
        let filter = Filter::parse("warn,vera20k_core::util=debug");
        assert_eq!(
            filter.level_for(&canonical_target(module_path!())),
            LevelFilter::Debug
        );
    }

    #[test]
    fn rust_log_directives_pick_the_longest_matching_target() {
        let filter =
            Filter::parse("info,wgpu_hal=error, vera20k_core::sim=debug,vera20k_core::sim::miner");
        assert_eq!(filter.level_for("vera20k::app"), LevelFilter::Info);
        assert_eq!(filter.level_for("wgpu_hal::metal"), LevelFilter::Error);
        assert_eq!(
            filter.level_for("vera20k_core::sim::world"),
            LevelFilter::Debug
        );
        assert_eq!(
            filter.level_for("vera20k_core::sim::miner::system"),
            LevelFilter::Trace
        );
        assert_eq!(filter.max_level(), LevelFilter::Trace);
        assert_eq!(filter.message_contains, None);

        let only_rules = Filter::parse("vera20k_core::rules=warn/refused");
        assert_eq!(
            only_rules.level_for("vera20k_core::rules::ini"),
            LevelFilter::Warn
        );
        assert_eq!(only_rules.level_for("vera20k_core::sim"), LevelFilter::Off);
        assert_eq!(only_rules.message_contains.as_deref(), Some("refused"));

        // A repeated target keeps its last level; an empty spec logs errors.
        assert_eq!(
            Filter::parse("debug,warn").level_for("any"),
            LevelFilter::Warn
        );
        assert_eq!(Filter::parse("").level_for("any"), LevelFilter::Error);
        assert_eq!(Filter::parse("off").max_level(), LevelFilter::Off);
    }

    #[test]
    fn http_wire_logging_cannot_expose_credentials_even_with_explicit_trace() {
        let filter = Filter::parse("trace,ureq=trace,ureq_proto::client=trace,tungstenite=trace");
        assert_eq!(filter.level_for("ureq::request"), LevelFilter::Info);
        assert_eq!(filter.level_for("ureq_proto::client"), LevelFilter::Info);
        assert_eq!(
            filter.level_for("tungstenite::handshake::client"),
            LevelFilter::Info
        );
        assert_eq!(filter.level_for("vera20k::app"), LevelFilter::Trace);
        assert_eq!(Filter::parse("off").level_for("ureq"), LevelFilter::Off);
    }

    #[test]
    fn timestamps_are_utc_calendar_dates() {
        let at = |seconds| utc_timestamp(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(at(1_792_355_076), "2026-10-18T20:24:36Z");
        assert_eq!(at(4_107_542_399), "2100-02-28T23:59:59Z");
        assert_eq!(at(4_107_542_400), "2100-03-01T00:00:00Z");
    }

    #[test]
    fn exception_dump_guard_blocks_recursion_then_rearms() {
        let active = AtomicBool::new(false);
        let outer = claim_exception_dump(&active).expect("first handler entry");
        assert!(
            claim_exception_dump(&active).is_none(),
            "recursive handler entry must not overwrite the active report"
        );

        drop(outer);
        assert!(
            claim_exception_dump(&active).is_some(),
            "a later independent handler entry must replace except.txt"
        );
    }

    #[test]
    fn log_lines_carry_millis_monotonic_time_thread_and_context() {
        let line = format_log_line(
            Level::Info,
            "main",
            "vera_ai",
            "hello",
            pinned_time() + Duration::from_millis(482),
            8_493_412,
            Some((234_772, 119_252)),
        );
        assert_eq!(
            line,
            "[2026-10-18T20:24:36.482Z +8493.412 I main f=234772 t=119252 vera_ai] hello\n"
        );
        let plain = format_log_line(
            Level::Warn,
            "third party",
            "target",
            "msg",
            pinned_time(),
            1_000,
            None,
        );
        assert_eq!(
            plain,
            "[2026-10-18T20:24:36.000Z +1.000 W third_party target] msg\n"
        );
        assert_eq!(
            utc_timestamp_millis(pinned_time() + Duration::from_millis(7)),
            "2026-10-18T20:24:36.007Z"
        );
    }

    #[test]
    fn line_writer_writes_rolls_over_and_stops_cleanly() {
        use super::{IN_LOG_WRITER, LineWriter};
        use std::io::Read;
        use std::sync::atomic::Ordering;

        static SAW_WRITER_FLAG: AtomicBool = AtomicBool::new(false);
        fn writer_clock() -> SystemTime {
            SAW_WRITER_FLAG.store(IN_LOG_WRITER.get(), Ordering::Relaxed);
            pinned_time()
        }

        let dir = std::env::temp_dir().join(format!("vera20k-log-writer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        let file =
            RollingFile::open_with_clock(live.clone(), "ra2".to_owned(), 8, writer_clock).unwrap();
        let writer = LineWriter::spawn(file).unwrap();

        writer.send(Level::Info, "12345678".to_owned());
        writer.flush();
        assert_eq!(std::fs::read(&live).unwrap(), b"12345678");

        writer.send(Level::Info, "9".to_owned());
        writer.send(Level::Info, "next".to_owned());
        writer.flush();
        assert!(SAW_WRITER_FLAG.load(Ordering::Relaxed));

        let archive = dir.join("ra2-20261018T202436Z.log.gz");
        assert!(archive.exists());
        let mut decoder = flate2::read::GzDecoder::new(std::fs::File::open(&archive).unwrap());
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, b"123456789");
        assert_eq!(std::fs::read(&live).unwrap(), b"next");

        writer.stop();
        writer.send(Level::Info, "after-stop".to_owned());
        writer.flush();
        assert_eq!(std::fs::read(&live).unwrap(), b"next");

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn line_writer_flush_does_not_deadlock_on_the_writer_thread() {
        use super::{IN_LOG_WRITER, LineWriter};

        struct ResetWriterFlag;
        impl Drop for ResetWriterFlag {
            fn drop(&mut self) {
                IN_LOG_WRITER.set(false);
            }
        }

        let dir =
            std::env::temp_dir().join(format!("vera20k-log-self-flush-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = RollingFile::open(dir.join("ra2.log"), "ra2".to_owned(), 1 << 20).unwrap();
        let writer = LineWriter::spawn(file).unwrap();
        let _reset = ResetWriterFlag;
        IN_LOG_WRITER.set(true);

        // A self-flush must return immediately instead of waiting for the
        // writer thread (which may be blocked or already gone).
        let started = Instant::now();
        writer.flush();
        assert!(started.elapsed() < Duration::from_millis(200));
        drop(_reset);
        writer.stop();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn full_normal_queue_drops_info_but_keeps_priority_errors_and_writes_emergency() {
        let dir = std::env::temp_dir().join(format!("vera20k-log-queue-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let emergency = dir.join("ra2-emergency.log");
        let (queues, receivers) = LogQueues::new(2, 1, emergency.clone());

        queues.enqueue(Level::Info, "info 1\n".to_owned());
        queues.enqueue(Level::Debug, "debug 2\n".to_owned());
        queues.enqueue(Level::Trace, "trace 3 dropped\n".to_owned());
        assert_eq!(queues.stats.dropped.load(Ordering::Relaxed), 1);
        assert_eq!(queues.stats.total_dropped.load(Ordering::Relaxed), 1);
        assert_eq!(queues.stats.normal_enqueued.load(Ordering::Relaxed), 3);
        assert_eq!(queues.stats.normal_written.load(Ordering::Relaxed), 1);
        assert_eq!(
            queues.stats.enqueued.load(Ordering::Relaxed)
                - queues.stats.written.load(Ordering::Relaxed),
            2,
            "dropped records do not count as queue backlog"
        );
        assert_eq!(receivers.normal.try_recv().unwrap(), "info 1\n");
        assert_eq!(receivers.normal.try_recv().unwrap(), "debug 2\n");
        assert!(receivers.normal.try_recv().is_err());

        queues.enqueue(Level::Error, "error 1\n".to_owned());
        queues.enqueue(Level::Error, "error 2 emergency\n".to_owned());
        assert_eq!(queues.stats.priority_enqueued.load(Ordering::Relaxed), 2);
        assert_eq!(queues.stats.priority_written.load(Ordering::Relaxed), 1);
        let backlog = queues.stats.enqueued.load(Ordering::Relaxed)
            - queues.stats.written.load(Ordering::Relaxed);
        assert_eq!(
            backlog, 3,
            "all queued records, including the priority error, count as backlog"
        );
        assert_eq!(receivers.priority.try_recv().unwrap(), "error 1\n");
        assert!(receivers.priority.try_recv().is_err());
        assert!(queues.stats.error_overflow.load(Ordering::Acquire));
        assert!(queues.stats.ever_error_overflow.load(Ordering::Acquire));
        assert_eq!(
            std::fs::read_to_string(&emergency).unwrap(),
            "error 2 emergency\n"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn emergency_log_stops_at_its_size_cap() {
        let dir =
            std::env::temp_dir().join(format!("vera20k-log-emergency-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let emergency = dir.join("ra2-emergency.log");
        let line = format!("{}\n", "x".repeat(1023));
        let enough = EMERGENCY_LOG_MAX_BYTES as usize / line.len() + 5;
        let mut last = true;
        for _ in 0..enough {
            last = append_emergency(&emergency, &line).unwrap();
        }
        assert!(!last, "the last append is reported as capped");
        assert_eq!(
            std::fs::metadata(&emergency).unwrap().len(),
            EMERGENCY_LOG_MAX_BYTES
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn write_failures_and_the_emergency_cap_mark_the_log_incomplete() {
        let stats = QueueStats::default();
        assert!(!integrity_of(&stats).incomplete());

        stats.write_failures.store(1, Ordering::Relaxed);
        stats.lost_write_lines.store(7, Ordering::Relaxed);
        let integrity = integrity_of(&stats);
        assert!(integrity.incomplete());
        assert_eq!(integrity.write_failures, 1);
        assert_eq!(integrity.lost_write_lines, 7);

        let capped = QueueStats::default();
        capped.emergency_capped.store(true, Ordering::Relaxed);
        let integrity = integrity_of(&capped);
        assert!(integrity.incomplete());
        assert!(integrity.emergency_capped);

        let emergency_failed = QueueStats::default();
        emergency_failed
            .emergency_failed
            .store(true, Ordering::Relaxed);
        let integrity = integrity_of(&emergency_failed);
        assert!(integrity.incomplete());
        assert!(integrity.emergency_failed);

        let panicked = QueueStats::default();
        panicked.writer_panicked.store(true, Ordering::Relaxed);
        let integrity = integrity_of(&panicked);
        assert!(integrity.incomplete());
        assert!(integrity.writer_panicked);
    }

    #[test]
    fn a_flush_needs_both_queues_written_not_just_their_total() {
        let stats = QueueStats::default();
        stats.normal_enqueued.store(1, Ordering::Relaxed);
        let targets = stats.flush_targets();
        assert_eq!(
            targets,
            FlushTargets {
                normal: 1,
                priority: 0
            }
        );
        // Priority records enqueued after the flush snapshot cannot satisfy
        // its earlier normal record, even when their count exceeds the total.
        stats.priority_enqueued.store(10, Ordering::Relaxed);
        stats.priority_written.store(10, Ordering::Relaxed);
        assert!(!stats.flush_ready(targets));
        stats.normal_written.store(1, Ordering::Relaxed);
        assert!(stats.flush_ready(targets));
    }

    #[test]
    fn writer_mirrors_tail_drains_on_stop_and_summarises_drops() {
        let dir = std::env::temp_dir().join(format!("vera20k-log-tail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        let tail_path = dir.join("ra2-tail.log");
        let emergency = dir.join("ra2-emergency.log");
        let file = RollingFile::open(live.clone(), "ra2".to_owned(), 1 << 20).unwrap();
        let tail = crate::util::crash::TailMirror::open(&tail_path).unwrap();
        let writer = super::LineWriter::spawn_with_tail(file, Some(tail), emergency).unwrap();

        writer.queues.stats.dropped.store(3, Ordering::Relaxed);
        for index in 0..300 {
            writer.send(Level::Info, format!("line {index}\n"));
        }
        writer.stop();

        let contents = std::fs::read_to_string(&live).unwrap();
        let mut log_lines: Vec<&str> = contents.lines().collect();
        // Writer notices use the live formatting path, so compare structure
        // and content rather than reconstructing the monotonic clock.
        let notice_index = log_lines
            .iter()
            .position(|line| line.contains("dropped 3 log records (log queue full)"))
            .expect("drop summary line");
        let notice = log_lines.remove(notice_index);
        assert!(notice.contains(" W log-writer "));
        assert_eq!(log_lines.len(), 300);
        for (index, line) in log_lines.iter().enumerate() {
            assert_eq!(*line, format!("line {index}"));
        }
        assert_eq!(std::fs::read_to_string(&tail_path).unwrap(), contents);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writer_panic_appends_emergency_and_later_errors_do_not_hang() {
        let dir = std::env::temp_dir().join(format!("vera20k-log-panic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        let emergency = dir.join("ra2-emergency.log");
        let file = RollingFile::open(live, "ra2".to_owned(), 1 << 20).unwrap();
        let writer =
            super::LineWriter::spawn_inner(file, None, emergency.clone(), 2, 1, true).unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while !emergency.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        writer.send(Level::Error, "after panic\n".to_owned());
        let contents = std::fs::read_to_string(&emergency).unwrap();
        assert!(contents.contains("log writer panicked"));
        assert!(contents.contains("after panic"));
        let integrity = integrity_of(&writer.queues.stats);
        assert!(integrity.writer_panicked);
        assert!(integrity.incomplete());
        // Ordinary records are counted as dropped once the writer is gone.
        writer.send(Level::Info, "dropped after panic\n".to_owned());
        writer.flush();
        assert!(writer.queues.stats.total_dropped.load(Ordering::Relaxed) >= 1);
        writer.stop();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writer_panic_marks_a_full_emergency_log_as_capped() {
        let dir =
            std::env::temp_dir().join(format!("vera20k-log-panic-full-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        let emergency = dir.join("ra2-emergency.log");
        std::fs::write(&emergency, vec![b'x'; EMERGENCY_LOG_MAX_BYTES as usize + 1]).unwrap();
        let file = RollingFile::open(live, "ra2".to_owned(), 1 << 20).unwrap();
        let writer =
            super::LineWriter::spawn_inner(file, None, emergency.clone(), 2, 1, true).unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while !writer.queues.stats.emergency_capped.load(Ordering::Relaxed)
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(writer.queues.stats.emergency_capped.load(Ordering::Relaxed));
        assert_eq!(
            std::fs::metadata(&emergency).unwrap().len(),
            EMERGENCY_LOG_MAX_BYTES + 1
        );
        writer.stop();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rate_limited_and_log_once_count_suppressed_lines() {
        let throttle = RateLimited::new(1000);
        assert_eq!(throttle.check(100), Some(0));
        assert_eq!(throttle.check(200), None);
        assert_eq!(throttle.check(300), None);
        assert_eq!(throttle.suppressed(), 2);
        assert_eq!(throttle.check(1100), Some(2));
        assert_eq!(throttle.check(1200), None);
        assert_eq!(throttle.suppressed(), 1);

        let once = LogOnce::new();
        assert!(once.should_log());
        assert!(!once.should_log());
        assert!(!once.should_log());
    }

    #[test]
    fn memory_log_ring_stays_bounded() {
        let ring = LogRing::new(48, 4);
        for index in 0..100 {
            ring.push(&format!("record {index} with extra text"));
        }
        assert!(ring.bytes() <= 48, "ring bytes {}", ring.bytes());
        assert!(ring.line_count() <= 4);
        assert!(ring.text().len() <= 48);
        assert!(ring.text().contains("record 99") || ring.text().contains("record 9"));
        ring.push(&"x".repeat(1000));
        assert!(ring.bytes() <= 48);
        assert_eq!(
            ring.line_count(),
            1,
            "an oversized line is truncated, not dropped"
        );
        assert_eq!(ring.text().len(), 48);
        ring.clear();
        assert_eq!(ring.bytes(), 0);
        assert_eq!(ring.line_count(), 0);
        assert!(ring.text().is_empty());
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn close_file_logger_for_restart_releases_the_instance_lock() {
        let dir = tempfile::tempdir().unwrap();
        let first = crate::util::single_instance::acquire_log_lock(dir.path()).unwrap();
        super::hold_instance_lock(first).unwrap();
        assert!(
            crate::util::single_instance::acquire_log_lock(dir.path()).is_err(),
            "a second copy must still see the held lock"
        );
        super::close_file_logger_for_restart();
        let second = crate::util::single_instance::acquire_log_lock(dir.path())
            .expect("a restart child can take the lock after the parent releases it");
        drop(second);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn final_restart_log_line_is_appended_after_writer_stop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ra2.log");
        std::fs::write(&path, "existing\n").unwrap();
        let line = super::format_final_log_line(
            Level::Warn,
            "vera20k_app_leaf::app::restart",
            "Could not start VERA20k again: denied",
        );
        super::append_final_log_line(&path, &line).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("existing\n"));
        let last = text.lines().last().unwrap();
        assert!(last.contains(" W "), "{last}");
        assert!(last.contains("vera20k::app::restart]"), "{last}");
        assert!(
            last.ends_with("] Could not start VERA20k again: denied"),
            "{last}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn canonical_log_dir_resolves_a_junction_to_plain_directories() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("real-logs");
        std::fs::create_dir_all(&target).unwrap();
        let link = root.path().join("linked-logs");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
        std::fs::write(target.join("probe.txt"), b"probe").unwrap();
        assert!(
            crate::util::file_system::anchored_regular_file(&link.join("probe.txt")).is_err(),
            "anchored open must reject a junction parent path itself"
        );
        assert!(
            crate::util::file_system::regular_file(&link.join("probe.txt")).is_ok(),
            "mods, replays and settings can be kept behind a junction"
        );
        let canonical = super::canonical_log_dir(&link).unwrap();
        assert!(!canonical.to_string_lossy().starts_with(r"\\?\"));
        let file = crate::util::file_system::anchored_regular_file(&canonical.join("probe.txt"))
            .expect("resolved log directory opens through plain directories");
        assert_eq!(file.metadata().unwrap().len(), 5);
    }
}
