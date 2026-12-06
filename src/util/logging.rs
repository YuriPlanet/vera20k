//! Logging initialization helpers.
//!
//! Binaries route `log` records into a file under `logs/` in the current
//! working directory, or to stderr. Each record is one line,
//! `[2026-10-18T20:44:36Z INFO  module::path] message`, with the time in UTC.
//! The live log stays at `logs/<name>.log`, like Forge's `latest.log`, so
//! readers that follow one path keep working. Each start-up slices the
//! previous run into `logs/<name>-<UTC stamp>.log.gz`; a log that grows past
//! 10 MB is sliced the same way mid-run. Only a bounded number of archives
//! is kept, and the oldest are deleted.
//!
//! `RUST_LOG` filters records as env_logger did: comma-separated directives,
//! each a level (`warn`), a target prefix (`vera20k_core::sim`, all levels) or
//! both (`wgpu_hal=error`); the longest matching prefix wins. A `/text` suffix
//! keeps only messages containing `text`.

use crate::util::time::{SystemTime, UNIX_EPOCH};
use std::backtrace::Backtrace;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use log::{LevelFilter, Log, Metadata, Record};

/// Whether a panic is writing `except.txt`: the panic hook has no receiver
/// and runs on whichever thread panicked, so the claim is a process-wide
/// atomic.
static EXCEPTION_DUMP_ACTIVE: AtomicBool = AtomicBool::new(false);
/// The file [`init_file_logger`] opened, for messages that point the player
/// at it.
static LOG_FILE: OnceLock<PathBuf> = OnceLock::new();
/// Runtime switch controlling whether [`init_file_logger`] writes to disk.
/// Desktop keeps logging on by default; Switch leaves it off until toggled on
/// in Options (or enabled in `VERA.INI` / telemetry builds).
static FILE_LOGGING_ENABLED: AtomicBool = AtomicBool::new(default_file_logging_enabled());

/// Whether file logging starts out on: desktop keeps it on, regular Switch
/// builds leave it off until the player ticks Options' Enable Logging box (or
/// sets `[VERA] EnableLogging=`), and frame-profile builds keep it on.
/// `RetailOptionsProfile::default` and the Options dialog's fresh checkbox
/// values both take their default from here, so a bare profile and a freshly
/// opened dialog agree.
pub const fn default_file_logging_enabled() -> bool {
    !cfg!(target_os = "horizon") || cfg!(feature = "horizon-frame-profile")
}

/// Enable or disable file logging at runtime. Turning it off flushes any
/// buffered log lines immediately so nothing recorded before the switch is lost.
pub fn set_file_logging_enabled(enabled: bool) {
    let was_enabled = FILE_LOGGING_ENABLED.swap(enabled, Ordering::Relaxed);
    if was_enabled && !enabled {
        log::logger().flush();
    }
}

/// Whether file logging is currently enabled.
pub fn file_logging_enabled() -> bool {
    FILE_LOGGING_ENABLED.load(Ordering::Relaxed)
}

/// Read `[VERA] EnableLogging=` from `settings_dir/VERA.INI` before initializing
/// the startup log file so users who turned logging off/on persist that choice
/// from the very first log line.
pub fn sync_file_logging_from_ini(settings_dir: &Path, default: bool) -> bool {
    let ini_path = settings_dir.join("VERA.INI");
    let enabled = fs::read_to_string(ini_path)
        .map_or(default, |text| parse_vera_enable_logging(&text, default));
    set_file_logging_enabled(enabled);
    enabled
}

fn parse_vera_enable_logging(text: &str, default: bool) -> bool {
    let mut in_vera = false;
    let mut result = default;
    for raw_line in text.lines() {
        let line = raw_line.split(';').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_vera = section.trim().eq_ignore_ascii_case("VERA");
            continue;
        }
        if !in_vera {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("EnableLogging") {
            let trimmed = value.trim();
            if trimmed.eq_ignore_ascii_case("yes")
                || trimmed.eq_ignore_ascii_case("true")
                || trimmed == "1"
                || trimmed.eq_ignore_ascii_case("on")
            {
                result = true;
            } else if trimmed.eq_ignore_ascii_case("no")
                || trimmed.eq_ignore_ascii_case("false")
                || trimmed == "0"
                || trimmed.eq_ignore_ascii_case("off")
            {
                result = false;
            }
        }
    }
    result
}

