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
use std::cell::Cell;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use log::{LevelFilter, Log, Metadata, Record};

/// Panics currently inside the hook; independent of the thread-local recursion
/// guard so one stuck panic cannot disable the 5-second flush timeout for
/// another thread's panic.
static PANIC_ACTIVE_COUNT: AtomicUsize = AtomicUsize::new(0);
/// Only the first panic writes the retail-compatible root `except.txt`.
static FIRST_PANIC_CLAIMED: AtomicBool = AtomicBool::new(false);
/// Held for the lifetime of the process once the main game takes `ra2.lock`.
static LOG_INSTANCE_LOCK: OnceLock<crate::util::single_instance::LogLock> = OnceLock::new();
/// The file [`init_file_logger`] opened, for messages that point the player
/// at it.
static LOG_FILE: OnceLock<PathBuf> = OnceLock::new();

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
pub fn init_file_logger(name: &str, take_instance_lock: bool) -> io::Result<PathBuf> {
    // A platform that hands the engine a data directory (Android) keeps its
    // logs there; desktop launches keep the working-directory convention.
    let mut log_dir = match crate::util::platform_dir::get() {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir()?,
    };
    log_dir.push("logs");
    fs::create_dir_all(&log_dir)?;

    if take_instance_lock {
        let lock = crate::util::single_instance::acquire_log_lock(&log_dir)?;
        if LOG_INSTANCE_LOCK.set(lock).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "VERA20k is already running",
            ));
        }
    }

    let log_path = log_dir.join(format!("{name}.log"));
    // Read the previous session and create this run's crash directory before
    // the live log is rotated so a crash during startup still has an owner.
    let start = crate::util::crash::begin_run(&log_dir, name, &log_path, SystemTime::now());

    // `ra2.log` is the live file, like Forge's `latest.log`: every reader in
    // the game, the docs and the tooling follows this one path. Slice the
    // previous run aside before opening a fresh one so the name is stable.
    if let Err(error) = archive_live_log(&log_path, name, SystemTime::now()) {
        eprintln!("Could not archive the previous log: {error}");
    }
    prune_old_logs(&log_dir, name, KEPT_LOG_RUNS);

    let file = RollingFile::open(log_path.clone(), name.to_owned(), LOG_ROLL_OVER_BYTES)?;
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
    let writer = LineWriter::spawn_with_tail(file, tail)?;

    // Suppress wgpu_hal's per-frame "Suboptimal present" warnings which
    // flood the log (~100K+ lines per session on AMD Vulkan).
    install("info,wgpu_hal=error", Destination::File(writer))
        .map_err(|error| io::Error::other(error.to_string()))?;

    let _ = LOG_FILE.set(log_path.clone());
    for warning in crate::util::crash::take_startup_warnings() {
        log::warn!(target: "crash", "{warning}");
    }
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
    /// None while the old log is being closed and compressed.
    file: Option<File>,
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

    fn open_with_clock(
        path: PathBuf,
        name: String,
        limit: u64,
        clock: fn() -> SystemTime,
    ) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let len = file.metadata().map_or(0, |meta| meta.len());
        Ok(Self {
            file: Some(file),
            path,
            name,
            len,
            limit,
            clock,
        })
    }

    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.write_all(line)?;
            self.len += line.len() as u64;
            if self.len <= self.limit {
                return Ok(());
            }
        }
        // Close first: Windows refuses to rename a file still held open.
        self.file = None;
        if let Err(error) = archive_live_log(&self.path, &self.name, (self.clock)()) {
            let _ = writeln!(io::stderr(), "Could not slice the live log: {error}");
        }
        // Reopen in append mode: a failed slice leaves the old bytes in place
        // and they must not be lost; a successful one leaves a fresh file.
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok();
        self.len = 0;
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
    log::set_max_level(max_level);
    Ok(())
}

/// How long the panic hook waits for queued log records to drain so a stalled
/// disk or file scanner cannot hang crash reporting indefinitely.
const PANIC_FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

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
    File(LineWriter),
}

/// One record for the writer thread.
enum LineMsg {
    Line(String),
    /// Everything sent before this has been written and flushed.
    Flush(mpsc::SyncSender<()>),
    /// Close the file and exit the writer thread.
    Stop(mpsc::SyncSender<()>),
}

/// Writes the file log on its own thread, so `log!` never waits for the disk.
struct LineWriter {
    tx: mpsc::Sender<LineMsg>,
}

