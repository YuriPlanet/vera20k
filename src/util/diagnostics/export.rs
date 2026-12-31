//! `--export-diagnostics`: builds a local, redacted diagnostics `.zip` package
//! from what the game already wrote under `logs/`. Nothing is uploaded and the
//! command prints exactly one JSON line to stdout on success.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use flate2::read::GzDecoder;

use super::mode;

const ARCHIVE_LIMIT: usize = 5;
const CRASH_RUN_LIMIT: usize = 3;
/// Helper and capture crashes get their own small budget so recent map
/// previews cannot push the main game's crash evidence out of the package.
const AUX_CRASH_RUN_LIMIT: usize = 2;
/// External `--export-diagnostics` runs have no in-process logger, so it also
/// finds the most recently written capture and helper log streams from the
/// logs folder.
const CAPTURE_STREAM_LIMIT: usize = 4;
const HELPER_STREAM_LIMIT: usize = 4;
const MAX_TEXT_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// Per-file replay cap; larger replays are omitted and listed in README.txt so
/// one large recording cannot consume the package budget.
const MAX_REPLAY_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DUMP_FILE_BYTES: u64 = crate::util::crash::MAX_MINIDUMP_BYTES;
/// Do not spend an unbounded amount of CPU expanding a user-controlled gzip
/// archive just to retain its final 8 MiB tail.
const MAX_GZIP_COMPRESSED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_GZIP_DECODED_BYTES: usize = 64 * 1024 * 1024;
const TEXT_TRUNCATION_MARKER: &[u8] = b"\n[diagnostics text truncated]\n";
const LOG_HEAD_TRUNCATION_MARKER: &[u8] = b"[diagnostics log head truncated]\n";
const MAX_ENV_VALUE_CHARS: usize = 240;
/// Total payload budget for one diagnostics package. Text metadata is written
/// after the payload and gets a small reserve so the package stays under the
/// advertised cap even when every collected file would otherwise fit exactly.
const MAX_PACKAGE_BYTES: u64 = 256 * 1024 * 1024;
const PACKAGE_METADATA_RESERVE: u64 = 128 * 1024;
const MAX_OMITTED_ENTRIES: usize = 64;
const LOG_STREAMS: [&str; 2] = ["ra2", "map-picture"];

/// What the CLI returns on success; printed as one JSON line.
/// `exported_to` is the absolute path of the `.zip` archive, `files` lists the
/// packaged entries in archive order, and `size_bytes` is the archive size.
#[derive(Debug, Clone)]
pub struct ExportReport {
    pub exported_to: PathBuf,
    pub files: Vec<String>,
    pub size_bytes: u64,
}

/// Optional contents for a diagnostics package. Replay files are opt-in for
/// command-line exports; binary dumps can be omitted for a text-only package.
#[derive(Clone, Copy, Debug)]
pub struct ExportOptions {
    pub include_replay: bool,
    pub include_dumps: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            include_replay: false,
            include_dumps: true,
        }
    }
}

impl ExportOptions {
    /// A crash or hang dialog export is an explicit local action; include a
    /// referenced replay when one exists so the package can reproduce it.
    pub fn dialog() -> Self {
        Self {
            include_replay: true,
            include_dumps: true,
        }
    }
}

/// Entry point used by `main` before the worker pool or logger starts.
/// Returns `None` when `--export-diagnostics` was not requested.
pub fn try_export_cli(args: &[OsString]) -> Option<i32> {
    if !args.iter().any(|arg| arg == "--export-diagnostics") {
        return None;
    }
    let parsed = match parse_export_args(args) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            eprintln!(
                "usage: vera20k --export-diagnostics [ARCHIVE] [--quiet] [--include-replay] [--no-dumps]"
            );
            return Some(2);
        }
    };
    let log_dir = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("logs");
    let log_dir = crate::util::logging::canonical_log_dir(&log_dir).unwrap_or(log_dir);
    let options = ExportOptions {
        include_replay: parsed.include_replay,
        include_dumps: !parsed.no_dumps,
    };
    match export_diagnostics(&log_dir, parsed.destination.as_deref(), options) {
        Ok(report) => {
            let json = export_report_json(&report);
            println!("{json}");
            if !parsed.quiet {
                eprintln!(
                    "Exported {} files ({} bytes) to {}",
                    report.files.len(),
                    report.size_bytes,
                    report.exported_to.display()
                );
            }
            Some(0)
        }
        Err(error) => {
            eprintln!("error: could not export diagnostics: {error}");
            Some(1)
        }
    }
}

#[derive(Debug)]
struct ExportArgs {
    destination: Option<PathBuf>,
    quiet: bool,
    include_replay: bool,
    no_dumps: bool,
}

fn parse_export_args(args: &[OsString]) -> Result<ExportArgs, String> {
    let mut parsed = ExportArgs {
        destination: None,
        quiet: false,
        include_replay: false,
        no_dumps: false,
    };
    let mut saw_export = false;
    for raw in args {
        if raw == "--export-diagnostics" {
            if saw_export {
                return Err("--export-diagnostics was given more than once".to_owned());
            }
            saw_export = true;
        } else if raw == "--quiet" {
            parsed.quiet = true;
        } else if raw == "--include-replay" {
            parsed.include_replay = true;
        } else if raw == "--no-dumps" {
            parsed.no_dumps = true;
        } else {
            let lossy = raw.to_string_lossy();
            if lossy.starts_with('-') {
                return Err(format!(
                    "unexpected option for --export-diagnostics: {lossy}"
                ));
            }
            if parsed.destination.is_some() {
                return Err("only one output archive may be given".to_owned());
            }
            // Keep the original OsString: a non-UTF-8 archive name is still
            // a valid path on Unix and on Windows (unpaired surrogates).
            parsed.destination = Some(PathBuf::from(raw));
        }
    }
    if !saw_export {
        return Err("--export-diagnostics was not given".to_owned());
    }
    Ok(parsed)
}

fn export_report_json(report: &ExportReport) -> String {
    serde_json::json!({
        "exported_to": report.exported_to,
        "files": report.files,
        "size_bytes": report.size_bytes,
    })
    .to_string()
}

pub fn export_diagnostics(
    log_dir: &Path,
    destination: Option<&Path>,
    options: ExportOptions,
) -> Result<ExportReport, String> {
    if !log_dir.is_dir() {
        return Err(format!(
            "log directory does not exist: {}",
            log_dir.display()
        ));
    }
    if !is_non_symlink_dir(log_dir) {
        return Err(format!(
            "log directory must not be a symbolic link: {}",
            log_dir.display()
        ));
    }
    let destination = std::path::absolute(archive_destination(log_dir, destination))
        .map_err(|error| format!("could not resolve output archive: {error}"))?;
    let parent = destination.parent().ok_or_else(|| {
        format!(
            "output archive has no parent directory: {}",
            destination.display()
        )
    })?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    let staging = tempfile::Builder::new()
        .prefix(".vera20k-diagnostics-")
        .tempdir_in(parent)
        .map_err(|error| {
            format!(
                "could not create staging directory in {}: {error}",
                parent.display()
            )
        })?;
    let files = export_diagnostics_directory(log_dir, staging.path(), options)?;
    let size_bytes = write_zip_archive_atomic(staging.path(), &destination, &files)?;
    Ok(ExportReport {
        exported_to: destination,
        files,
        size_bytes,
    })
}

fn export_diagnostics_directory(
    log_dir: &Path,
    destination: &Path,
    options: ExportOptions,
) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(destination)
        .map_err(|error| format!("could not create {}: {error}", destination.display()))?;

    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let mut writer = PackageWriter {
        root: destination.to_path_buf(),
        home,
        files: BTreeMap::new(),
        bytes: 0,
        limit: MAX_PACKAGE_BYTES - PACKAGE_METADATA_RESERVE,
        omitted: Vec::new(),
        omitted_count: 0,
    };

    collect_logs(log_dir, crate::util::logging::log_file(), &mut writer)?;
    collect_sessions(log_dir, &mut writer)?;
    collect_crashes(log_dir, &mut writer, options)?;
    if options.include_replay {
        collect_replays(log_dir, &mut writer)?;
    }
    writer.write_text("environment.txt", &environment_summary())?;
    writer.write_text("settings-summary.txt", &settings_summary(log_dir))?;
    let readme = package_readme(
        options.include_replay,
        options.include_dumps,
        &writer.omitted,
        writer.omitted_count,
        MAX_PACKAGE_BYTES / (1024 * 1024),
    );
    writer.write_text("README.txt", &readme)?;

    Ok(writer.files.keys().cloned().collect())
}

/// Write the ZIP beside the destination and only replace the destination
/// after the archive finished successfully. A failed export must never remove
/// or truncate a previous diagnostics archive the player already has.
fn write_zip_archive_atomic(root: &Path, archive: &Path, files: &[String]) -> Result<u64, String> {
    let parent = archive.parent().ok_or_else(|| {
        format!(
            "output archive has no parent directory: {}",
            archive.display()
        )
    })?;
    let temp_path = tempfile::Builder::new()
        .prefix(".vera20k-diagnostics-archive-")
        .suffix(".tmp")
        .tempfile_in(parent)
        .map_err(|error| {
            format!(
                "could not create temporary archive in {}: {error}",
                parent.display()
            )
        })?
        .into_temp_path();
    let size_bytes = write_zip_archive(root, &temp_path, files)?;
    temp_path.persist(archive).map_err(|error| {
        format!(
            "could not replace diagnostics archive {}: {error}",
            archive.display()
        )
    })?;
    Ok(size_bytes)
}