/// Buffered bytes before a log line reaches the SD card. 32 KiB is a few
/// hundred lines, which keeps card writes rare without hiding much of the tail
/// if the process is killed without running its exit path.
const LOG_BUFFER_BYTES: usize = 32 * 1024;

#[cfg(feature = "telemetry")]
#[path = "logging_telemetry.rs"]
mod telemetry;
#[cfg(feature = "telemetry")]
pub use telemetry::{enable_telemetry_capture, ring};

/// Install a logger that appends to `logs/<name>.log`.
///
/// Honors `RUST_LOG` and defaults to `info` when the variable is unset.
/// Returns the resolved log file path on success.
pub fn init_file_logger(name: &str) -> io::Result<PathBuf> {
    // A platform that hands the engine a data directory (Android) keeps its
    // logs there; desktop launches keep the working-directory convention.
    let mut log_dir = match crate::util::platform_dir::get() {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir()?,
    };
    log_dir.push("logs");

    // `ra2.log` is the live file, like Forge's `latest.log`: every reader in
    // the game, the docs and the tooling follows this one path. Slice the
    // previous run aside before opening a fresh one so the name is stable.
    // Switch leaves file logging off until Options enables it, and then no
    // path is touched at all until the first line is written.
    let log_path = log_dir.join(format!("{name}.log"));
    let file = if file_logging_enabled() {
        if let Some(parent) = log_path.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Err(error) = archive_live_log(&log_path, name, SystemTime::now()) {
            eprintln!("Could not archive the previous log: {error}");
        }
        prune_old_logs(&log_dir, name, KEPT_LOG_RUNS);
        RollingFile::open(log_path.clone(), name.to_owned(), LOG_ROLL_OVER_BYTES)?
    } else {
        RollingFile::deferred(log_path.clone(), name.to_owned(), LOG_ROLL_OVER_BYTES)
    };

    // Suppress wgpu_hal's per-frame "Suboptimal present" warnings which
    // flood the log (~100K+ lines per session on AMD Vulkan).
    install(
        "info,wgpu_hal=error",
        Destination::File {
            file: Mutex::new(file),
            gate: &FILE_LOGGING_ENABLED,
        },
    )
    .map_err(|error| io::Error::other(error.to_string()))?;

    let _ = LOG_FILE.set(log_path.clone());
    Ok(log_path)
}

/// A live log past this size is sliced aside and a fresh `<name>.log` starts.
const LOG_ROLL_OVER_BYTES: u64 = 10 * 1024 * 1024;
/// At most this many gzipped slices stay in `logs/`.
const KEPT_LOG_RUNS: usize = 20;