impl LineWriter {
    #[cfg(test)]
    fn spawn(file: RollingFile) -> io::Result<Self> {
        Self::spawn_with_tail(file, None)
    }

    fn spawn_with_tail(
        mut file: RollingFile,
        mut tail: Option<crate::util::crash::TailMirror>,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel::<LineMsg>();
        std::thread::Builder::new()
            .name("log-writer".to_owned())
            .spawn(move || {
                IN_LOG_WRITER.set(true);
                while let Ok(message) = rx.recv() {
                    match message {
                        LineMsg::Line(line) => {
                            let bytes = line.as_bytes();
                            let _ = file.write_line(bytes);
                            if let Some(tail) = tail.as_mut() {
                                tail.write_line(bytes);
                            }
                            crate::util::observability::bump_log_writer();
                        }
                        LineMsg::Flush(written) => {
                            let _ = file.flush();
                            if let Some(tail) = tail.as_mut() {
                                let _ = tail.flush();
                            }
                            let _ = written.send(());
                        }
                        LineMsg::Stop(stopped) => {
                            let _ = file.flush();
                            if let Some(tail) = tail.as_mut() {
                                let _ = tail.flush();
                            }
                            drop(tail);
                            drop(file);
                            drop(rx);
                            let _ = stopped.send(());
                            return;
                        }
                    }
                }
            })?;
        Ok(Self { tx })
    }

    /// An unbounded channel never blocks; a closed one drops the line.
    fn send(&self, line: String) {
        let _ = self.tx.send(LineMsg::Line(line));
    }

    fn flush(&self) {
        if IN_LOG_WRITER.get() {
            return;
        }
        let (written, wait) = mpsc::sync_channel(1);
        if self.tx.send(LineMsg::Flush(written)).is_ok() {
            if PANIC_ACTIVE_COUNT.load(Ordering::Acquire) > 0 {
                let _ = wait.recv_timeout(PANIC_FLUSH_TIMEOUT);
            } else {
                let _ = wait.recv();
            }
        }
    }

    fn stop(&self) {
        if IN_LOG_WRITER.get() {
            return;
        }
        let (stopped, wait) = mpsc::sync_channel(1);
        if self.tx.send(LineMsg::Stop(stopped)).is_ok() {
            let _ = wait.recv();
        }
    }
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
        metadata.level() <= self.filter.level_for(&canonical_target(metadata.target()))
    }

    fn log(&self, record: &Record<'_>) {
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
        let line = format!(
            "[{} {:<5} {target}] {message}\n",
            utc_timestamp(SystemTime::now()),
            record.level(),
        );
        // A failed log write has nowhere to be reported.
        let _ = match &self.destination {
            Destination::Stderr => io::stderr().lock().write_all(line.as_bytes()),
            Destination::File(writer) => {
                writer.send(line);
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
/// panics on different threads write independent files. The default stderr
/// hook is preserved so terminal users still see output. `notify` runs last,
/// once all of that is written, so a player without a terminal can be told;
/// it must not panic.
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
            && let Ok(mut file) = OpenOptions::new().append(true).open(log_path)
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
            let _ = write_exception_dump_text(&report);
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

fn write_exception_dump_text(report: &str) -> io::Result<()> {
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
    use std::sync::atomic::AtomicBool;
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

        writer.send("12345678".to_owned());
        writer.flush();
        assert_eq!(std::fs::read(&live).unwrap(), b"12345678");

        writer.send("9".to_owned());
        writer.send("next".to_owned());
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
        writer.send("after-stop".to_owned());
        writer.flush();
        assert_eq!(std::fs::read(&live).unwrap(), b"next");

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn line_writer_flush_does_not_deadlock_on_the_writer_thread() {
        use super::{IN_LOG_WRITER, LineWriter};
        use std::sync::mpsc::{self, TryRecvError};

        struct ResetWriterFlag;
        impl Drop for ResetWriterFlag {
            fn drop(&mut self) {
                IN_LOG_WRITER.set(false);
            }
        }

        let (tx, rx) = mpsc::channel();
        let writer = LineWriter { tx };
        let _reset = ResetWriterFlag;
        IN_LOG_WRITER.set(true);

        // With `rx` still alive and never drained, a self-flush would block
        // forever if it waited on the channel.
        writer.flush();
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    }
}