fn write_zip_archive(root: &Path, archive: &Path, files: &[String]) -> Result<u64, String> {
    let file = crate::util::file_system::open_regular_write(archive, false, true)
        .map_err(|error| format!("could not securely create {}: {error}", archive.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for relative in files {
        let source = root.join(relative);
        zip.start_file(relative.as_str(), options)
            .map_err(|error| {
                format!("could not add {relative} to {}: {error}", archive.display())
            })?;
        let mut input = crate::util::file_system::anchored_regular_file(&source)
            .map_err(|error| format!("could not read {}: {error}", source.display()))?;
        std::io::copy(&mut input, &mut zip)
            .map_err(|error| format!("could not write {}: {error}", archive.display()))?;
    }
    zip.finish()
        .map_err(|error| format!("could not finish {}: {error}", archive.display()))?;
    std::fs::metadata(archive)
        .map(|meta| meta.len())
        .map_err(|error| format!("could not read {}: {error}", archive.display()))
}

pub fn export_runtime_diagnostics() -> Result<ExportReport, String> {
    export_runtime_diagnostics_with(ExportOptions::default())
}

pub fn export_runtime_diagnostics_for_dialog() -> Result<ExportReport, String> {
    export_runtime_diagnostics_with(ExportOptions::dialog())
}

fn export_runtime_diagnostics_with(options: ExportOptions) -> Result<ExportReport, String> {
    let log_dir = crate::util::logging::log_file()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .or_else(|| std::env::current_dir().ok().map(|dir| dir.join("logs")))
        .ok_or_else(|| "could not determine the logs directory".to_owned())?;
    export_diagnostics(&log_dir, None, options)
}

fn default_archive_name() -> String {
    let timestamp = crate::util::logging::utc_timestamp(SystemTime::now());
    let compact: String = timestamp
        .chars()
        .filter(|ch| *ch != '-' && *ch != ':')
        .collect();
    format!("diagnostics-{compact}.zip")
}

fn archive_destination(log_dir: &Path, destination: Option<&Path>) -> PathBuf {
    let Some(path) = destination else {
        return log_dir.join(default_archive_name());
    };
    if path.is_dir() {
        return path.join(default_archive_name());
    }
    let has_zip_extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"));
    if has_zip_extension {
        return path.to_path_buf();
    }
    let mut name = path.as_os_str().to_os_string();
    name.push(".zip");
    PathBuf::from(name)
}

struct PackageWriter {
    root: PathBuf,
    home: Option<PathBuf>,
    files: BTreeMap<String, u64>,
    bytes: u64,
    /// Payload budget, leaving [`PACKAGE_METADATA_RESERVE`] for metadata files.
    limit: u64,
    omitted: Vec<(String, u64)>,
    omitted_count: usize,
}

/// Read through the project's no-follow regular-file helper and cap the bytes
/// read from the already-open handle. The metadata check and the read therefore
/// cannot be separated by a symlink/reparse-point replacement. `truncated` also
/// covers a file that grows after its initial metadata observation.
fn read_file_bounded(file: File, max_bytes: u64) -> Result<(Vec<u8>, bool), String> {
    let max = usize::try_from(max_bytes).map_err(|_| "file cap does not fit usize".to_owned())?;
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("could not read regular file: {error}"))?;
    let truncated = bytes.len() > max;
    if truncated {
        bytes.truncate(max);
    }
    Ok((bytes, truncated))
}

fn read_regular_file_bounded(path: &Path, max_bytes: u64) -> Result<(Vec<u8>, bool), String> {
    let file = crate::util::file_system::anchored_regular_file(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    read_file_bounded(file, max_bytes)
}

fn append_tail_truncation_marker(bytes: &mut Vec<u8>) {
    if bytes.len() >= TEXT_TRUNCATION_MARKER.len() {
        let keep = bytes.len() - TEXT_TRUNCATION_MARKER.len();
        bytes.truncate(keep);
        bytes.extend_from_slice(TEXT_TRUNCATION_MARKER);
    }
}

/// Read a live text log without dropping the newest lines. Files above the cap
/// keep their newest tail on a line boundary and get a head-truncation marker;
/// files that grow past the cap during the read fall back to the bounded head.
fn read_log_text(mut file: File, _size: u64, max_bytes: u64) -> Result<(Vec<u8>, bool), String> {
    // Use the already-open handle as the source of truth.  A live logger may
    // append between metadata() and this call; seeking End keeps the tail
    // aligned to the newest bytes instead of an earlier directory-entry size.
    let size = file
        .seek(SeekFrom::End(0))
        .map_err(|error| format!("could not seek live log end: {error}"))?;
    if size <= max_bytes {
        file.seek(SeekFrom::Start(0))
            .map_err(|error| format!("could not rewind live log: {error}"))?;
        let (mut bytes, truncated) = read_file_bounded(file, max_bytes)?;
        if truncated {
            append_tail_truncation_marker(&mut bytes);
        }
        return Ok((bytes, truncated));
    }
    let marker_len = LOG_HEAD_TRUNCATION_MARKER.len() as u64;
    let tail_budget = max_bytes.saturating_sub(marker_len);
    let tail_budget =
        usize::try_from(tail_budget).map_err(|_| "file cap does not fit usize".to_owned())?;
    let start = size.saturating_sub(tail_budget as u64);
    let mut previous = [0u8; 1];
    let at_line_boundary = if start == 0 {
        true
    } else {
        file.seek(SeekFrom::Start(start - 1))
            .map_err(|error| format!("could not seek live log: {error}"))?;
        let mut read = 0usize;
        while read == 0 {
            match file.read(&mut previous) {
                Ok(0) => break,
                Ok(count) => read = count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(format!("could not read live log: {error}")),
            }
        }
        read == 0 || previous[0] == b'\n'
    };
    file.seek(SeekFrom::Start(start))
        .map_err(|error| format!("could not seek live log: {error}"))?;
    let mut tail = Vec::with_capacity(tail_budget);
    file.take(tail_budget as u64)
        .read_to_end(&mut tail)
        .map_err(|error| format!("could not read live log: {error}"))?;
    if !at_line_boundary
        && let Some(newline) = tail.iter().position(|byte| *byte == b'\n')
        && newline + 1 < tail.len()
    {
        tail.drain(..=newline);
    }
    let mut bytes = Vec::with_capacity(LOG_HEAD_TRUNCATION_MARKER.len() + tail.len());
    bytes.extend_from_slice(LOG_HEAD_TRUNCATION_MARKER);
    bytes.extend_from_slice(&tail);
    Ok((bytes, true))
}

fn bounded_text(path: &Path, max_bytes: u64) -> Result<String, String> {
    let (mut bytes, truncated) = read_regular_file_bounded(path, max_bytes)?;
    if truncated {
        append_tail_truncation_marker(&mut bytes);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

impl PackageWriter {
    fn write_text(&mut self, relative: &str, text: &str) -> Result<(), String> {
        let sanitized = sanitize_text(text, self.home.as_deref());
        self.write_bytes(relative, sanitized.as_bytes())
    }

    fn fits(&self, relative: &str, size: u64) -> bool {
        relative == "README.txt" || self.bytes.saturating_add(size) <= self.limit
    }

    fn remaining_payload(&self) -> u64 {
        self.limit.saturating_sub(self.bytes)
    }

    fn note_omitted(&mut self, relative: &str, size: u64) {
        self.omitted_count += 1;
        if self.omitted.len() < MAX_OMITTED_ENTRIES {
            self.omitted.push((relative.replace('\\', "/"), size));
        }
    }

    fn write_bytes(&mut self, relative: &str, bytes: &[u8]) -> Result<(), String> {
        if !self.fits(relative, bytes.len() as u64) {
            self.note_omitted(relative, bytes.len() as u64);
            return Ok(());
        }
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
        }
        let mut file = crate::util::file_system::open_regular_write(&path, false, true)
            .or_else(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    crate::util::file_system::create_new_regular(&path, false)
                } else {
                    Err(error)
                }
            })
            .map_err(|error| format!("could not securely write {}: {error}", path.display()))?;
        file.write_all(bytes)
            .and_then(|()| file.flush())
            .map_err(|error| format!("could not write {}: {error}", path.display()))?;
        let normalized = relative.replace('\\', "/");
        let size = bytes.len() as u64;
        if let Some(previous) = self.files.insert(normalized, size) {
            self.bytes = self.bytes.saturating_sub(previous).saturating_add(size);
        } else {
            self.bytes = self.bytes.saturating_add(size);
        }
        Ok(())
    }

    fn copy_file(&mut self, source: &Path, relative: &str) -> Result<(), String> {
        let text = is_text_path(source);
        let max_bytes = if text {
            MAX_TEXT_FILE_BYTES
        } else {
            MAX_DUMP_FILE_BYTES
        };
        let file = crate::util::file_system::anchored_regular_file(source)
            .map_err(|error| format!("could not read {}: {error}", source.display()))?;
        let size = file
            .metadata()
            .map_err(|error| format!("could not inspect {}: {error}", source.display()))?
            .len();
        if !text && size > max_bytes {
            // Binary dumps must remain complete minidumps; omit them rather
            // than loading an oversized or growing input into memory.
            self.note_omitted(relative, size);
            return Ok(());
        }
        // Check the remaining package budget before reading; text input can
        // only contribute at most its per-file cap.
        let projected = if text { size.min(max_bytes) } else { size };
        if !self.fits(relative, projected) {
            self.note_omitted(relative, size);
            return Ok(());
        }
        if text && is_log_path(source) {
            let (bytes, _) = read_log_text(file, size, max_bytes)?;
            let text = String::from_utf8_lossy(&bytes);
            return self.write_text(relative, &text);
        }
        let (mut bytes, truncated) = read_file_bounded(file, max_bytes)?;
        if text {
            if truncated {
                append_tail_truncation_marker(&mut bytes);
            }
            let text = String::from_utf8_lossy(&bytes);
            self.write_text(relative, &text)
        } else if truncated {
            self.note_omitted(relative, size.max(max_bytes.saturating_add(1)));
            Ok(())
        } else {
            self.write_bytes(relative, &bytes)
        }
    }
}

fn is_log_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("log"))
}

fn is_text_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "txt" | "log" | "json" | "md" | "ini" | "toml" | "xml" | "csv" | "yaml" | "yml"
    )
}

fn is_non_symlink_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_type().is_file() && !crate::util::file_system::is_link(&meta))
}

fn is_non_symlink_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_type().is_dir() && !crate::util::file_system::is_link(&meta))
}

fn modified_time(path: &Path) -> SystemTime {
    std::fs::symlink_metadata(path)
        .and_then(|meta| meta.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

fn recent_files(dir: &Path, predicate: impl Fn(&Path) -> bool, limit: usize) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_non_symlink_file(path) && predicate(path))
        .collect();
    files.sort_by_key(|path| std::cmp::Reverse(modified_time(path)));
    files.truncate(limit);
    files
}

fn log_streams(current_log: Option<&Path>) -> Vec<String> {
    let mut streams: Vec<String> = LOG_STREAMS
        .iter()
        .map(|stream| (*stream).to_owned())
        .collect();
    if let Some(stream) = current_log
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".log"))
        && !streams.iter().any(|existing| existing == stream)
    {
        streams.push(stream.to_owned());
    }
    streams
}

fn recent_streams_with_prefix(
    log_dir: &Path,
    prefix: &str,
    skip: &[String],
    limit: usize,
) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(log_dir) else {
        return Vec::new();
    };
    let mut candidates: Vec<(String, SystemTime)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let stream = name.strip_suffix(".log")?;
            if !stream.starts_with(prefix)
                || stream.ends_with("-emergency")
                || skip.iter().any(|existing| existing == stream)
            {
                return None;
            }
            let path = entry.path();
            if !is_non_symlink_file(&path) {
                return None;
            }
            let modified = std::fs::symlink_metadata(&path).ok()?.modified().ok()?;
            Some((stream.to_owned(), modified))
        })
        .collect();
    candidates.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    candidates.truncate(limit);
    candidates.into_iter().map(|(stream, _)| stream).collect()
}

fn collect_logs(
    log_dir: &Path,
    current_log: Option<&Path>,
    writer: &mut PackageWriter,
) -> Result<(), String> {
    let mut streams = log_streams(current_log);
    streams.extend(recent_streams_with_prefix(
        log_dir,
        "capture-",
        &streams,
        CAPTURE_STREAM_LIMIT,
    ));
    streams.extend(recent_streams_with_prefix(
        log_dir,
        "map-picture-",
        &streams,
        HELPER_STREAM_LIMIT,
    ));
    for stream in &streams {
        for name in [format!("{stream}.log"), format!("{stream}-emergency.log")] {
            let source = log_dir.join(&name);
            if is_non_symlink_file(&source) {
                writer.copy_file(&source, &format!("logs/{name}"))?;
            }
        }
    }
    let archives = recent_files(
        log_dir,
        |path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.ends_with(".log.gz")
                        && streams
                            .iter()
                            .any(|stream| name.starts_with(&format!("{stream}-")))
                })
        },
        ARCHIVE_LIMIT,
    );
    for archive in archives {
        let Some(name) = archive.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let output_name = name.strip_suffix(".gz").unwrap_or(name);
        let relative = format!("logs/{output_name}");
        let compressed_size = std::fs::symlink_metadata(&archive)
            .ok()
            .map(|metadata| metadata.len())
            .unwrap_or(MAX_GZIP_COMPRESSED_BYTES.saturating_add(1));
        if writer.remaining_payload() == 0 {
            writer.note_omitted(&relative, compressed_size);
            continue;
        }
        if compressed_size > MAX_GZIP_COMPRESSED_BYTES {
            writer.note_omitted(&relative, compressed_size);
            continue;
        }
        match read_gzip_text(&archive) {
            Some(text) => writer.write_text(&format!("logs/{output_name}"), &text)?,
            None => {
                // A raw .gz payload cannot be path/token redacted. Do not copy
                // it into a package that promises sanitized logs.
                let note = format!(
                    "{name} could not be decoded as a gzip text log; omitted so unredacted log bytes are not exported.\n"
                );
                writer.write_text(&format!("logs/{output_name}.unavailable.txt"), &note)?;
            }
        }
    }
    Ok(())
}

fn read_gzip_text(path: &Path) -> Option<String> {
    read_gzip_text_tail(path, MAX_TEXT_FILE_BYTES as usize)
}

/// Decode a gzip log archive while retaining only its newest `limit` bytes.
/// A valid rolling archive is normally larger than the text-file cap because
/// it is cut after the live log crosses the rollover threshold; dropping the
/// whole archive would discard the most useful recent lines.
fn read_gzip_text_tail(path: &Path, limit: usize) -> Option<String> {
    read_gzip_text_tail_with_work_limit(path, limit, MAX_GZIP_DECODED_BYTES)
}

fn read_gzip_text_tail_with_work_limit(
    path: &Path,
    limit: usize,
    max_decoded_bytes: usize,
) -> Option<String> {
    let file = crate::util::file_system::anchored_regular_file(path).ok()?;
    if file.metadata().ok()?.len() > MAX_GZIP_COMPRESSED_BYTES {
        return None;
    }
    let mut decoder = GzDecoder::new(BufReader::new(file));
    let mut chunks: VecDeque<Vec<u8>> = VecDeque::new();
    let mut total = 0usize;
    let mut decoded_total = 0usize;
    let mut dropped_last = None;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = decoder.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        decoded_total = decoded_total.saturating_add(read);
        if decoded_total > max_decoded_bytes {
            return None;
        }
        chunks.push_back(buffer[..read].to_vec());
        total += read;
        while total > limit {
            let excess = total - limit;
            let front_len = chunks.front()?.len();
            if front_len <= excess {
                let chunk = chunks.pop_front()?;
                dropped_last = chunk.last().copied();
                total -= front_len;
            } else {
                let chunk = chunks.front_mut()?;
                dropped_last = Some(chunk[excess - 1]);
                chunk.drain(..excess);
                total -= excess;
            }
        }
    }
    let mut bytes = Vec::with_capacity(total);
    for chunk in chunks {
        bytes.extend_from_slice(&chunk);
    }
    if dropped_last.is_some_and(|byte| byte != b'\n') {
        // The cut landed inside a line, so drop its partial first line. When
        // the cut falls exactly after a newline the tail already starts at a
        // real log line and nothing is lost.
        if let Some(newline) = bytes.iter().position(|byte| *byte == b'\n')
            && newline + 1 < bytes.len()
        {
            bytes.drain(..=newline);
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn collect_sessions(log_dir: &Path, writer: &mut PackageWriter) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(log_dir) else {
        return Ok(());
    };
    let mut sessions: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            is_non_symlink_file(path)
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == "session.json" || name.ends_with("-session.json"))
        })
        .collect();
    sessions.sort();
    for session in sessions {
        if let Some(name) = session.file_name().and_then(|name| name.to_str()) {
            writer.copy_file(&session, &format!("logs/{name}"))?;
        }
    }
    Ok(())
}