/// Slice the live `<name>.log` into `<name>-<UTC stamp>.log.gz`, the Forge
/// `latest.log` rotation. A missing or empty log is left alone; a name
/// collision adds `-n`. The clock is passed in so each slice carries the time
/// it was closed, and a test can pin it.
fn archive_live_log(path: &Path, name: &str, now: SystemTime) -> io::Result<Option<PathBuf>> {
    match fs::metadata(path) {
        Ok(meta) if meta.len() > 0 => {}
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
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
        if archived.exists() {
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
fn is_log_archive(file: &str, name: &str) -> bool {
    let prefix = format!("{name}-");
    if !file.starts_with(&prefix) {
        return false;
    }
    file.strip_suffix(".gz").unwrap_or(file).ends_with(".log")
}

/// Delete the oldest slices past `keep`; the live `<name>.log` is never a
/// candidate. Dated names sort in run order without relying on filesystem
/// timestamps.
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
    runs.sort_by_key(|path| path.file_name().map(|name| name.to_owned()));
    for path in &runs[..runs.len() - keep] {
        if let Err(error) = fs::remove_file(path) {
            eprintln!("Could not remove old log {}: {error}", path.display());
        }
    }
}

/// The live `<name>.log`, sliced to a gz archive once a write passes `limit`.
struct RollingFile {
    /// `None` until the first line is written (deferred), and while the live
    /// log is being sliced aside. Buffered so SD-card writes stay rare.
    file: Option<BufWriter<File>>,
    path: PathBuf,
    name: String,
    len: u64,
    limit: u64,
    /// The clock used to stamp a slice; injectable so a test can pin the name.
    clock: fn() -> SystemTime,
}

impl RollingFile {
    fn open(path: PathBuf, name: String, limit: u64) -> io::Result<Self> {
        Self::open_with_clock(path, name, limit, SystemTime::now)
    }

    /// A log that creates no file and writes nothing until the first line.
    /// Switch keeps file logging off by default, so a disabled session must
    /// not even make the directory.
    fn deferred(path: PathBuf, name: String, limit: u64) -> Self {
        Self::deferred_with_clock(path, name, limit, SystemTime::now)
    }

    fn deferred_with_clock(
        path: PathBuf,
        name: String,
        limit: u64,
        clock: fn() -> SystemTime,
    ) -> Self {
        Self {
            file: None,
            path,
            name,
            len: 0,
            limit,
            clock,
        }
    }

    fn open_with_clock(
        path: PathBuf,
        name: String,
        limit: u64,
        clock: fn() -> SystemTime,
    ) -> io::Result<Self> {
        let mut rolling = Self::deferred_with_clock(path, name, limit, clock);
        rolling.ensure_open()?;
        Ok(rolling)
    }

    fn ensure_open(&mut self) -> io::Result<&mut BufWriter<File>> {
        if self.file.is_none() {
            if let Some(parent) = self.path.parent() {
                fs::create_dir_all(parent)?;
            }
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)?;
            self.len = file.metadata().map_or(0, |meta| meta.len());
            self.file = Some(BufWriter::with_capacity(LOG_BUFFER_BYTES, file));
        }
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("log file unavailable"))
    }

    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        self.ensure_open()?.write_all(line)?;
        self.len += line.len() as u64;
        if self.len <= self.limit {
            return Ok(());
        }
        // Publish the buffered tail before the slice, then close: Windows
        // refuses to rename a file still held open.
        let _ = self.flush();
        self.file = None;
        if let Err(error) = archive_live_log(&self.path, &self.name, (self.clock)()) {
            eprintln!("Could not slice the live log: {error}");
        }
        // Reopen in append mode: a failed slice leaves the old bytes in place
        // and they must not be lost; a successful one leaves a fresh file.
        // The count restarts either way, so a refused rename is retried after
        // another `limit` bytes, not on every line.
        self.len = 0;
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok()
            .map(|file| BufWriter::with_capacity(LOG_BUFFER_BYTES, file));
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = &mut self.file {
            file.flush()?;
        }
        Ok(())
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
    log::set_logger(Box::leak(Box::new(Logger {
        filter,
        destination,
    })))?;
    log::set_max_level(max_level);
    Ok(())
}

enum Destination {
    Stderr,
    /// Locked because the `log` crate's logger is one process-wide `Sync`
    /// value that every thread writes through `&self`.
    File {
        file: Mutex<RollingFile>,
        gate: &'static AtomicBool,
    },
}

struct Logger {
    filter: Filter,
    destination: Destination,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        if let Destination::File { gate, .. } = &self.destination
            && !gate.load(Ordering::Relaxed)
        {
            return false;
        }
        metadata.level() <= self.filter.level_for(metadata.target())
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let message = record.args().to_string();
        if let Some(text) = &self.filter.message_contains
            && !message.contains(text.as_str())
        {
            return;
        }
        #[cfg(feature = "telemetry")]
        telemetry::record(record.level(), record.target(), &message);
        let line = format!(
            "[{} {:<5} {}] {message}\n",
            utc_timestamp(SystemTime::now()),
            record.level(),
            record.target()
        );
        // A failed log write has nowhere to be reported.
        let flush_now = record.level() <= log::Level::Warn;
        let _ = match &self.destination {
            Destination::Stderr => io::stderr().lock().write_all(line.as_bytes()),
            Destination::File { file, .. } => match file.lock() {
                Ok(mut file) => file.write_line(line.as_bytes()).and_then(|()| {
                    if flush_now {
                        file.flush()?;
                    }
                    Ok(())
                }),
                Err(_) => Ok(()),
            },
        };
    }

    fn flush(&self) {
        let _ = match &self.destination {
            Destination::Stderr => io::stderr().flush(),
            Destination::File { file, .. } => file.lock().map_or(Ok(()), |mut file| file.flush()),
        };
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
fn utc_timestamp(time: SystemTime) -> String {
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

/// Register a panic hook that writes the panic info and backtrace to the log
/// file when one is available. Each outermost panic creates or replaces
/// retail's `except.txt` report in the current working directory; recursive
/// hook entry is suppressed. The default stderr hook is preserved so terminal
/// users still see output. `notify` runs last, once all of that is written,
/// so a player without a terminal can be told; it must not panic.
pub fn install_panic_hook(
    log_path: Option<&Path>,
    notify: Option<fn(&std::panic::PanicHookInfo<'_>)>,
) {
    let prev_hook = std::panic::take_hook();
    let log_path = log_path.map(Path::to_owned);

    std::panic::set_hook(Box::new(move |info| {
        let Some(_guard) = claim_exception_dump(&EXCEPTION_DUMP_ACTIVE) else {
            prev_hook(info);
            return;
        };

        // Capture while the panic stack is still live.
        let backtrace = Backtrace::force_capture();
        // Publish the buffered tail before opening the same file for the dump,
        // so the last lines before the panic are not overwritten or reordered.
        log::logger().flush();

        if let Some(log_path) = &log_path
            && let Ok(mut file) = OpenOptions::new().append(true).open(log_path)
        {
            let _ = writeln!(file, "\n========== PANIC ==========");
            let _ = writeln!(file, "{info}");
            let _ = writeln!(file, "\n{backtrace}");
            let _ = writeln!(file, "===========================");
            let _ = file.flush();
        }

        let _ = write_exception_dump(info, &backtrace);

        // Preserve default stderr output for terminal users.
        prev_hook(info);

        if let Some(notify) = notify {
            notify(info);
        }
    }));
}

struct ExceptionDumpGuard<'a> {
    active: &'a AtomicBool,
}

impl Drop for ExceptionDumpGuard<'_> {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

#[inline]
fn claim_exception_dump(active: &AtomicBool) -> Option<ExceptionDumpGuard<'_>> {
    active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .ok()
        .map(|_| ExceptionDumpGuard { active })
}

fn write_exception_dump(
    info: &std::panic::PanicHookInfo<'_>,
    backtrace: &Backtrace,
) -> io::Result<()> {
    let report = normalize_crlf(&format!(
        "{info}\nInternal Version {}\n\n{backtrace}\n",
        crate::util::version::retail_internal_version()
    ));

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0).attributes(0x80);
    }

    let mut file = options.open("except.txt")?;
    file.write_all(report.as_bytes())?;
    file.flush()
}

fn normalize_crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