fn current_main_run_id(log_dir: &Path) -> Option<String> {
    let session_path = log_dir.join("session.json");
    let text = bounded_text(&session_path, MAX_TEXT_FILE_BYTES).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("run_id")
        .and_then(|run_id| run_id.as_str())
        .map(str::to_owned)
}

fn collect_crashes(
    log_dir: &Path,
    writer: &mut PackageWriter,
    options: ExportOptions,
) -> Result<(), String> {
    let crashes = log_dir.join("crashes");
    if !is_non_symlink_dir(&crashes) {
        return Ok(());
    }
    let Ok(entries) = std::fs::read_dir(&crashes) else {
        return Ok(());
    };
    let mut main_runs: Vec<(PathBuf, String)> = Vec::new();
    let mut auxiliary_runs: Vec<(PathBuf, String)> = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if !is_non_symlink_dir(&path) {
            continue;
        }
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
        else {
            continue;
        };
        if !crate::util::crash::has_crash_evidence(&path) {
            continue;
        }
        if crate::util::crash::is_auxiliary_crash_run(&name) {
            auxiliary_runs.push((path, name));
        } else {
            main_runs.push((path, name));
        }
    }
    let by_recent = |runs: &mut Vec<(PathBuf, String)>| {
        runs.sort_by(|left, right| modified_time(&right.0).cmp(&modified_time(&left.0)));
    };
    by_recent(&mut main_runs);
    by_recent(&mut auxiliary_runs);
    if let Some(current) = current_main_run_id(log_dir)
        && let Some(index) = main_runs.iter().position(|(_, name)| *name == current)
    {
        let current = main_runs.remove(index);
        main_runs.insert(0, current);
    }
    main_runs.truncate(CRASH_RUN_LIMIT);
    auxiliary_runs.truncate(AUX_CRASH_RUN_LIMIT);
    let runs: Vec<(PathBuf, String)> = main_runs.into_iter().chain(auxiliary_runs).collect();
    // Collect every run's text evidence before any binary minidump, and copy
    // replays last, so a tight payload budget drops the largest optional data
    // first instead of another run's report.txt.
    for (run, run_name) in &runs {
        collect_crash_tree(run, &format!("crashes/{run_name}"), writer, false)?;
    }
    if options.include_dumps {
        for (run, run_name) in &runs {
            collect_crash_tree(run, &format!("crashes/{run_name}"), writer, true)?;
        }
    }
    if options.include_replay {
        let game_root = log_dir.parent().unwrap_or(log_dir);
        for (run, _) in &runs {
            copy_replay_reference(game_root, &run.join("replay.txt"), writer)?;
        }
    }
    Ok(())
}

fn collect_crash_tree(
    dir: &Path,
    relative: &str,
    writer: &mut PackageWriter,
    minidumps_only: bool,
) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    let mut entries: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort_by_key(|path| {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        let rank = if crate::util::crash::is_primary_crash_dump(&name) {
            0
        } else if name.starts_with("hang-") && name.ends_with(".dmp") {
            1
        } else {
            2
        };
        (rank, name)
    });
    for path in entries {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if crate::util::file_system::is_link(&meta) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let child_relative = format!("{relative}/{name}");
        if meta.is_dir() {
            collect_crash_tree(&path, &child_relative, writer, minidumps_only)?;
        } else if meta.is_file() {
            // The text pass accepts only redactable text files. Binary dumps
            // (minidump.dmp, minidump-fallback.dmp, hang-*.dmp) go through the
            // explicit dump pass, and temporary artifacts such as
            // minidump.tmp, minidump-helper.tmp or hang-*-helper.tmp are never
            // exported, even when dumps are requested.
            let include = if minidumps_only {
                name.ends_with(".dmp")
            } else {
                is_text_path(&path)
            };
            if include {
                writer.copy_file(&path, &child_relative)?;
            }
        }
    }
    Ok(())
}

fn collect_replays(log_dir: &Path, writer: &mut PackageWriter) -> Result<(), String> {
    let game_root = log_dir.parent().unwrap_or(log_dir);
    copy_replay_reference(game_root, &log_dir.join("replay.txt"), writer)
}

/// Resolve a saved replay reference inside the game's own `replays/` tree.
/// Absolute paths, `..`, symlinks and non-replay extensions are refused so an
/// injected reference cannot copy arbitrary user files into the package.
fn confined_replay_path(game_root: &Path, reference: &str) -> Option<(PathBuf, String)> {
    let raw = Path::new(reference.trim());
    if reference.trim().is_empty() || raw.is_absolute() {
        return None;
    }
    let mut components = raw.components().peekable();
    let Some(Component::Normal(first)) = components.next() else {
        return None;
    };
    if first.to_str()? != "replays" {
        return None;
    }
    let mut path = game_root.join("replays");
    let root_meta = std::fs::symlink_metadata(&path).ok()?;
    if crate::util::file_system::is_link(&root_meta) || !root_meta.is_dir() {
        return None;
    }
    let mut relative = String::from("replays");
    while let Some(component) = components.next() {
        let Component::Normal(part) = component else {
            return None;
        };
        let text = part.to_str()?;
        if text.is_empty() || text.contains(['/', '\\']) {
            return None;
        }
        path.push(part);
        relative.push('/');
        relative.push_str(text);
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if crate::util::file_system::is_link(&meta) {
            return None;
        }
        if components.peek().is_some() {
            if !meta.is_dir() {
                return None;
            }
        } else if !meta.is_file() || !crate::util::crash::is_replay_file_name(text) {
            return None;
        }
    }
    if relative == "replays" {
        return None;
    }
    let canonical_root = std::fs::canonicalize(game_root.join("replays")).ok()?;
    let canonical = std::fs::canonicalize(&path).ok()?;
    if !canonical.starts_with(&canonical_root) {
        return None;
    }
    Some((path, relative))
}

fn copy_replay_reference(
    game_root: &Path,
    reference: &Path,
    writer: &mut PackageWriter,
) -> Result<(), String> {
    let Ok(text) = bounded_text(reference, MAX_TEXT_FILE_BYTES) else {
        return Ok(());
    };
    let Some(path_line) = text.lines().find_map(|line| {
        line.trim().strip_prefix("replay=").or_else(|| {
            let trimmed = line.trim();
            (!trimmed.is_empty() && !trimmed.contains('=')).then_some(trimmed)
        })
    }) else {
        return Ok(());
    };
    let Some((replay_path, relative)) = confined_replay_path(game_root, path_line) else {
        return Ok(());
    };
    let Ok(file) = crate::util::file_system::anchored_regular_file(&replay_path) else {
        return Ok(());
    };
    let Ok(size) = file.metadata().map(|metadata| metadata.len()) else {
        return Ok(());
    };
    if size > MAX_REPLAY_FILE_BYTES || !writer.fits(&relative, size) {
        writer.note_omitted(&relative, size);
        return Ok(());
    }
    let Ok((bytes, truncated)) = read_file_bounded(file, MAX_REPLAY_FILE_BYTES) else {
        return Ok(());
    };
    if truncated {
        writer.note_omitted(&relative, size.max(MAX_REPLAY_FILE_BYTES.saturating_add(1)));
        return Ok(());
    }
    writer.write_bytes(&relative, &bytes)
}

fn environment_summary() -> String {
    let mut text = String::new();
    text.push_str(&format!(
        "generated_at_utc={}\n",
        crate::util::logging::utc_timestamp(SystemTime::now())
    ));
    text.push_str(&format!("version={}\n", crate::util::version::GAME_VERSION));
    text.push_str(&format!(
        "build_hash={}\n",
        option_env!("VERA20K_NETWORK_BUILD").unwrap_or("unknown")
    ));
    text.push_str(&format!("os={}\n", std::env::consts::OS));
    text.push_str(&format!("arch={}\n", std::env::consts::ARCH));
    text.push_str(&format!(
        "diagnostic_mode={}\n",
        if mode::is_active() {
            "active"
        } else {
            "inactive"
        }
    ));
    text.push_str(&format!("diagnostic_ttl_secs={}\n", mode::ttl_secs()));
    for key in [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XDG_SESSION_TYPE",
        "SESSIONNAME",
        "RUST_LOG",
    ] {
        if let Ok(value) = std::env::var(key) {
            let value: String = value.chars().take(MAX_ENV_VALUE_CHARS).collect();
            text.push_str(&format!("{key}={value}\n"));
        }
    }
    text
}

fn find_vera_ini(log_dir: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(parent) = log_dir.parent() {
        candidates.push(parent.join("VERA.INI"));
    }
    candidates.push(log_dir.join("VERA.INI"));
    candidates
        .into_iter()
        .find(|path| is_non_symlink_file(path))
}

fn settings_summary(log_dir: &Path) -> String {
    let Some(path) = find_vera_ini(log_dir) else {
        return "settings_source=VERA.INI\nnote=not found next to logs\n".to_owned();
    };
    let Ok(text) = bounded_text(&path, MAX_TEXT_FILE_BYTES) else {
        return "settings_source=VERA.INI\nnote=unreadable\n".to_owned();
    };
    format!(
        "settings_source=VERA.INI\nsettings_fields=selected graphics/audio/network fields only\n{}",
        summarize_settings(&text)
    )
}

/// Keep only diagnostic graphics/audio/network fields from VERA.INI. Account
/// names, handles, paths and any token-like keys are left out entirely.
fn redact_setting_value(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    for marker in [
        "bearer ",
        "basic ",
        "authorization:",
        "access_token=",
        "refresh_token=",
        "password=",
        "secret=",
        "token=",
        "grant=",
    ] {
        if lower.contains(marker) {
            return "<redacted>".to_owned();
        }
    }
    if let Some(scheme_end) = lower.find("://") {
        let authority_start = scheme_end + 3;
        let authority_end = value[authority_start..]
            .find(['/', '?', '#'])
            .map_or(value.len(), |offset| authority_start + offset);
        if let Some(at) = value[authority_start..authority_end].find('@') {
            let at = authority_start + at;
            return format!(
                "{}<redacted>@{}",
                &value[..authority_start],
                &value[at + 1..]
            );
        }
    }
    value.to_owned()
}

pub(crate) fn summarize_settings(ini: &str) -> String {
    const ALLOWED_SECTIONS: &[&str] =
        &["video", "graphics", "render", "display", "audio", "network"];
    const SECRET_WORDS: &[&str] = &[
        "user",
        "name",
        "handle",
        "email",
        "token",
        "ticket",
        "password",
        "passwd",
        "secret",
        "account",
        "credential",
        "key",
        "dir",
        "path",
    ];
    let mut out = String::new();
    let mut section = String::new();
    let mut count = 0usize;
    for raw in ini.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        if !ALLOWED_SECTIONS.contains(&section.as_str()) || count >= 120 {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let lower_key = key.to_ascii_lowercase();
        if key.is_empty() || SECRET_WORDS.iter().any(|word| lower_key.contains(word)) {
            continue;
        }
        let value = redact_setting_value(value.trim());
        out.push_str(&format!("[{section}] {key}={value}\n"));
        count += 1;
    }
    if out.is_empty() {
        out.push_str("note=no diagnostic settings found in the selected sections\n");
    }
    out
}

fn package_readme(
    include_replay: bool,
    include_dumps: bool,
    omitted: &[(String, u64)],
    omitted_count: usize,
    cap_mib: u64,
) -> String {
    let text_mib = MAX_TEXT_FILE_BYTES / (1024 * 1024);
    let replay_mib = MAX_REPLAY_FILE_BYTES / (1024 * 1024);
    let replay_note = if include_replay {
        format!(
            "Replay files recorded under the game's replays/ directory were included when present, \
             up to {replay_mib} MiB per file and within the package size cap; larger replays are omitted and listed below."
        )
    } else {
        "Replay data is not included; only the relative replay reference under the game's replays/ directory is kept.".to_owned()
    };
    let dump_note = if include_dumps {
        "Minidumps (minidump.dmp, minidump-fallback.dmp and hang-*.dmp) are binary and are copied as-is; review the package before sharing it."
    } else {
        "Minidumps (minidump.dmp, minidump-fallback.dmp and hang-*.dmp) were omitted by request (--no-dumps); text reports and logs are still included."
    };
    let mut readme = format!(
        "VERA20k diagnostics package\n\
         \n\
         Contents: current and recent logs for ra2, map-picture and recent capture streams\n\
         (up to {ARCHIVE_LIMIT} archives total),\n\
         session records, recent main crashes and hang reports (up to {CRASH_RUN_LIMIT}),\n\
         helper/capture crashes (up to {AUX_CRASH_RUN_LIMIT}),\n\
         system.txt files, environment.txt and settings-summary.txt.\n\
         {replay_note}\n\
         The package payload is capped at {cap_mib} MiB; files that would exceed it are omitted.\n\
         Live .log files larger than {text_mib} MiB keep their newest {text_mib} MiB tail\n\
         (preceded by a `[diagnostics log head truncated]` marker); other text files larger\n\
         than {text_mib} MiB keep their first {text_mib} MiB followed by `[diagnostics text truncated]`.\n\
          Gzip log archives larger than {text_mib} MiB are included as their newest {text_mib} MiB of text;\n\
         compressed archives over 64 MiB or over 64 MiB of decoded work are omitted.\n\
         Privacy: home-directory prefixes are replaced with ~; Authorization/Bearer values,\n\
         launch tickets, relay grants and token/password fields are replaced with <redacted>.\n\
         OS system-event text may still contain hostnames, addresses, process names or hardware\n\
         identifiers; review system.txt before sharing the archive.\n\
         VERA.INI is not copied whole: only selected graphics/audio/network fields are kept.\n\
         {dump_note}\n\
         Nothing is uploaded automatically.\n",
    );
    if omitted_count > 0 {
        readme.push_str(&format!(
            "\nOmitted to keep the package under {cap_mib} MiB ({omitted_count} files):\n"
        ));
        for (relative, size) in omitted {
            readme.push_str(&format!("- {relative} ({size} bytes)\n"));
        }
        if omitted_count > omitted.len() {
            readme.push_str(&format!(
                "- ... and {} more\n",
                omitted_count - omitted.len()
            ));
        }
    }
    readme
}