#[cfg(all(test, tests_util))]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use log::LevelFilter;

    use super::{
        Filter, RollingFile, archive_live_log, claim_exception_dump, prune_old_logs, utc_timestamp,
    };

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
    fn a_full_live_log_is_sliced_and_writing_continues_in_a_fresh_one() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("vera20k-log-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        let mut file =
            RollingFile::open_with_clock(live.clone(), "ra2".to_owned(), 8, pinned_time).unwrap();
        file.write_line(b"12345678").unwrap();
        file.flush().unwrap();
        assert_eq!(std::fs::read(&live).unwrap(), b"12345678");

        // The line that crossed the limit belongs to the archived slice; the
        // fresh live log starts with the following line.
        file.write_line(b"9").unwrap();
        let archive = dir.join("ra2-20261018T202436Z.log.gz");
        assert!(archive.exists());
        file.flush().unwrap();
        assert!(std::fs::read(&live).unwrap().is_empty());
        file.write_line(b"next").unwrap();
        file.flush().unwrap();
        assert_eq!(std::fs::read(&live).unwrap(), b"next");

        let mut decoder = flate2::read::GzDecoder::new(std::fs::File::open(&archive).unwrap());
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, b"123456789");
        std::fs::remove_dir_all(dir).unwrap();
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
    fn file_logger_buffers_info_and_flushes_warnings() {
        use std::sync::Mutex;

        use log::{Log, Record};

        let path = std::env::temp_dir().join(format!(
            "vera20k-logging-{}-{:?}.log",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        static ENABLED: AtomicBool = AtomicBool::new(true);
        let file = RollingFile::open(path.clone(), "ra2".to_owned(), super::LOG_ROLL_OVER_BYTES)
            .expect("create log file");
        let logger = super::Logger {
            filter: Filter::parse("info"),
            destination: super::Destination::File {
                file: Mutex::new(file),
                gate: &ENABLED,
            },
        };
        // `format_args!` with only literal interpolations is 'static, so the
        // record can borrow it directly.
        let info = Record::builder()
            .args(format_args!("buffered"))
            .level(log::Level::Info)
            .target("test")
            .build();
        let warn = Record::builder()
            .args(format_args!("published"))
            .level(log::Level::Warn)
            .target("test")
            .build();

        Log::log(&logger, &info);
        assert_eq!(
            std::fs::read_to_string(&path).expect("read log"),
            "",
            "an info line stays in the buffer"
        );
        Log::flush(&logger);
        assert!(
            std::fs::read_to_string(&path)
                .expect("read log")
                .contains("buffered")
        );

        Log::log(&logger, &warn);
        assert!(
            std::fs::read_to_string(&path)
                .expect("read log")
                .contains("published"),
            "a warning reaches the card before the process can die"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn deferred_file_logger_creates_no_file_until_enabled() {
        use std::sync::Mutex;

        use log::{Log, Record};

        static ENABLED: AtomicBool = AtomicBool::new(false);
        let dir = std::env::temp_dir().join(format!(
            "vera20k-deferred-log-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("logs").join("client.log");
        let logger = super::Logger {
            filter: Filter::parse("info"),
            destination: super::Destination::File {
                file: Mutex::new(RollingFile::deferred(
                    path.clone(),
                    "client".to_owned(),
                    super::LOG_ROLL_OVER_BYTES,
                )),
                gate: &ENABLED,
            },
        };

        let first = Record::builder()
            .args(format_args!("ignored while off"))
            .level(log::Level::Warn)
            .target("test")
            .build();
        Log::log(&logger, &first);
        assert!(
            !path.exists(),
            "disabled file logging must not create or write log files"
        );

        ENABLED.store(true, Ordering::Relaxed);
        let second = Record::builder()
            .args(format_args!("written once enabled"))
            .level(log::Level::Warn)
            .target("test")
            .build();
        Log::log(&logger, &second);
        let text = std::fs::read_to_string(&path).expect("log file created when enabled");
        assert!(!text.contains("ignored while off"));
        assert!(text.contains("written once enabled"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vera_ini_enable_logging_parser_reads_section_only() {
        let ini = "[Options]\nEnableLogging=no\n[VERA]\nEnableLogging = yes ; user override\n";
        assert!(super::parse_vera_enable_logging(ini, false));
        let off = "[VERA]\nEnableLogging=no\n[Other]\nEnableLogging=yes\n";
        assert!(!super::parse_vera_enable_logging(off, true));
        assert!(!super::parse_vera_enable_logging("[VERA]\nZoom=150\n", false));
    }
}