// --- Redaction -----------------------------------------------------------

fn is_key_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let hay = haystack.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&index| {
        hay[index..index + needle.len()]
            .iter()
            .zip(needle.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

fn is_value_delimiter(byte: u8) -> bool {
    byte <= b' '
        || matches!(
            byte,
            b'"' | b'\'' | b',' | b';' | b'&' | b'}' | b']' | b')' | b'<' | b'>'
        )
}

fn redact_bearer_tokens(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(position) = find_ascii_case_insensitive(rest, "bearer") {
        let preceding_ok = rest[..position]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_key_char(ch));
        let after_word = &rest[position + "bearer".len()..];
        if !preceding_ok || after_word.chars().next().is_some_and(|ch| is_key_char(ch)) {
            out.push_str(&rest[..position + "bearer".len()]);
            rest = after_word;
            continue;
        }
        let bytes = after_word.as_bytes();
        let mut token_start = 0;
        while token_start < bytes.len()
            && (bytes[token_start] == b' ' || bytes[token_start] == b'\t')
        {
            token_start += 1;
        }
        if token_start >= bytes.len() || is_value_delimiter(bytes[token_start]) {
            out.push_str(&rest[..position + "bearer".len()]);
            rest = after_word;
            continue;
        }
        let mut token_end = token_start;
        while token_end < bytes.len() && !is_value_delimiter(bytes[token_end]) {
            token_end += 1;
        }
        out.push_str(&rest[..position + "bearer".len()]);
        out.push_str(&after_word[..token_start]);
        out.push_str("<redacted>");
        rest = &after_word[token_end..];
    }
    out.push_str(rest);
    out
}

/// Byte offset of the closing quote in a quoted value; a backslash escapes
/// the next byte so JSON values such as `"sec\"ret"` stay one value.
fn find_closing_quote(text: &str, quote: char) -> Option<usize> {
    let bytes = text.as_bytes();
    let quote = quote as u8;
    let mut index = 0;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if escaped {
            escaped = false;
        } else if byte == b'\\' {
            escaped = true;
        } else if byte == quote {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn redact_authorization_line(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(position) = find_ascii_case_insensitive(rest, "authorization") {
        let key_end = position + "authorization".len();
        let bytes = rest.as_bytes();
        let mut cursor = key_end;
        if matches!(bytes.get(cursor), Some(b'"' | b'\'')) {
            cursor += 1;
        }
        while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
            cursor += 1;
        }
        if !matches!(bytes.get(cursor), Some(b':' | b'=')) {
            output.push_str(&rest[..key_end]);
            rest = &rest[key_end..];
            continue;
        }
        cursor += 1;
        while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
            cursor += 1;
        }
        if cursor >= bytes.len() {
            output.push_str(rest);
            return output;
        }
        if matches!(bytes.get(cursor), Some(b'"' | b'\'')) {
            let quote = bytes[cursor];
            let value_start = cursor + 1;
            if let Some(end_rel) = find_closing_quote(&rest[value_start..], quote as char) {
                output.push_str(&rest[..value_start]);
                output.push_str("<redacted>");
                output.push(quote as char);
                rest = &rest[value_start + end_rel + 1..];
                continue;
            }
            output.push_str(&rest[..cursor]);
            output.push_str("<redacted>");
            return output;
        }
        // Unquoted values end at the line break; redacting the remainder keeps
        // header-list formats such as `Authorization: Basic ... next=...` safe.
        output.push_str(&rest[..cursor]);
        output.push_str("<redacted>");
        return output;
    }
    output.push_str(rest);
    output
}

fn redact_one_key(line: &str, key: &str, drop_key_name: bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(position) = find_ascii_case_insensitive(rest, key) {
        let before_ok = rest[..position]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_key_char(ch));
        let after_key = &rest[position + key.len()..];
        let after_ok = after_key.chars().next().is_none_or(|ch| !is_key_char(ch));
        if !before_ok || !after_ok {
            out.push_str(&rest[..position + key.len()]);
            rest = after_key;
            continue;
        }
        let bytes = after_key.as_bytes();
        let mut cursor = 0;
        if matches!(bytes.get(cursor), Some(b'"' | b'\'')) {
            cursor += 1;
        }
        while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
            cursor += 1;
        }
        if !matches!(bytes.get(cursor), Some(b':' | b'=')) {
            out.push_str(&rest[..position + key.len()]);
            rest = after_key;
            continue;
        }
        cursor += 1;
        while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
            cursor += 1;
        }
        let value_start = cursor;
        let quote = match bytes.get(cursor) {
            Some(b'"' | b'\'') => {
                let quote = bytes[cursor];
                cursor += 1;
                Some(quote)
            }
            _ => None,
        };
        let key_slice = if drop_key_name {
            "<redacted>"
        } else {
            &rest[position..position + key.len()]
        };
        if let Some(quote) = quote {
            let Some(end_rel) = find_closing_quote(&after_key[cursor..], quote as char) else {
                // Unterminated quote: redact to end of line.
                out.push_str(&rest[..position]);
                out.push_str(key_slice);
                out.push_str(&after_key[..value_start]);
                out.push_str(&format!("{}<redacted>", quote as char));
                rest = "";
                continue;
            };
            let end = cursor + end_rel;
            out.push_str(&rest[..position]);
            out.push_str(key_slice);
            out.push_str(&after_key[..value_start]);
            out.push(quote as char);
            out.push_str("<redacted>");
            out.push(quote as char);
            rest = &after_key[end + 1..];
        } else {
            let mut end = value_start;
            while end < bytes.len() && !is_value_delimiter(bytes[end]) {
                end += 1;
            }
            if end == value_start {
                out.push_str(&rest[..position + key.len()]);
                rest = after_key;
                continue;
            }
            out.push_str(&rest[..position]);
            out.push_str(key_slice);
            out.push_str(&after_key[..value_start]);
            out.push_str("<redacted>");
            rest = &after_key[end..];
        }
    }
    out.push_str(rest);
    out
}

fn redact_named_keys(line: &str) -> String {
    const KEYS: &[&str] = &[
        "launch_ticket",
        "relay_grant",
        "access_token",
        "refresh_token",
        "password",
        "passwd",
        "token",
        "ticket",
        "grant",
        "secret",
        "cookie",
        "credential",
        "credentials",
        "hostname",
        "host_name",
        "computer_name",
        "machine_name",
        "serial",
        "serial_number",
        "hardware_id",
        "device_id",
        "machine_id",
        "process_name",
        "process_id",
        "pid",
        "ip",
        "ip_address",
        "mac",
        "mac_address",
    ];
    let mut line = line.to_owned();
    for key in KEYS {
        line = redact_one_key(&line, key, matches!(*key, "launch_ticket" | "relay_grant"));
    }
    line
}

fn is_path_boundary(byte: Option<&u8>) -> bool {
    byte.is_none_or(|byte| {
        byte.is_ascii_whitespace()
            || matches!(
                byte,
                b'"' | b'\'' | b'(' | b'[' | b'{' | b'=' | b':' | b',' | b';' | b'/' | b'\\' | b'?'
            )
    })
}

/// A user-name segment may contain spaces (Windows allows them), so only
/// path separators, control characters and structural delimiters end it.
fn is_user_segment_delimiter(byte: u8) -> bool {
    byte < b' '
        || matches!(
            byte,
            b'"' | b'\'' | b',' | b';' | b')' | b']' | b'}' | b'<' | b'>'
        )
}

fn path_user_length(bytes: &[u8], start: usize) -> Option<usize> {
    let mut end = start;
    while end < bytes.len() {
        let byte = bytes[end];
        if byte == b'\\' || byte == b'/' || is_user_segment_delimiter(byte) {
            break;
        }
        end += 1;
    }
    (end > start).then_some(end)
}

fn match_path_root(bytes: &[u8], index: usize) -> Option<usize> {
    if !is_path_boundary(index.checked_sub(1).and_then(|i| bytes.get(i))) {
        return None;
    }
    let tail = &bytes[index..];
    // C:\Users\<name>, C:/Users/<name>, and JSON-escaped C:\\Users\\<name>
    if tail.len() >= 9
        && tail[0].is_ascii_alphabetic()
        && tail[1] == b':'
        && matches!(tail[2], b'\\' | b'/')
    {
        // Logs sometimes embed Windows paths in JSON, where each backslash
        // is doubled. Skip any extra separators before the `Users` segment.
        let mut users_start = 3;
        while users_start < 8 && users_start < tail.len() && tail[users_start] == b'\\' {
            users_start += 1;
        }
        if users_start + 6 <= tail.len()
            && tail[users_start..users_start + 5].eq_ignore_ascii_case(b"Users")
            && matches!(tail[users_start + 5], b'\\' | b'/')
        {
            let mut user_start = users_start + 6;
            while user_start < tail.len() && tail[user_start] == b'\\' {
                user_start += 1;
            }
            let user_end = path_user_length(bytes, index + user_start)?;
            return Some(user_end - index);
        }
    }
    // \\server\Users\<name>, \\?\UNC\server\Users\<name>, including
    // JSON-doubled separators.
    if tail.starts_with(b"\\\\") || tail.starts_with(b"//") {
        let mut cursor = 0;
        while cursor < tail.len() && matches!(tail[cursor], b'\\' | b'/') {
            cursor += 1;
        }
        // `\\?\` introduces an extended path; only its UNC form names a server.
        // Other extended paths fall through to their drive-letter match.
        if tail.get(cursor) == Some(&b'?') {
            cursor += 1;
            while cursor < tail.len() && matches!(tail[cursor], b'\\' | b'/') {
                cursor += 1;
            }
            if cursor + 3 <= tail.len() && tail[cursor..cursor + 3].eq_ignore_ascii_case(b"UNC") {
                cursor += 3;
                while cursor < tail.len() && matches!(tail[cursor], b'\\' | b'/') {
                    cursor += 1;
                }
            } else {
                return None;
            }
        }
        let server_start = cursor;
        while cursor < tail.len() && !matches!(tail[cursor], b'\\' | b'/') {
            cursor += 1;
        }
        if cursor > server_start && cursor < tail.len() {
            while cursor < tail.len() && matches!(tail[cursor], b'\\' | b'/') {
                cursor += 1;
            }
            if cursor + 6 <= tail.len()
                && tail[cursor..cursor + 5].eq_ignore_ascii_case(b"Users")
                && matches!(tail[cursor + 5], b'\\' | b'/')
            {
                let mut user_start = cursor + 6;
                while user_start < tail.len() && matches!(tail[user_start], b'\\' | b'/') {
                    user_start += 1;
                }
                let user_end = path_user_length(bytes, index + user_start)?;
                return Some(user_end - index);
            }
        }
    }
    // /home/<name> and /Users/<name>
    for prefix in [b"/home/".as_slice(), b"/Users/".as_slice()] {
        if tail.len() > prefix.len() && tail[..prefix.len()].eq_ignore_ascii_case(prefix) {
            let user_start = prefix.len();
            let user_end = path_user_length(bytes, index + user_start)?;
            return Some(user_end - index);
        }
    }
    None
}

fn redact_path_roots(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if let Some(length) = match_path_root(bytes, index) {
            out.push('~');
            index += length;
            continue;
        }
        let Some(ch) = text[index..].chars().next() else {
            break;
        };
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

fn redact_exact_home(text: &str, home: Option<&Path>) -> String {
    let Some(home) = home else {
        return text.to_owned();
    };
    let Some(home) = home.to_str() else {
        return text.to_owned();
    };
    let trimmed = home.trim_end_matches(['/', '\\']);
    if trimmed.len() <= 1 || trimmed == "~" {
        return text.to_owned();
    }
    text.replace(trimmed, "~")
}

/// Redact local paths and credentials before any text enters the package.
pub(crate) fn sanitize_text(text: &str, home: Option<&Path>) -> String {
    let mut lines = String::with_capacity(text.len());
    for raw in text.split_inclusive('\n') {
        let has_newline = raw.ends_with('\n');
        let mut line = &raw[..raw.len() - usize::from(has_newline)];
        let has_cr = line.ends_with('\r');
        if has_cr {
            line = &line[..line.len() - 1];
        }
        let line = redact_authorization_line(line);
        let line = redact_bearer_tokens(&line);
        let line = redact_named_keys(&line);
        lines.push_str(&line);
        if has_cr {
            lines.push('\r');
        }
        if has_newline {
            lines.push('\n');
        }
    }
    let text = redact_exact_home(&lines, home);
    redact_path_roots(&text)
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    const HOME: &str = concat!("C:", "\\", "Users", "\\", "Alice");
    const HOME_SPACE: &str = concat!("C:", "\\", "Users", "\\", "John Doe");
    const HOME_SPACE_JSON: &str = concat!("C:", "\\", "\\", "Users", "\\", "\\", "John Doe");
    const HOME_SPACE_UNIX: &str = concat!("/", "home", "/", "John Doe");
    const HOME_JSON_BOB: &str = concat!("C:", "\\", "\\", "Users", "\\", "\\", "Bob");
    const HOME_EXTENDED_BOB: &str = concat!("\\\\?\\C:", "\\", "Users", "\\", "Bob");
    const HOME_UNIX: &str = concat!("/", "home", "/", "alice");
    const USERS_UNIX: &str = concat!("/", "Users", "/", "alice");
    const UNC_HOME: &str = concat!("\\\\", "fileserver", "\\", "Users", "\\", "Carol");
    const UNC_HOME_JSON: &str = concat!("\\\\\\\\", "fileserver", "\\\\", "Users", "\\\\", "Carol");
    const UNC_EXTENDED_HOME: &str =
        concat!("\\\\?\\UNC\\", "fileserver", "\\", "Users", "\\", "Carol");
    const UNC_EXTENDED_HOME_JSON: &str = concat!(
        "\\\\\\\\?\\\\",
        "UNC",
        "\\\\",
        "fileserver",
        "\\\\",
        "Users",
        "\\\\",
        "Carol"
    );

    fn archive_text(path: &Path, name: &str) -> String {
        let mut archive =
            zip::ZipArchive::new(std::fs::File::open(path).expect("open zip")).expect("read zip");
        let mut entry = archive.by_name(name).expect("archive entry");
        let mut text = String::new();
        entry.read_to_string(&mut text).expect("read entry");
        text
    }

    fn archive_bytes(path: &Path, name: &str) -> Vec<u8> {
        let mut archive =
            zip::ZipArchive::new(std::fs::File::open(path).expect("open zip")).expect("read zip");
        let mut entry = archive.by_name(name).expect("archive entry");
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("read entry");
        bytes
    }

    fn archive_names(path: &Path) -> Vec<String> {
        let archive =
            zip::ZipArchive::new(std::fs::File::open(path).expect("open zip")).expect("read zip");
        let mut names: Vec<String> = archive
            .file_names()
            .map(|name| name.expect("entry name").into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn cli_parser_accepts_archive_quiet_replay_and_no_dumps() {
        let args: Vec<OsString> = [
            "--export-diagnostics",
            "out-archive",
            "--quiet",
            "--include-replay",
            "--no-dumps",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        let parsed = parse_export_args(&args).expect("parse");
        assert_eq!(parsed.destination, Some(PathBuf::from("out-archive")));
        assert!(parsed.quiet);
        assert!(parsed.include_replay);
        assert!(parsed.no_dumps);
        let bad: Vec<OsString> = ["--export-diagnostics", "--bogus"]
            .into_iter()
            .map(OsString::from)
            .collect();
        assert!(parse_export_args(&bad).is_err());
        assert!(try_export_cli(&[OsString::from("vera20k.exe")]).is_none());
    }

    #[test]
    fn archive_destination_adds_zip_or_uses_an_existing_directory() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let dir = temp.path().join("exports");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(
            archive_destination(&log_dir, Some(&temp.path().join("out"))),
            temp.path().join("out.zip")
        );
        assert_eq!(
            archive_destination(&log_dir, Some(&temp.path().join("out.ZIP"))),
            temp.path().join("out.ZIP")
        );
        let inside = archive_destination(&log_dir, Some(&dir));
        assert_eq!(inside.parent(), Some(dir.as_path()));
        assert!(
            inside
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("diagnostics-") && name.ends_with(".zip"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn cli_parser_preserves_non_unicode_destination() {
        use std::os::windows::ffi::OsStringExt;
        let raw = OsString::from_wide(&[0x006F, 0x0075, 0x0074, 0xD800]);
        let args = [OsString::from("--export-diagnostics"), raw.clone()];
        let parsed = parse_export_args(&args).expect("parse");
        assert_eq!(parsed.destination, Some(PathBuf::from(raw)));
    }

    #[cfg(unix)]
    #[test]
    fn cli_parser_preserves_non_utf8_destination() {
        use std::os::unix::ffi::OsStringExt;
        let raw = OsString::from_vec(vec![b'o', b'u', b't', 0xFF]);
        let args = [OsString::from("--export-diagnostics"), raw.clone()];
        let parsed = parse_export_args(&args).expect("parse");
        assert_eq!(parsed.destination, Some(PathBuf::from(raw)));
    }

    #[test]
    fn privacy_redaction_hides_home_paths_and_tokens() {
        let input = format!(
            "{HOME}\\AppData\\Local\\VERA\\logs\\ra2.log\n\
{HOME_UNIX}/game/error.txt {USERS_UNIX}/Library/Logs\n\
Authorization: Bearer super-secret-token\n\
{{\"Authorization\":\"Basic first-secret\",\"authorization\":\"Basic second-secret\"}}\n\
relay_grant=grant-123 launch_ticket=ticket-456 token=abc123&x=1\n\
{{\"password\":\"hunter2\",\"access_token\":\"tok-999\"}}\n\
{{\"path\":\"{HOME_JSON_BOB}\\game\\ra2.log\"}}\n\
{HOME_EXTENDED_BOB}\\game\\ra2.log\n\
{HOME_SPACE}\\AppData\\Local\\VERA\\logs\\ra2.log\n\
{{\"path\":\"{HOME_SPACE_JSON}\\\\AppData\\\\Local\\\\VERA\\\\logs\\\\ra2.log\"}}\n\
{HOME_SPACE_UNIX}/game/error.txt\n\
{UNC_HOME}\\profile\n\
{UNC_EXTENDED_HOME}\\profile\n\
{UNC_EXTENDED_HOME_JSON}\\\\profile\n\
  {{\"path\":\"{UNC_HOME_JSON}\\\\profile\"}}\n\
 hostname=vera-desktop process_name=game.exe ip_address=192.0.2.1 serial_number=ABC123\n"
        );
        let output = sanitize_text(&input, Some(Path::new(HOME)));
        assert!(!output.contains("Alice"));
        assert!(!output.contains("alice"));
        assert!(!output.contains("John"));
        assert!(!output.contains("Doe"));
        assert!(output.contains("~\\AppData\\Local\\VERA\\logs\\ra2.log"));
        assert!(output.contains("~\\\\AppData\\\\Local\\\\VERA\\\\logs\\\\ra2.log"));
        assert!(output.contains("~/game/error.txt"));
        assert!(!output.contains("Bob"));
        assert!(!output.contains("Carol"));
        assert!(!output.contains("fileserver"));
        assert!(!output.contains("super-secret-token"));
        assert!(!output.contains("first-secret"));
        assert!(!output.contains("second-secret"));
        assert!(!output.contains("vera-desktop"));
        assert!(!output.contains("game.exe"));
        assert!(!output.contains("192.0.2.1"));
        assert!(!output.contains("ABC123"));
        assert!(!output.contains("grant-123"));
        assert!(!output.contains("ticket-456"));
        assert!(!output.contains("launch_ticket"));
        assert!(!output.contains("relay_grant"));
        assert!(!output.contains("abc123"));
        assert!(!output.contains("hunter2"));
        assert!(!output.contains("tok-999"));
        assert!(output.contains("~\\AppData\\Local\\VERA\\logs\\ra2.log"));
        assert!(output.contains("~/game/error.txt"));
        assert!(output.contains("Authorization: <redacted>"));
        assert!(output.contains("\"password\":\"<redacted>\""));
    }

    #[test]
    fn redaction_handles_quotes_escaped_inside_values() {
        let input = r#"{"password":"sec\"ret-tail","token":"abc123"}"#;
        let output = sanitize_text(input, None);
        assert!(!output.contains("sec"), "{output}");
        assert!(!output.contains("ret-tail"), "{output}");
        assert!(!output.contains("abc123"), "{output}");
        assert!(output.contains("\"password\":\"<redacted>\""), "{output}");

        let header = r#"Authorization: "Basic \"s3cr3t\" end" after=keep"#;
        let output = sanitize_text(header, None);
        assert!(!output.contains("s3cr3t"), "{output}");
        assert!(output.contains("Authorization: \"<redacted>\""), "{output}");
        assert!(output.contains("after=keep"), "{output}");
    }

    #[test]
    fn settings_summary_keeps_only_safe_diagnostic_fields() {
        let ini = format!(
            "[VERA]\nPlayerName=Alice\nZoom=150\n\
[Audio]\nSoundVolume=0.735\nDeviceName=Speakers\n\
[Video]\nRenderer=vulkan\nVSync=1\nResolutionWidth=1920\n\
[Paths]\nGameDir={HOME}\\game\n\
[Network]\nRelayPort=8055\nToken=secret\nEndpoint=https://alice:secret@example.test/api\nNote=authorization: Bearer hidden\n"
        );
        let summary = summarize_settings(&ini);
        assert!(summary.contains("[audio] SoundVolume=0.735"));
        assert!(summary.contains("[video] Renderer=vulkan"));
        assert!(summary.contains("[video] ResolutionWidth=1920"));
        assert!(summary.contains("[network] RelayPort=8055"));
        assert!(!summary.contains("Alice"));
        assert!(!summary.contains("PlayerName"));
        assert!(!summary.contains("GameDir"));
        assert!(!summary.contains("Token"));
        assert!(!summary.contains("DeviceName"));
        assert!(!summary.contains("alice:secret"));
        assert!(!summary.contains("hidden"));
        assert!(summary.contains("Endpoint=https://<redacted>@example.test/api"));
    }

    #[test]
    fn package_writer_caps_payload_and_lists_omitted_files_in_readme() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("pkg");
        let source_dir = temp.path().join("src");
        std::fs::create_dir_all(&source_dir).unwrap();
        let first = source_dir.join("first.dmp");
        let second = source_dir.join("second.dmp");
        std::fs::write(&first, [1u8; 6]).unwrap();
        std::fs::write(&second, [2u8; 6]).unwrap();
        let mut writer = PackageWriter {
            root: root.clone(),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 10,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        writer.copy_file(&first, "first.dmp").unwrap();
        writer.copy_file(&second, "second.dmp").unwrap();
        assert!(writer.files.contains_key("first.dmp"));
        assert!(!writer.files.contains_key("second.dmp"));
        assert!(!root.join("second.dmp").exists());
        assert_eq!(writer.omitted, vec![("second.dmp".to_owned(), 6)]);
        let readme = package_readme(false, true, &writer.omitted, writer.omitted_count, 1);
        writer.write_text("README.txt", &readme).unwrap();
        let text = std::fs::read_to_string(root.join("README.txt")).unwrap();
        assert!(text.contains("Omitted to keep the package under 1 MiB"));
        assert!(text.contains("- second.dmp (6 bytes)"));
    }

    #[test]
    fn raw_text_is_bounded_and_oversized_dumps_are_omitted() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("pkg");
        let source_dir = temp.path().join("src");
        std::fs::create_dir_all(&source_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let text = source_dir.join("huge.txt");
        let mut report = b"REPORT-HEAD\n".to_vec();
        report.resize(MAX_TEXT_FILE_BYTES as usize + 4096, b'x');
        std::fs::write(&text, report).unwrap();
        let log = source_dir.join("huge.log");
        let mut log_bytes = Vec::with_capacity(MAX_TEXT_FILE_BYTES as usize + 4096);
        log_bytes.extend_from_slice(b"LOG-EARLIEST\n");
        let mut index = 0usize;
        while log_bytes.len() <= MAX_TEXT_FILE_BYTES as usize + 2048 {
            log_bytes
                .extend_from_slice(format!("line {index:08} padding-padding-padding\n").as_bytes());
            index += 1;
        }
        log_bytes.extend_from_slice(b"LOG-LATEST\n");
        std::fs::write(&log, log_bytes).unwrap();
        let dump = source_dir.join("oversized.dmp");
        let file = std::fs::File::create(&dump).unwrap();
        file.set_len(MAX_DUMP_FILE_BYTES + 1).unwrap();

        let mut writer = PackageWriter {
            root: root.clone(),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: MAX_PACKAGE_BYTES - PACKAGE_METADATA_RESERVE,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        writer.copy_file(&text, "crashes/huge.txt").unwrap();
        writer.copy_file(&log, "logs/huge.log").unwrap();
        writer.copy_file(&dump, "crashes/oversized.dmp").unwrap();

        let copied_text = std::fs::read(root.join("crashes/huge.txt")).unwrap();
        assert!(copied_text.len() <= MAX_TEXT_FILE_BYTES as usize);
        assert!(copied_text.starts_with(b"REPORT-HEAD\n"));
        assert!(String::from_utf8_lossy(&copied_text).ends_with("[diagnostics text truncated]\n"));
        let copied_log = std::fs::read(root.join("logs/huge.log")).unwrap();
        assert!(copied_log.len() <= MAX_TEXT_FILE_BYTES as usize);
        let log_text = String::from_utf8_lossy(&copied_log);
        assert!(
            log_text.starts_with("[diagnostics log head truncated]\n"),
            "{log_text:.80}"
        );
        assert!(log_text.ends_with("LOG-LATEST\n"), "{log_text:.80}");
        assert!(!log_text.contains("LOG-EARLIEST"));
        assert!(
            log_text
                .lines()
                .skip(1)
                .all(|line| line == "LOG-LATEST" || line.starts_with("line ")),
            "partial first line must be dropped"
        );
        assert!(!root.join("crashes/oversized.dmp").exists());
        assert_eq!(writer.omitted_count, 1);
    }

    #[test]
    fn current_main_crash_and_auxiliary_budgets_are_kept_in_the_package() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let crashes = log_dir.join("crashes");
        let make_run = |name: &str| {
            let dir = crashes.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("report.txt"),
                format!(
                    "run_id={name}\nstatus=crash\nevent=native-crash code=0xc0000005 addr=0x1 tid=1\n"
                ),
            )
            .unwrap();
        };
        let current = "ra2-20261224T100000Z-10";
        make_run(current);
        std::thread::sleep(std::time::Duration::from_millis(20));
        for index in 0..3 {
            make_run(&format!("ra2-20261224T11000{index}Z-{index}"));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        for index in 0..4 {
            make_run(&format!("map-picture-20261224T12000{index}Z-{index}"));
        }
        make_run("capture-20261224T120000Z-20");
        make_run("capture-20261224T120001Z-21");
        std::fs::write(
            log_dir.join("session.json"),
            format!(r#"{{"run_id":"{current}","clean":false}}"#),
        )
        .unwrap();
        let mut writer = PackageWriter {
            root: temp.path().join("pkg"),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 1_000_000,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        collect_crashes(&log_dir, &mut writer, ExportOptions::default()).unwrap();
        assert!(
            writer
                .files
                .contains_key(&format!("crashes/{current}/report.txt")),
            "the current main run survives newer helper and main directories"
        );
        let main_runs = writer
            .files
            .keys()
            .filter(|path| path.starts_with("crashes/ra2-") && path.ends_with("/report.txt"))
            .count();
        assert_eq!(main_runs, CRASH_RUN_LIMIT);
        let auxiliary_runs = writer
            .files
            .keys()
            .filter(|path| {
                (path.starts_with("crashes/map-picture-") || path.starts_with("crashes/capture-"))
                    && path.ends_with("/report.txt")
            })
            .count();
        assert_eq!(auxiliary_runs, AUX_CRASH_RUN_LIMIT);
    }

    #[test]
    fn clean_runs_and_current_session_do_not_evict_crash_directories() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let crashes = log_dir.join("crashes");
        let make_dir = |name: &str| {
            let dir = crashes.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        };
        let crash_runs = ["ra2-20261224T100000Z-1", "ra2-20261224T100001Z-2"];
        for name in crash_runs {
            let dir = make_dir(name);
            std::fs::write(
                dir.join("report.txt"),
                "status=crash\nevent=native-crash code=0xc0000005 addr=0x1 tid=1\n",
            )
            .unwrap();
        }
        let recovered_hang = "ra2-20261224T100002Z-3";
        let hang_dir = make_dir(recovered_hang);
        std::fs::write(
            hang_dir.join("report.txt"),
            "status=clean\nevent=clean-exit\n",
        )
        .unwrap();
        std::fs::write(hang_dir.join("signal.txt"), "").unwrap();
        std::fs::write(hang_dir.join("hang-1.txt"), "status=hang\n").unwrap();
        let auxiliary_crashes = [
            "capture-20261224T100000Z-4",
            "map-picture-20261224T100000Z-5",
        ];
        for name in auxiliary_crashes {
            let dir = make_dir(name);
            std::fs::write(dir.join("report.txt"), "status=crash\n").unwrap();
            std::fs::write(dir.join("minidump.dmp"), [1u8; 8]).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
        let current = "ra2-20261224T120000Z-10";
        let clean_main: Vec<String> = (0..4)
            .map(|index| format!("ra2-20261224T11000{index}Z-{index}"))
            .chain(std::iter::once(current.to_owned()))
            .collect();
        for name in &clean_main {
            let dir = make_dir(name);
            std::fs::write(dir.join("report.txt"), "status=clean\nevent=clean-exit\n").unwrap();
            // Normal launcher startup truncates signal.txt to an empty file.
            std::fs::write(dir.join("signal.txt"), "").unwrap();
        }
        let clean_aux: Vec<String> = (0..4)
            .map(|index| format!("map-picture-20261224T11000{index}Z-{index}"))
            .collect();
        for name in &clean_aux {
            let dir = make_dir(name);
            std::fs::write(dir.join("report.txt"), "status=clean\nevent=clean-exit\n").unwrap();
            std::fs::write(dir.join("signal.txt"), "").unwrap();
        }
        std::fs::write(
            log_dir.join("session.json"),
            format!(r#"{{"run_id":"{current}","clean":true}}"#),
        )
        .unwrap();
        let mut writer = PackageWriter {
            root: temp.path().join("pkg"),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 1_000_000,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        collect_crashes(&log_dir, &mut writer, ExportOptions::default()).unwrap();
        for name in crash_runs
            .into_iter()
            .chain(std::iter::once(recovered_hang))
            .chain(auxiliary_crashes)
        {
            assert!(
                writer
                    .files
                    .contains_key(&format!("crashes/{name}/report.txt")),
                "evidence directory {name} must survive newer clean runs"
            );
        }
        for name in clean_main.iter().chain(clean_aux.iter()) {
            assert!(
                !writer
                    .files
                    .keys()
                    .any(|path| path.starts_with(&format!("crashes/{name}/"))),
                "clean directory {name} must not occupy a crash budget"
            );
        }
        let main_runs = writer
            .files
            .keys()
            .filter(|path| path.starts_with("crashes/ra2-") && path.ends_with("/report.txt"))
            .count();
        assert_eq!(main_runs, CRASH_RUN_LIMIT);
        let auxiliary_runs = writer
            .files
            .keys()
            .filter(|path| {
                (path.starts_with("crashes/map-picture-") || path.starts_with("crashes/capture-"))
                    && path.ends_with("/report.txt")
            })
            .count();
        assert_eq!(auxiliary_runs, AUX_CRASH_RUN_LIMIT);
    }

    #[test]
    fn unclean_report_only_directory_is_exported() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let run = "ra2-20261224T100003Z-7";
        let dir = log_dir.join("crashes").join(run);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("report.txt"),
            "status=unclean\nevent=unclean-exit\n",
        )
        .unwrap();
        let mut writer = PackageWriter {
            root: temp.path().join("pkg"),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 1_000_000,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        collect_crashes(&log_dir, &mut writer, ExportOptions::default()).unwrap();
        assert!(
            writer
                .files
                .contains_key(&format!("crashes/{run}/report.txt")),
            "a report-only unclean session is crash evidence and must be exported"
        );
    }

    #[test]
    fn temporary_dump_files_are_never_exported_as_text() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let run = "ra2-20261224T100000Z-1";
        let dir = log_dir.join("crashes").join(run);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("report.txt"),
            "status=crash\nevent=native-crash code=0xc0000005\n",
        )
        .unwrap();
        std::fs::write(dir.join("signal.txt"), "event=native-crash\n").unwrap();
        std::fs::write(dir.join("hang-1.txt"), "status=hang\n").unwrap();
        std::fs::write(dir.join("minidump-fallback.dmp"), [5u8; 32]).unwrap();
        std::fs::write(dir.join("minidump.tmp"), [1u8; 64]).unwrap();
        std::fs::write(dir.join("minidump-helper.tmp"), [2u8; 64]).unwrap();
        std::fs::write(dir.join("hang-1-helper.tmp"), [3u8; 64]).unwrap();
        std::fs::write(dir.join("unknown.bin"), [4u8; 64]).unwrap();

        let make_writer = |name: &str| PackageWriter {
            root: temp.path().join(name),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 1_000_000,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        let mut text_only = make_writer("pkg-text");
        collect_crashes(
            &log_dir,
            &mut text_only,
            ExportOptions {
                include_replay: false,
                include_dumps: false,
            },
        )
        .unwrap();
        for required in ["report.txt", "signal.txt", "hang-1.txt"] {
            assert!(
                text_only
                    .files
                    .contains_key(&format!("crashes/{run}/{required}")),
                "{required} must be exported as redacted text"
            );
        }
        for omitted in [
            "minidump-fallback.dmp",
            "minidump.tmp",
            "minidump-helper.tmp",
            "hang-1-helper.tmp",
            "unknown.bin",
        ] {
            assert!(
                !text_only
                    .files
                    .contains_key(&format!("crashes/{run}/{omitted}")),
                "{omitted} must not be exported without dumps"
            );
        }

        let mut with_dumps = make_writer("pkg-dumps");
        collect_crashes(
            &log_dir,
            &mut with_dumps,
            ExportOptions {
                include_replay: false,
                include_dumps: true,
            },
        )
        .unwrap();
        assert!(
            with_dumps
                .files
                .contains_key(&format!("crashes/{run}/minidump-fallback.dmp"))
        );
        for omitted in [
            "minidump.tmp",
            "minidump-helper.tmp",
            "hang-1-helper.tmp",
            "unknown.bin",
        ] {
            assert!(
                !with_dumps
                    .files
                    .contains_key(&format!("crashes/{run}/{omitted}")),
                "temporary or unknown binary file {omitted} must never be exported"
            );
        }
    }

    #[test]
    fn crash_text_evidence_is_kept_before_minidumps_across_runs() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        for run in ["run-a", "run-b"] {
            let dir = log_dir.join("crashes").join(run);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("report.txt"), "0123456789").unwrap();
            std::fs::write(dir.join("minidump.dmp"), [7u8; 60]).unwrap();
        }
        let mut writer = PackageWriter {
            root: temp.path().join("pkg"),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 70,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        collect_crashes(&log_dir, &mut writer, ExportOptions::default()).unwrap();
        assert!(writer.files.contains_key("crashes/run-a/report.txt"));
        assert!(writer.files.contains_key("crashes/run-b/report.txt"));
        assert!(
            writer.omitted_count > 0,
            "at least one minidump exceeds the cap"
        );
    }

    #[test]
    fn hang_text_evidence_is_kept_before_hang_dumps() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let dir = log_dir.join("crashes/run-hang");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("report.txt"), "0123456789").unwrap();
        std::fs::write(dir.join("hang-1.txt"), "0123456789").unwrap();
        std::fs::write(dir.join("hang-1.dmp"), [7u8; 60]).unwrap();
        let mut writer = PackageWriter {
            root: temp.path().join("pkg"),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 25,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        collect_crashes(&log_dir, &mut writer, ExportOptions::default()).unwrap();
        assert!(writer.files.contains_key("crashes/run-hang/report.txt"));
        assert!(writer.files.contains_key("crashes/run-hang/hang-1.txt"));
        assert!(
            !writer.files.contains_key("crashes/run-hang/hang-1.dmp"),
            "hang dumps belong to the binary pass after text evidence"
        );
        assert!(writer.omitted_count > 0);
    }

    #[test]
    fn minidump_is_kept_before_hang_dumps_in_same_run() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let dir = log_dir.join("crashes/run-hang");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("report.txt"), "0123456789").unwrap();
        std::fs::write(dir.join("minidump.dmp"), [7u8; 60]).unwrap();
        std::fs::write(dir.join("hang-1.dmp"), [7u8; 60]).unwrap();
        let mut writer = PackageWriter {
            root: temp.path().join("pkg"),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 75,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        collect_crashes(&log_dir, &mut writer, ExportOptions::default()).unwrap();
        assert!(writer.files.contains_key("crashes/run-hang/report.txt"));
        assert!(writer.files.contains_key("crashes/run-hang/minidump.dmp"));
        assert!(
            !writer.files.contains_key("crashes/run-hang/hang-1.dmp"),
            "a real crash dump must be kept before optional hang dumps"
        );
        assert!(writer.omitted_count > 0);
    }

    #[test]
    fn fallback_minidump_is_kept_before_hang_dumps_in_same_run() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let dir = log_dir.join("crashes/run-hang");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("report.txt"), "0123456789").unwrap();
        std::fs::write(dir.join("minidump-fallback.dmp"), [7u8; 60]).unwrap();
        std::fs::write(dir.join("hang-1.dmp"), [7u8; 60]).unwrap();
        let mut writer = PackageWriter {
            root: temp.path().join("pkg"),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 75,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        collect_crashes(&log_dir, &mut writer, ExportOptions::default()).unwrap();
        assert!(writer.files.contains_key("crashes/run-hang/report.txt"));
        assert!(
            writer
                .files
                .contains_key("crashes/run-hang/minidump-fallback.dmp")
        );
        assert!(
            !writer.files.contains_key("crashes/run-hang/hang-1.dmp"),
            "a primary timeout fallback dump must be kept before optional hang dumps"
        );
        assert!(writer.omitted_count > 0);
    }

    #[test]
    fn export_can_omit_binary_dumps() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let crash_dir = log_dir.join("crashes/run-text-only");
        std::fs::create_dir_all(&crash_dir).unwrap();
        std::fs::write(crash_dir.join("report.txt"), "status=crash\n").unwrap();
        std::fs::write(crash_dir.join("minidump.dmp"), [7u8; 32]).unwrap();
        std::fs::write(crash_dir.join("hang-1.txt"), "status=hang\n").unwrap();
        std::fs::write(crash_dir.join("hang-1.dmp"), [7u8; 32]).unwrap();
        let out = temp.path().join("text-only");
        let report = export_diagnostics(
            &log_dir,
            Some(&out),
            ExportOptions {
                include_replay: false,
                include_dumps: false,
            },
        )
        .expect("export");
        assert!(
            report
                .files
                .contains(&"crashes/run-text-only/report.txt".to_owned())
        );
        assert!(
            report
                .files
                .contains(&"crashes/run-text-only/hang-1.txt".to_owned())
        );
        assert!(!report.files.iter().any(|file| file.ends_with(".dmp")));
        let readme = archive_text(&report.exported_to, "README.txt");
        assert!(readme.contains("--no-dumps"));
        assert!(readme.contains("omitted by request"));
    }

    #[test]
    fn export_collects_the_current_capture_log_stream() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let stream = "capture-20261224T112857Z-073-42";
        std::fs::write(log_dir.join(format!("{stream}.log")), "capture line\n").unwrap();
        std::fs::write(
            log_dir.join(format!("{stream}-emergency.log")),
            "capture emergency\n",
        )
        .unwrap();
        std::fs::write(
            log_dir.join(format!("{stream}-20261224T113000Z.log.gz")),
            b"not a gzip payload",
        )
        .unwrap();
        std::fs::write(log_dir.join("ra2.log"), "main line\n").unwrap();
        let mut writer = PackageWriter {
            root: temp.path().join("pkg"),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 1_000_000,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        let current = log_dir.join(format!("{stream}.log"));
        collect_logs(&log_dir, Some(&current), &mut writer).unwrap();
        assert!(writer.files.contains_key(&format!("logs/{stream}.log")));
        assert!(
            writer
                .files
                .contains_key(&format!("logs/{stream}-emergency.log"))
        );
        assert!(
            writer.files.contains_key(&format!(
                "logs/{stream}-20261224T113000Z.log.unavailable.txt"
            )),
            "undecodable archives are noted, not copied raw"
        );
        assert!(writer.files.contains_key("logs/ra2.log"));
        let streams = log_streams(Some(&log_dir.join("ra2.log")));
        assert_eq!(streams, vec!["ra2", "map-picture"]);
    }

    #[test]
    fn external_export_discovers_recent_capture_log_streams_without_a_logger() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let stream = "capture-20261224T112857Z-073-42";
        std::fs::write(log_dir.join(format!("{stream}.log")), "capture line\n").unwrap();
        std::fs::write(
            log_dir.join(format!("{stream}-emergency.log")),
            "capture emergency\n",
        )
        .unwrap();
        let helper = "map-picture-20261224T112857Z-42";
        std::fs::write(log_dir.join(format!("{helper}.log")), "helper line\n").unwrap();
        std::fs::write(
            log_dir.join(format!("{helper}-emergency.log")),
            "helper emergency\n",
        )
        .unwrap();
        std::fs::write(log_dir.join("ra2.log"), "main line\n").unwrap();
        let mut writer = PackageWriter {
            root: temp.path().join("pkg"),
            home: None,
            files: BTreeMap::new(),
            bytes: 0,
            limit: 1_000_000,
            omitted: Vec::new(),
            omitted_count: 0,
        };
        collect_logs(&log_dir, None, &mut writer).unwrap();
        assert!(writer.files.contains_key(&format!("logs/{stream}.log")));
        assert!(
            writer
                .files
                .contains_key(&format!("logs/{stream}-emergency.log"))
        );
        assert!(writer.files.contains_key(&format!("logs/{helper}.log")));
        assert!(
            writer
                .files
                .contains_key(&format!("logs/{helper}-emergency.log"))
        );
        assert!(writer.files.contains_key("logs/ra2.log"));
    }

    #[test]
    fn export_builds_redacted_package_with_expected_layout() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(log_dir.join("crashes/run-latest")).unwrap();
        std::fs::write(
            log_dir.join("ra2.log"),
            format!("line\n[{HOME}\\game] Authorization: Bearer secret-token\n"),
        )
        .unwrap();
        std::fs::write(
            log_dir.join("map-picture.log"),
            format!("helper\n[{HOME}\\game] token=helper-secret\n"),
        )
        .unwrap();
        std::fs::write(
            log_dir.join("map-picture-emergency.log"),
            "emergency helper line\n",
        )
        .unwrap();
        std::fs::write(
            log_dir.join("session.json"),
            format!(r#"{{"clean":false,"log":"{HOME_UNIX}/logs/ra2.log"}}"#),
        )
        .unwrap();
        std::fs::write(
            log_dir.join("crashes/run-latest/report.txt"),
            "run_id=run-latest\nsystem_events=pending\n",
        )
        .unwrap();
        std::fs::write(log_dir.join("crashes/run-latest/minidump.dmp"), [0u8, 1, 2]).unwrap();
        std::fs::write(
            temp.path().join("VERA.INI"),
            "[Audio]\nSoundVolume=0.5\n[VERA]\nPlayerName=Alice\n",
        )
        .unwrap();

        let out = temp.path().join("export");
        let report =
            export_diagnostics(&log_dir, Some(&out), ExportOptions::default()).expect("export");
        assert_eq!(
            report.exported_to,
            std::path::absolute(temp.path().join("export.zip")).unwrap()
        );
        assert!(report.exported_to.is_file());
        assert_eq!(
            report.size_bytes,
            std::fs::metadata(&report.exported_to).unwrap().len()
        );
        assert!(report.files.contains(&"logs/ra2.log".to_owned()));
        assert!(report.files.contains(&"logs/session.json".to_owned()));
        assert!(
            report
                .files
                .contains(&"crashes/run-latest/report.txt".to_owned())
        );
        assert!(
            report
                .files
                .contains(&"crashes/run-latest/minidump.dmp".to_owned())
        );
        assert!(report.files.contains(&"environment.txt".to_owned()));
        assert!(report.files.contains(&"settings-summary.txt".to_owned()));
        assert!(report.files.contains(&"README.txt".to_owned()));
        let mut expected_names = report.files.clone();
        expected_names.sort();
        assert_eq!(archive_names(&report.exported_to), expected_names);
        let copied_log = archive_text(&report.exported_to, "logs/ra2.log");
        assert!(!copied_log.contains("secret-token"));
        assert!(copied_log.contains("Authorization: <redacted>"));
        assert!(report.files.contains(&"logs/map-picture.log".to_owned()));
        assert!(
            report
                .files
                .contains(&"logs/map-picture-emergency.log".to_owned())
        );
        let copied_helper = archive_text(&report.exported_to, "logs/map-picture.log");
        assert!(!copied_helper.contains("helper-secret"));
        assert!(copied_helper.contains("<redacted>"));
        let copied_session = archive_text(&report.exported_to, "logs/session.json");
        assert!(!copied_session.contains(HOME_UNIX));
        let settings = archive_text(&report.exported_to, "settings-summary.txt");
        assert!(settings.contains("SoundVolume=0.5"));
        assert!(!settings.contains("PlayerName"));
        let json = export_report_json(&report);
        assert!(json.starts_with("{\"exported_to\""));
        assert!(json.contains("\"files\""));
        assert!(json.contains("\"size_bytes\""));
        assert!(report.size_bytes > 0);
    }

    #[test]
    fn export_includes_gzip_archives_and_replay_only_when_asked() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let archive = log_dir.join("ra2-2026-12-24_10-00-00.log.gz");
        let mut encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&archive).unwrap(),
            flate2::Compression::default(),
        );
        use std::io::Write;
        encoder
            .write_all(format!("archived {HOME}\\x\n").as_bytes())
            .unwrap();
        encoder.finish().unwrap();
        let replay = temp.path().join("replays/match.rep");
        std::fs::create_dir_all(replay.parent().unwrap()).unwrap();
        std::fs::write(&replay, b"REPLAYDATA").unwrap();
        std::fs::write(log_dir.join("replay.txt"), "replay=replays/match.rep\n").unwrap();

        let out1 = temp.path().join("out1");
        let report1 =
            export_diagnostics(&log_dir, Some(&out1), ExportOptions::default()).expect("export");
        assert!(
            report1
                .files
                .contains(&"logs/ra2-2026-12-24_10-00-00.log".to_owned())
        );
        assert!(
            !report1
                .files
                .iter()
                .any(|file| file.starts_with("replays/"))
        );
        let archived = archive_text(&report1.exported_to, "logs/ra2-2026-12-24_10-00-00.log");
        assert!(!archived.contains("Alice"));

        let out2 = temp.path().join("out2");
        let report2 = export_diagnostics(
            &log_dir,
            Some(&out2),
            ExportOptions {
                include_replay: true,
                ..ExportOptions::default()
            },
        )
        .expect("export");
        assert!(report2.files.contains(&"replays/match.rep".to_owned()));
        assert_eq!(
            archive_bytes(&report2.exported_to, "replays/match.rep"),
            b"REPLAYDATA"
        );
    }

    #[test]
    fn export_includes_packed_vrep_replay() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let replays = temp.path().join("replays");
        std::fs::create_dir_all(&replays).unwrap();
        let relative = "replays/replay_tick42_1760000000.vrep";
        std::fs::write(temp.path().join(relative), b"PACKEDVREP").unwrap();
        std::fs::write(log_dir.join("replay.txt"), format!("replay={relative}\n")).unwrap();

        let report = export_diagnostics(
            &log_dir,
            Some(&temp.path().join("out")),
            ExportOptions {
                include_replay: true,
                include_dumps: false,
            },
        )
        .expect("export");
        assert!(
            report.files.contains(&relative.to_owned()),
            "{:?}",
            report.files
        );
        assert_eq!(archive_bytes(&report.exported_to, relative), b"PACKEDVREP");
    }

    #[test]
    fn oversized_replay_file_is_omitted_and_documented() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let replays = temp.path().join("replays");
        std::fs::create_dir_all(&replays).unwrap();
        let replay = replays.join("huge.rep");
        let file = std::fs::File::create(&replay).unwrap();
        file.set_len(MAX_REPLAY_FILE_BYTES + 1).unwrap();
        std::fs::write(log_dir.join("replay.txt"), "replay=replays/huge.rep\n").unwrap();

        let report = export_diagnostics(
            &log_dir,
            Some(&temp.path().join("out")),
            ExportOptions {
                include_replay: true,
                include_dumps: false,
            },
        )
        .expect("export");
        assert!(
            !report.files.iter().any(|file| file.starts_with("replays/")),
            "{:?}",
            report.files
        );
        let readme = archive_text(&report.exported_to, "README.txt");
        let replay_mib = MAX_REPLAY_FILE_BYTES / (1024 * 1024);
        assert!(
            readme.contains(&format!("up to {replay_mib} MiB per file")),
            "{readme}"
        );
        assert!(readme.contains("replays/huge.rep"), "{readme}");
        assert!(
            readme.contains("Live .log files larger than 8 MiB"),
            "{readme}"
        );
    }

    #[test]
    fn gzip_tail_drops_only_a_partial_first_line() {
        use std::io::Write;
        let temp = tempfile::tempdir().expect("temp dir");
        let write_gzip = |name: &str, text: &str| {
            let path = temp.path().join(name);
            let mut encoder = flate2::write::GzEncoder::new(
                std::fs::File::create(&path).unwrap(),
                flate2::Compression::fast(),
            );
            encoder.write_all(text.as_bytes()).unwrap();
            encoder.finish().unwrap();
            path
        };

        let boundary = write_gzip("boundary.log.gz", "line-0\nline-1\nline-2\nline-3\n");
        assert_eq!(
            read_gzip_text_tail(&boundary, 14).as_deref(),
            Some("line-2\nline-3\n"),
            "a cut right after a newline keeps the whole first line"
        );

        let midline = write_gzip("midline.log.gz", "line-0\nline-1\nline-2\n");
        assert_eq!(
            read_gzip_text_tail(&midline, 10).as_deref(),
            Some("line-2\n"),
            "a cut inside a line drops only that partial line"
        );
    }

    #[test]
    fn gzip_tail_bounds_total_decoded_work_not_only_kept_tail() {
        use std::io::Write;
        let temp = tempfile::tempdir().expect("temp dir");
        let archive = temp.path().join("bomb.log.gz");
        let mut encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
        let block = vec![b'a'; 64 * 1024];
        for _ in 0..8 {
            encoder.write_all(&block).unwrap();
        }
        encoder.finish().unwrap();
        assert_eq!(
            read_gzip_text_tail_with_work_limit(&archive, 1024, 128 * 1024),
            None,
            "decoded work beyond the cap must be rejected even when the kept tail stays small"
        );
        assert!(
            read_gzip_text_tail_with_work_limit(&archive, 1024, 512 * 1024).is_some(),
            "a stream at the decoded work cap remains readable"
        );
    }

    #[test]
    fn large_gzip_archive_is_exported_as_a_redacted_tail() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let archive = log_dir.join("ra2-2026-12-25_10-00-00.log.gz");
        let mut encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
        use std::io::Write;
        encoder
            .write_all(format!("early Authorization: Bearer leak-early {HOME}\\x\n").as_bytes())
            .unwrap();
        let chunk = vec![b'a'; 60 * 1024];
        let total = MAX_TEXT_FILE_BYTES as usize + 128 * 1024;
        let mut written = 0usize;
        while written < total {
            encoder.write_all(&chunk).unwrap();
            encoder.write_all(b"\n").unwrap();
            written += chunk.len() + 1;
        }
        encoder
            .write_all(format!("tail-marker {HOME}\\latest.log\n").as_bytes())
            .unwrap();
        encoder.finish().unwrap();

        let out = temp.path().join("out");
        let report =
            export_diagnostics(&log_dir, Some(&out), ExportOptions::default()).expect("export");
        let exported = "logs/ra2-2026-12-25_10-00-00.log";
        assert!(
            report.files.contains(&exported.to_owned()),
            "{:?}",
            report.files
        );
        assert!(
            !report
                .files
                .iter()
                .any(|file| file.ends_with(".log.unavailable.txt"))
        );
        let text = archive_text(&report.exported_to, exported);
        assert!(
            text.contains("tail-marker ~\\latest.log"),
            "{}",
            &text[text.len().saturating_sub(200)..]
        );
        assert!(!text.contains("leak-early"));
        assert!(!text.contains("Alice"));
        assert!(!text.contains("Authorization: Bearer"));
    }

    #[test]
    fn replay_reference_outside_game_replays_is_refused() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let replays = temp.path().join("replays");
        std::fs::create_dir_all(&replays).unwrap();
        let outside = temp.path().join("secret.rep");
        std::fs::write(&outside, b"SECRET-OUTSIDE").unwrap();
        std::fs::write(replays.join("notes.txt"), b"NOT-REPLAY").unwrap();
        std::fs::write(replays.join("good.rep"), b"GOOD-REPLAY").unwrap();

        for reference in [
            outside.display().to_string(),
            format!(
                "replays/../{}",
                outside.file_name().unwrap().to_string_lossy()
            ),
            "replays/notes.txt".to_owned(),
        ] {
            std::fs::write(log_dir.join("replay.txt"), format!("replay={reference}\n")).unwrap();
            let out = temp.path().join(format!(
                "out-{}",
                reference.replace([':', '\\', '/', '.'], "_")
            ));
            let report = export_diagnostics(
                &log_dir,
                Some(&out),
                ExportOptions {
                    include_replay: true,
                    ..ExportOptions::default()
                },
            )
            .expect("export");
            assert!(
                !report.files.iter().any(|file| file.starts_with("replays/")),
                "reference {reference:?} must not be exported: {:?}",
                report.files
            );
        }

        std::fs::write(log_dir.join("replay.txt"), "replay=replays/good.rep\n").unwrap();
        let out = temp.path().join("out-good");
        let report = export_diagnostics(
            &log_dir,
            Some(&out),
            ExportOptions {
                include_replay: true,
                ..ExportOptions::default()
            },
        )
        .expect("export");
        assert!(report.files.contains(&"replays/good.rep".to_owned()));
        assert_eq!(
            archive_bytes(&report.exported_to, "replays/good.rep"),
            b"GOOD-REPLAY"
        );

        #[cfg(unix)]
        {
            let link = replays.join("link.rep");
            std::os::unix::fs::symlink(replays.join("good.rep"), &link).unwrap();
            std::fs::write(log_dir.join("replay.txt"), "replay=replays/link.rep\n").unwrap();
            let out = temp.path().join("out-symlink");
            let report = export_diagnostics(
                &log_dir,
                Some(&out),
                ExportOptions {
                    include_replay: true,
                    ..ExportOptions::default()
                },
            )
            .expect("export");
            assert!(
                !report.files.iter().any(|file| file.starts_with("replays/")),
                "symlinked replay references must be refused: {:?}",
                report.files
            );
            let _ = &link;
        }
    }

    #[test]
    fn unreadable_gzip_archives_are_not_copied_unredacted() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let archive = log_dir.join("ra2-2026-12-24_11-00-00.log.gz");
        std::fs::write(
            &archive,
            format!("not gzip {HOME} Authorization: Bearer leak-token\n"),
        )
        .unwrap();

        let out = temp.path().join("out");
        let report =
            export_diagnostics(&log_dir, Some(&out), ExportOptions::default()).expect("export");
        assert!(
            report
                .files
                .contains(&"logs/ra2-2026-12-24_11-00-00.log.unavailable.txt".to_owned())
        );
        assert!(!report.files.iter().any(|file| file.ends_with(".log.gz")));
        let note = archive_text(
            &report.exported_to,
            "logs/ra2-2026-12-24_11-00-00.log.unavailable.txt",
        );
        assert!(note.contains("could not be decoded"));
        assert!(!note.contains("Alice"));
        assert!(!note.contains("leak-token"));
    }

    #[test]
    fn missing_log_directory_is_an_error() {
        let temp = tempfile::tempdir().expect("temp dir");
        let error = export_diagnostics(&temp.path().join("nope"), None, ExportOptions::default())
            .unwrap_err();
        assert!(error.contains("log directory does not exist"));
    }

    #[test]
    fn default_export_is_a_zip_in_logs_and_cleans_its_staging_directory() {
        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        std::fs::write(log_dir.join("ra2.log"), "line\n").unwrap();
        let report = export_diagnostics(&log_dir, None, ExportOptions::default()).expect("export");
        assert_eq!(report.exported_to.parent(), Some(log_dir.as_path()));
        let name = report.exported_to.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("diagnostics-"));
        assert!(name.ends_with(".zip"));
        assert!(report.exported_to.is_file());
        assert_eq!(
            std::fs::metadata(&report.exported_to).unwrap().len(),
            report.size_bytes
        );
        assert!(archive_names(&report.exported_to).contains(&"logs/ra2.log".to_owned()));
        let leftovers: Vec<_> = std::fs::read_dir(&log_dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .filter(|name| {
                name.to_str()
                    .is_some_and(|name| name.starts_with(".vera20k-diagnostics-"))
            })
            .collect();
        assert!(leftovers.is_empty(), "staging directory was not removed");
    }

    #[test]
    fn failed_archive_write_keeps_existing_diagnostics_zip() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("payload");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("keep.txt"), b"fresh").unwrap();
        let archive = temp.path().join("diagnostics.zip");
        std::fs::write(&archive, b"previous-archive").unwrap();

        let error = write_zip_archive_atomic(&root, &archive, &["missing.txt".to_owned()])
            .expect_err("missing payload must fail");
        assert!(error.contains("missing.txt"), "{error}");
        assert_eq!(
            std::fs::read(&archive).unwrap(),
            b"previous-archive",
            "a failed export must leave the previous archive untouched"
        );

        let size = write_zip_archive_atomic(&root, &archive, &["keep.txt".to_owned()])
            .expect("archive write");
        assert_eq!(size, std::fs::metadata(&archive).unwrap().len());
        assert_eq!(archive_bytes(&archive, "keep.txt"), b"fresh");
        let leftovers: Vec<_> = std::fs::read_dir(temp.path())
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .filter(|name| {
                name.to_str()
                    .is_some_and(|name| name.starts_with(".vera20k-diagnostics-archive-"))
            })
            .collect();
        assert!(leftovers.is_empty(), "temporary archive was not removed");
    }

    #[cfg(unix)]
    #[test]
    fn export_refuses_symlinked_logs_sessions_ini_and_crash_runs() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        std::fs::create_dir_all(log_dir.join("crashes")).unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();

        let outside_log = outside.join("secret.log");
        std::fs::write(&outside_log, "OUTSIDE-LOG-SECRET\n").unwrap();
        symlink(&outside_log, log_dir.join("ra2.log")).unwrap();
        symlink(&outside_log, log_dir.join("capture-20261226T000000Z-1.log")).unwrap();
        symlink(&outside_log, log_dir.join("ra2-20261226T000000Z.log.gz")).unwrap();

        let outside_session = outside.join("session.json");
        std::fs::write(&outside_session, r#"{"run_id":"outside-session"}"#).unwrap();
        symlink(&outside_session, log_dir.join("session.json")).unwrap();
        symlink(
            &outside_session,
            log_dir.join("capture-20261226T000000Z-1-session.json"),
        )
        .unwrap();

        let outside_ini = outside.join("VERA.INI");
        std::fs::write(&outside_ini, "[Video]\nOutsideSecret=INI-OUTSIDE-SECRET\n").unwrap();
        symlink(&outside_ini, temp.path().join("VERA.INI")).unwrap();

        let outside_run = outside.join("run");
        std::fs::create_dir_all(&outside_run).unwrap();
        std::fs::write(
            outside_run.join("report.txt"),
            "status=crash\nevent=native-crash\nOUTSIDE-CRASH-SECRET\n",
        )
        .unwrap();
        symlink(&outside_run, log_dir.join("crashes/outside-run")).unwrap();

        let report = export_diagnostics(
            &log_dir,
            Some(&temp.path().join("out")),
            ExportOptions {
                include_replay: true,
                include_dumps: true,
            },
        )
        .expect("export");
        for forbidden in [
            "logs/ra2.log",
            "logs/capture-20261226T000000Z-1.log",
            "logs/session.json",
            "logs/capture-20261226T000000Z-1-session.json",
            "logs/ra2-20261226T000000Z.log.gz",
            "logs/ra2-20261226T000000Z.log.unavailable.txt",
        ] {
            assert!(
                !report.files.iter().any(|file| file == forbidden),
                "{forbidden} must not be exported: {:?}",
                report.files
            );
        }
        assert!(
            !report
                .files
                .iter()
                .any(|file| file.starts_with("crashes/outside-run")),
            "symlinked crash directory must not be exported: {:?}",
            report.files
        );
        for file in &report.files {
            let bytes = archive_bytes(&report.exported_to, file);
            let text = String::from_utf8_lossy(&bytes);
            assert!(
                !text.contains("OUTSIDE-LOG-SECRET")
                    && !text.contains("INI-OUTSIDE-SECRET")
                    && !text.contains("OUTSIDE-CRASH-SECRET")
                    && !text.contains("outside-session"),
                "symlink target leaked through {file}"
            );
        }

        let linked_log_dir = temp.path().join("logs-link");
        symlink(&log_dir, &linked_log_dir).unwrap();
        let error = export_diagnostics(&linked_log_dir, None, ExportOptions::default())
            .expect_err("symlinked log directory must be refused");
        assert!(error.contains("symbolic link"), "{error}");
    }

    #[cfg(windows)]
    #[test]
    fn export_skips_windows_junctions_instead_of_failing_the_package() {
        fn junction(link: &Path, target: &Path) {
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J failed");
        }

        let temp = tempfile::tempdir().expect("temp dir");
        let log_dir = temp.path().join("logs");
        let run = log_dir.join("crashes").join("real-run");
        std::fs::create_dir_all(&run).unwrap();
        std::fs::write(
            run.join("report.txt"),
            "status=crash\nevent=native-crash\nreal report\n",
        )
        .unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "JUNCTION-OUTSIDE-SECRET\n").unwrap();
        std::fs::write(
            outside.join("report.txt"),
            "status=crash\nevent=native-crash\nOUTSIDE-CRASH-SECRET\n",
        )
        .unwrap();
        let nested_link = run.join("linked");
        let crash_link = log_dir.join("crashes").join("outside-run");
        junction(&nested_link, &outside);
        junction(&crash_link, &outside);

        let report = export_diagnostics(
            &log_dir,
            Some(&temp.path().join("out")),
            ExportOptions {
                include_replay: true,
                include_dumps: true,
            },
        )
        .expect("junctions inside the log tree must not fail the whole export");
        assert!(
            report
                .files
                .iter()
                .any(|file| file == "crashes/real-run/report.txt"),
            "real crash report missing: {:?}",
            report.files
        );
        assert!(
            !report
                .files
                .iter()
                .any(|file| file.starts_with("crashes/outside-run") || file.contains("/linked/")),
            "junction targets must not be exported: {:?}",
            report.files
        );
        for file in &report.files {
            let bytes = archive_bytes(&report.exported_to, file);
            let text = String::from_utf8_lossy(&bytes);
            assert!(
                !text.contains("JUNCTION-OUTSIDE-SECRET") && !text.contains("OUTSIDE-CRASH-SECRET"),
                "junction target leaked through {file}"
            );
        }
        let _ = std::fs::remove_dir(&nested_link);
        let _ = std::fs::remove_dir(&crash_link);
    }
}
