//! Recent OS events around a crash or a GPU device loss.
//!
//! Collection runs on a short-lived background thread and always writes a
//! self-describing `system.txt`: either matching events or an explicit
//! `unavailable` / `no matching events` reason. The header's query window is
//! UTC; `time_zone` says whether event timestamps are UTC or local, and
//! local-time fallbacks describe the timestamp handling in `note`.

#[cfg(any(target_os = "linux", test))]
use std::io::Read;
#[cfg(any(target_os = "linux", test))]
use std::io::{Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
use std::time::Instant;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::SystemEventRequest;

const EVENT_LIMIT: usize = 200;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
const QUERY_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
const PIPE_READER_WAIT: Duration = Duration::from_millis(500);
#[cfg(any(windows, test))]
const MAX_EVENT_CHARS: usize = 400;

static CURRENT_RUN_REQUESTED: AtomicBool = AtomicBool::new(false);

/// A normalized batch returned by the platform query.
#[derive(Debug, Clone)]
pub(crate) struct SystemEventBatch {
    pub source: String,
    pub events: Vec<String>,
    pub truncated: bool,
    /// Time zone of the timestamp prefix in `events`.
    pub time_zone: &'static str,
    /// Extra header note for fallbacks whose timestamps cannot be normalized.
    pub note: Option<String>,
}

impl Default for SystemEventBatch {
    fn default() -> Self {
        Self {
            source: String::new(),
            events: Vec::new(),
            truncated: false,
            time_zone: "UTC",
            note: None,
        }
    }
}

impl SystemEventBatch {
    fn bounded(mut self) -> Self {
        if self.events.len() > EVENT_LIMIT {
            let keep_from = self.events.len() - EVENT_LIMIT;
            self.events.drain(..keep_from);
            self.truncated = true;
        }
        self
    }
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn utc_iso(epoch_secs: u64) -> String {
    crate::util::logging::utc_timestamp(UNIX_EPOCH + Duration::from_secs(epoch_secs))
}

/// Collect in the background and patch the crash report's `system_events=`
/// line. The background thread is named like the other service threads.
pub fn spawn_system_event_collection(request: SystemEventRequest) {
    let failure_request = request.clone();
    let thread_name = format!("diagnostics-{}", request.run_id);
    let spawned = std::thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            let result = query_platform(request.window_start, request.window_end);
            finish_system_event_collection(&request, result, unix_now());
        });
    if let Err(error) = spawned {
        record_collection_start_failure(&failure_request, &error);
    }
}

fn finish_system_event_collection(
    request: &SystemEventRequest,
    result: Result<SystemEventBatch, String>,
    collected_at: u64,
) {
    let (text, status, summary) = format_system_report(request, result, collected_at);
    let system_path = request.crash_dir.join("system.txt");
    let (status, summary) = match crate::util::crash::write_text_file(
        &request.crash_dir,
        "system.txt",
        text.as_bytes(),
    ) {
        Ok(()) => (status, summary),
        Err(error) => {
            log::warn!(
                target: "diagnostics",
                "could not write {}: {error}",
                system_path.display()
            );
            system_write_failure(&format!("could not write system.txt: {error}"))
        }
    };
    update_report(&request.crash_dir, &status, &summary);
}

fn system_write_failure(reason: &str) -> (String, String) {
    let reason = truncate_chars(&collapse_whitespace(reason), 160);
    (format!("system_events=unavailable reason={reason}"), reason)
}

fn record_collection_start_failure(request: &SystemEventRequest, error: &dyn std::fmt::Display) {
    let reason = format!("could not start system-event collection thread: {error}");
    let (text, status, summary) = format_system_report(request, Err(reason.clone()), unix_now());
    let system_path = request.crash_dir.join("system.txt");
    let (status, summary) = match crate::util::crash::write_text_file(
        &request.crash_dir,
        "system.txt",
        text.as_bytes(),
    ) {
        Ok(()) => (status, summary),
        Err(error) => {
            log::warn!(
                target: "diagnostics",
                "could not write {}: {error}",
                system_path.display()
            );
            system_write_failure(&format!("{reason}; could not write system.txt: {error}"))
        }
    };
    update_report(&request.crash_dir, &status, &summary);
    if crate::util::crash::crash_directory().as_deref() == Some(request.crash_dir.as_path()) {
        CURRENT_RUN_REQUESTED.store(false, Ordering::Release);
    }
    log::warn!(target: "diagnostics", "could not start system-event collection: {error}");
}

/// Collect system events for the currently running session when the GPU
/// device is lost. Only the first request per process does work.
pub fn request_system_events_for_current_run(trigger: &str) {
    if CURRENT_RUN_REQUESTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(crash_dir) = crate::util::crash::crash_directory() else {
        CURRENT_RUN_REQUESTED.store(false, Ordering::Release);
        return;
    };
    let Some(run_id) = crash_dir
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
    else {
        CURRENT_RUN_REQUESTED.store(false, Ordering::Release);
        return;
    };
    let now = unix_now();
    spawn_system_event_collection(SystemEventRequest {
        run_id,
        crash_dir,
        trigger: trigger.to_owned(),
        window_start: now.saturating_sub(60),
        window_end: now.saturating_add(30),
    });
}

/// Patch a completed run's report, or append to the live run's report. The
/// live run may crash while this background query finishes; rewriting its
/// report could truncate crash lines appended by the native handler.
fn update_report(crash_dir: &Path, status: &str, summary: &str) {
    let is_current_run = crate::util::crash::crash_directory().as_deref() == Some(crash_dir);
    crate::util::crash::with_report_lock(crash_dir, || {
        if is_current_run {
            append_report_lines(crash_dir, status, summary);
        } else {
            update_report_locked(crash_dir, status, summary);
        }
    });
}

fn append_report_lines(crash_dir: &Path, status: &str, summary: &str) {
    let status = collapse_whitespace(status);
    let summary = collapse_whitespace(summary);
    // The live report already owns `status=` and `system_events=pending`.
    // Append system-event completion under a distinct key so a native crash
    // that appends `status=crash` concurrently never competes with a second
    // status line or duplicate `system_events=` field.
    let collection = status
        .strip_prefix("system_events=")
        .unwrap_or(status.as_str());
    crate::util::crash::record_live_system_events(collection, &summary);
    let mut text = String::with_capacity(collection.len() + summary.len() + 40);
    text.push_str("system_collection=");
    text.push_str(collection);
    text.push('\n');
    text.push_str("system_summary=");
    text.push_str(&summary);
    text.push('\n');
    if let Err(error) =
        crate::util::crash::append_text_file(crash_dir, "report.txt", text.as_bytes())
    {
        log::warn!(
            target: "diagnostics",
            "could not update {}: {error}",
            crash_dir.join("report.txt").display()
        );
    }
}

fn update_report_locked(crash_dir: &Path, status: &str, summary: &str) {
    let status = collapse_whitespace(status);
    let summary = collapse_whitespace(summary);
    let report_path = crash_dir.join("report.txt");
    let existing = match crate::util::crash::read_text_file(crash_dir, "report.txt") {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            log::warn!(
                target: "diagnostics",
                "could not read {}: {error}",
                report_path.display()
            );
            return;
        }
    };
    let mut output = String::with_capacity(existing.len() + status.len() + summary.len() + 48);
    let mut replaced = false;
    let mut had_summary = false;
    for line in existing.lines() {
        if line.starts_with("system_events=") || line.starts_with("system_collection=") {
            if !replaced {
                output.push_str(&status);
                output.push('\n');
                replaced = true;
            }
            continue;
        }
        if line.starts_with("system_summary=") {
            if !had_summary {
                output.push_str("system_summary=");
                output.push_str(&summary);
                output.push('\n');
                had_summary = true;
            }
            continue;
        }
        output.push_str(line);
        output.push('\n');
    }
    if !replaced {
        output.push_str(&status);
        output.push('\n');
    }
    if !had_summary {
        output.push_str("system_summary=");
        output.push_str(&summary);
        output.push('\n');
    }
    if let Err(error) =
        crate::util::crash::write_text_file(crash_dir, "report.txt", output.as_bytes())
    {
        log::warn!(
            target: "diagnostics",
            "could not write {}: {error}",
            report_path.display()
        );
    }
}

pub(crate) fn format_system_report(
    request: &SystemEventRequest,
    result: Result<SystemEventBatch, String>,
    collected_at: u64,
) -> (String, String, String) {
    let mut text = String::new();
    text.push_str("VERA20k system events\n");
    let (ok, source, events, truncated, time_zone, note) = match result {
        Ok(batch) => {
            let batch = batch.bounded();
            (
                true,
                batch.source,
                batch.events,
                batch.truncated,
                batch.time_zone,
                batch.note,
            )
        }
        Err(reason) => (
            false,
            "none".to_owned(),
            Vec::new(),
            false,
            "UTC",
            Some(reason),
        ),
    };
    let source = collapse_whitespace(&source);
    let time_zone = collapse_whitespace(&time_zone);
    let note = note
        .as_deref()
        .map(collapse_whitespace)
        .filter(|note| !note.is_empty());
    let run_id = collapse_whitespace(&request.run_id);
    let trigger = collapse_whitespace(&request.trigger);
    text.push_str(&format!(
        "status={}\n",
        if ok { "ok" } else { "unavailable" }
    ));
    if !ok {
        text.push_str(&format!(
            "reason={}\n",
            note.as_deref().unwrap_or("unknown")
        ));
    }
    text.push_str(&format!("run_id={run_id}\n"));
    text.push_str(&format!("trigger={trigger}\n"));
    text.push_str(&format!(
        "window_start_utc={}\n",
        utc_iso(request.window_start)
    ));
    text.push_str(&format!("window_end_utc={}\n", utc_iso(request.window_end)));
    text.push_str(&format!("collected_at_utc={}\n", utc_iso(collected_at)));
    text.push_str(&format!("source={source}\n"));
    text.push_str(&format!("time_zone={time_zone}\n"));
    text.push_str(&format!("event_limit={EVENT_LIMIT}\n"));
    text.push_str(&format!("events={}\n", events.len()));
    text.push_str(&format!("truncated={truncated}\n"));
    if ok && let Some(note) = note.as_deref() {
        text.push_str(&format!("note={note}\n"));
    }
    text.push_str(&format!("no_matching_events={}\n", ok && events.is_empty()));
    if ok && !events.is_empty() {
        for event in &events {
            text.push_str(event);
            text.push('\n');
        }
    } else if ok {
        text.push_str("no matching events in the query window\n");
    } else {
        text.push_str("system events unavailable; see reason above\n");
    }

    let (status, summary) = if ok {
        let summary = events.first().map_or_else(
            || "no matching events".to_owned(),
            |first| truncate_chars(&collapse_whitespace(first), 160),
        );
        let status = format!(
            "system_events=written source={source} events={} see system.txt",
            events.len()
        );
        (status, summary)
    } else {
        let reason = note.as_deref().unwrap_or("unknown");
        (
            format!("system_events=unavailable reason={reason}"),
            truncate_chars(reason, 160),
        )
    };
    (text, status, summary)
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(any(windows, test))]
fn decode_xml_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            rest = "";
            break;
        };
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    let out = out
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    collapse_whitespace(&out)
}

#[cfg(any(windows, test))]
fn attribute_value(xml: &str, tag_prefix: &str, attribute: &str) -> Option<String> {
    let tag_start = xml.find(tag_prefix)?;
    let tag_rest = &xml[tag_start + tag_prefix.len()..];
    let mut tag_end = tag_rest.find('>').unwrap_or(tag_rest.len()).min(2048);
    while !tag_rest.is_char_boundary(tag_end) {
        tag_end -= 1;
    }
    let header = &tag_rest[..tag_end];
    let upper_header = header.to_ascii_lowercase();
    let needle = format!("{}=", attribute.to_ascii_lowercase());
    // Attribute names are separated by whitespace; matching the suffix of a
    // longer attribute such as `EventSourceName` would read the wrong value.
    let pos = upper_header.match_indices(&needle).find_map(|(pos, _)| {
        (pos == 0 || header.as_bytes()[pos - 1].is_ascii_whitespace()).then_some(pos)
    })?;
    let after = &header[pos + needle.len()..];
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let value = &after[1..];
    let end = value.find(quote)?;
    Some(decode_xml_text(&value[..end]))
}

#[cfg(any(windows, test))]
fn element_text(xml: &str, element: &str) -> Option<String> {
    let open = format!("<{element}");
    let close = format!("</{element}>");
    let start = xml.find(&open)?;
    let open_end = xml[start..].find('>')? + start + 1;
    let end = xml[open_end..].find(&close)? + open_end;
    let value = decode_xml_text(&xml[open_end..end]);
    (!value.is_empty()).then_some(value)
}

#[cfg(any(windows, test))]
fn event_data_values(xml: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut rest = xml;
    loop {
        let Some(start) = rest.find("<Data>") else {
            break;
        };
        let body = &rest[start + "<Data>".len()..];
        let Some(end) = body.find("</Data>") else {
            break;
        };
        let value = decode_xml_text(&body[..end]);
        if !value.is_empty() {
            values.push(value);
        }
        rest = &body[end + "</Data>".len()..];
    }
    if values.is_empty() {
        // Some providers emit `<Data Name="...">value</Data>`.
        let mut rest = xml;
        while let Some(start) = rest.find("<Data ") {
            let Some(tag_end_rel) = rest[start..].find('>') else {
                break;
            };
            let open_end = start + tag_end_rel + 1;
            let body = &rest[open_end..];
            let Some(end) = body.find("</Data>") else {
                break;
            };
            let value = decode_xml_text(&body[..end]);
            if !value.is_empty() {
                values.push(value);
            }
            rest = &body[end + "</Data>".len()..];
        }
    }
    values
}

/// Turn one Event Log XML fragment into a stable, single-line UTC entry.
#[cfg(any(windows, test))]
pub(crate) fn parse_event_xml(xml: &str) -> Option<String> {
    let provider = attribute_value(xml, "<Provider", "Name");
    let time = attribute_value(xml, "<TimeCreated", "SystemTime");
    let event_id = element_text(xml, "EventID");
    if provider.is_none() && time.is_none() && event_id.is_none() {
        return None;
    }
    let mut message = event_data_values(xml).join(" ");
    if message.chars().count() > MAX_EVENT_CHARS {
        message = truncate_chars(&message, MAX_EVENT_CHARS);
    }
    let mut line = format!(
        "{} provider={} event_id={}",
        time.unwrap_or_else(|| "unknown-time".to_owned()),
        provider.unwrap_or_else(|| "unknown-provider".to_owned()),
        event_id.unwrap_or_else(|| "0".to_owned()),
    );
    if !message.is_empty() {
        line.push(' ');
        line.push_str(&message);
    }
    Some(line)
}

#[cfg(any(windows, test))]
pub(crate) fn extract_event_fragments(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<Event") {
        let after_name = &rest[start + "<Event".len()..];
        let looks_like_event = after_name
            .chars()
            .next()
            .is_some_and(|c| c == '>' || c.is_whitespace());
        if !looks_like_event {
            rest = after_name;
            continue;
        }
        let Some(end_rel) = rest[start..].find("</Event>") else {
            break;
        };
        let end = start + end_rel + "</Event>".len();
        out.push(rest[start..end].to_owned());
        rest = &rest[end..];
    }
    out
}

#[cfg(any(windows, test))]
pub(crate) fn xpath_query(start_epoch: u64, end_epoch: u64) -> String {
    format!(
        "*[System[TimeCreated[@SystemTime>='{}' and @SystemTime<='{}'] and \
         (Provider[@Name='nvlddmkm'] or Provider[@Name='Display'] or \
         Provider[@Name='dxgkrnl'] or Provider[@Name='WHEA-Logger'] or \
         Provider[@Name='Kernel-Power'])]]",
        utc_iso(start_epoch),
        utc_iso(end_epoch)
    )
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn event_line_matches(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    const TERMS: &[&str] = &[
        "nvrm",
        "nvidia",
        "xid",
        "amdgpu",
        "radeon",
        "i915",
        "drm",
        "wayland",
        "pipewire",
        "ioaccelerator",
        "gpu",
        "metal",
        "display driver",
    ];
    TERMS.iter().any(|term| lower.contains(term))
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
pub(crate) fn filter_event_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && event_line_matches(line))
        .map(str::to_owned)
        .collect()
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn tail_events(mut events: Vec<String>, limit: usize) -> (Vec<String>, bool) {
    if events.len() > limit {
        let keep_from = events.len() - limit;
        events.drain(..keep_from);
        (events, true)
    } else {
        (events, false)
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn query_platform(_start: u64, _end: u64) -> Result<SystemEventBatch, String> {
    Err("system event collection is unavailable on this platform".to_owned())
}

#[cfg(windows)]
fn query_platform(start: u64, end: u64) -> Result<SystemEventBatch, String> {
    let query = xpath_query(start, end);
    match query_windows_event_log_api(&query) {
        Ok(batch) => Ok(batch),
        Err(api_error) => match query_wevtutil(&query) {
            Ok(batch) => Ok(batch),
            Err(cli_error) => Err(format!(
                "windows event log API: {api_error}; wevtutil: {cli_error}"
            )),
        },
    }
}

#[cfg(windows)]
mod windows_api {
    use std::ffi::c_void;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::EventLog::{
        EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection,
        EvtQueryTolerateQueryErrors, EvtRender, EvtRenderEventXml,
    };

    use super::{SystemEventBatch, parse_event_xml};

    struct EvtHandle(EVT_HANDLE);

    impl Drop for EvtHandle {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    EvtClose(self.0);
                }
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn render_xml(event: EVT_HANDLE) -> Result<String, String> {
        let mut used = 0u32;
        let mut properties = 0u32;
        let ok = unsafe {
            EvtRender(
                0,
                event,
                EvtRenderEventXml,
                0,
                std::ptr::null_mut(),
                &mut used,
                &mut properties,
            )
        };
        if ok != 0 || used == 0 {
            let error = unsafe { GetLastError() };
            return Err(format!(
                "EvtRender size query failed (windows error {error})"
            ));
        }
        let mut buffer = vec![0u16; (used as usize).div_ceil(2) + 1];
        let byte_len = (buffer.len() * 2) as u32;
        let ok = unsafe {
            EvtRender(
                0,
                event,
                EvtRenderEventXml,
                byte_len,
                buffer.as_mut_ptr().cast::<c_void>(),
                &mut used,
                &mut properties,
            )
        };
        if ok == 0 {
            let error = unsafe { GetLastError() };
            return Err(format!("EvtRender failed (windows error {error})"));
        }
        let words = (used as usize / 2).min(buffer.len());
        let end = buffer[..words]
            .iter()
            .position(|&word| word == 0)
            .unwrap_or(words);
        Ok(String::from_utf16_lossy(&buffer[..end]))
    }

    pub(super) fn query(query: &str) -> Result<SystemEventBatch, String> {
        let channel = wide("System");
        let query_wide = wide(query);
        let flags = EvtQueryChannelPath | EvtQueryReverseDirection | EvtQueryTolerateQueryErrors;
        let result = unsafe { EvtQuery(0, channel.as_ptr(), query_wide.as_ptr(), flags) };
        if result == 0 {
            let error = unsafe { GetLastError() };
            let label = if error == 5 {
                "permission denied".to_owned()
            } else {
                format!("windows error {error}")
            };
            return Err(format!("EvtQuery failed ({label})"));
        }
        let _guard = EvtHandle(result);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut events = Vec::new();
        let mut truncated = false;
        let mut note = None;
        while events.len() < super::EVENT_LIMIT {
            let mut event: EVT_HANDLE = 0;
            let mut returned = 0u32;
            let ok = unsafe { EvtNext(result, 1, &mut event, 500, 0, &mut returned) };
            if ok == 0 {
                let error = unsafe { GetLastError() };
                // ERROR_NO_MORE_ITEMS ends the query. ERROR_TIMEOUT just means
                // no event arrived in this slice; keep polling until deadline.
                if error == 259 {
                    break;
                }
                if error == 1460 {
                    if Instant::now() >= deadline {
                        if events.is_empty() {
                            return Err("EvtNext timed out after 10s".to_owned());
                        }
                        truncated = true;
                        note = Some("query timed out after 10s".to_owned());
                        break;
                    }
                    continue;
                }
                if events.is_empty() {
                    return Err(format!("EvtNext failed (windows error {error})"));
                }
                truncated = true;
                note = Some(format!("EvtNext stopped with windows error {error}"));
                break;
            }
            if returned == 0 || event == 0 {
                break;
            }
            let event_guard = EvtHandle(event);
            let xml = render_xml(event_guard.0)?;
            drop(event_guard);
            if let Some(line) = parse_event_xml(&xml) {
                events.push(line);
            }
            if Instant::now() >= deadline {
                truncated = true;
                note = Some("query timed out after 10s".to_owned());
                break;
            }
        }
        if events.len() >= super::EVENT_LIMIT {
            truncated = true;
        }
        Ok(SystemEventBatch {
            source: "windows-event-log-api".to_owned(),
            events,
            truncated,
            time_zone: "UTC",
            note,
        })
    }
}

#[cfg(windows)]
fn query_windows_event_log_api(query: &str) -> Result<SystemEventBatch, String> {
    windows_api::query(query)
}

#[cfg(windows)]
fn query_wevtutil(query: &str) -> Result<SystemEventBatch, String> {
    let program = trusted_platform_command("wevtutil").ok_or_else(|| {
        "wevtutil was not found in the trusted Windows system directory".to_owned()
    })?;
    let filter = format!("/q:{query}");
    let result = run_command(
        &program,
        &["qe", "System", &filter, "/f:xml", "/rd:true", "/c:200"],
        QUERY_TIMEOUT,
        4 * 1024 * 1024,
        false,
    )?;
    if !result.success {
        let detail = result.stderr.trim();
        return Err(if detail.is_empty() {
            "wevtutil exited with an error".to_owned()
        } else {
            format!("wevtutil: {}", truncate_chars(detail, 240))
        });
    }
    let mut events = Vec::new();
    for fragment in extract_event_fragments(&result.stdout) {
        if let Some(line) = parse_event_xml(&fragment) {
            events.push(line);
        }
    }
    Ok(SystemEventBatch {
        source: "wevtutil-xml".to_owned(),
        events,
        truncated: result.truncated,
        time_zone: "UTC",
        note: result
            .truncated
            .then(|| "wevtutil output exceeded 4 MiB; kept the newest events".to_owned()),
    })
}

#[cfg(target_os = "linux")]
fn query_platform(start: u64, end: u64) -> Result<SystemEventBatch, String> {
    let program = trusted_platform_command("journalctl")
        .ok_or_else(|| "journalctl was not found in a trusted system directory".to_owned())?;
    let since = format!("@{start}");
    let until = format!("@{end}");
    let journal = run_command(
        &program,
        &[
            "-k",
            "--no-pager",
            "--utc",
            "-o",
            "short-iso",
            "--since",
            &since,
            "--until",
            &until,
        ],
        QUERY_TIMEOUT,
        4 * 1024 * 1024,
        true,
    );
    match journal {
        Ok(result) if result.success => {
            let events = filter_event_lines(&result.stdout);
            let (events, truncated) = tail_events(events, EVENT_LIMIT);
            Ok(SystemEventBatch {
                source: "journalctl-kernel".to_owned(),
                events,
                truncated: truncated || result.truncated,
                time_zone: "UTC",
                note: result
                    .truncated
                    .then(|| "journalctl output exceeded 4 MiB; kept the newest tail".to_owned()),
            })
        }
        journal_result => {
            let journal_error = match journal_result {
                Ok(result) => format!(
                    "journalctl exited with an error: {}",
                    truncate_chars(result.stderr.trim(), 160)
                ),
                Err(error) => error,
            };
            match read_kernel_log_fallback() {
                Ok(batch) => Ok(batch),
                Err(kern_error) => Err(format!(
                    "journalctl: {journal_error}; /var/log/kern.log: {kern_error}"
                )),
            }
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn read_tail(path: &Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(max_bytes)))?;
    let mut bytes = Vec::new();
    file.take(max_bytes).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(target_os = "linux")]
fn read_kernel_log_fallback() -> Result<SystemEventBatch, String> {
    // Keep the tail so a huge old log cannot dominate memory or the package.
    let bytes = read_tail(Path::new("/var/log/kern.log"), 2 * 1024 * 1024)
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    let events = filter_event_lines(&text);
    let (events, truncated) = tail_events(events, EVENT_LIMIT);
    Ok(SystemEventBatch {
        source: "var-log-kern.log".to_owned(),
        events,
        truncated,
        time_zone: "local",
        note: Some("/var/log/kern.log fallback keeps the local syslog timestamp format".to_owned()),
    })
}

#[cfg(target_os = "macos")]
fn local_show_timestamp(epoch_secs: u64) -> Option<String> {
    use std::mem::MaybeUninit;
    let time = libc::time_t::try_from(epoch_secs).ok()?;
    let mut tm = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: `time` is valid for this call; `localtime_r` writes all fields
    // of `tm` on success and returns null on failure.
    let result = unsafe { libc::localtime_r(&time, tm.as_mut_ptr()) };
    if result.is_null() {
        return None;
    }
    // SAFETY: a non-null return means `localtime_r` initialized `tm`.
    let tm = unsafe { tm.assume_init() };
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    ))
}

#[cfg(any(target_os = "macos", test))]
fn macos_log_show_args<'a>(
    start: &'a str,
    end: &'a str,
    predicate: &'a str,
    utc: bool,
) -> Vec<&'a str> {
    let mut args = vec!["show", "--style", "syslog"];
    if utc {
        args.extend(["--timezone", "utc"]);
    }
    args.extend(["--start", start, "--end", end, "--predicate", predicate]);
    args
}

#[cfg(target_os = "macos")]
fn query_platform(start: u64, end: u64) -> Result<SystemEventBatch, String> {
    let program = trusted_platform_command("log")
        .ok_or_else(|| "macOS log was not found in /usr/bin".to_owned())?;
    let utc_start = crate::util::logging::utc_timestamp(UNIX_EPOCH + Duration::from_secs(start))
        .replace('T', " ")
        .trim_end_matches('Z')
        .to_owned();
    let utc_end = crate::util::logging::utc_timestamp(UNIX_EPOCH + Duration::from_secs(end))
        .replace('T', " ")
        .trim_end_matches('Z')
        .to_owned();
    let predicate = "(eventMessage CONTAINS[c] \"IOAccelerator\" OR \
        eventMessage CONTAINS[c] \"GPU\" OR eventMessage CONTAINS[c] \"Metal\" OR \
        eventMessage CONTAINS[c] \"NVRM\")";
    let args = macos_log_show_args(&utc_start, &utc_end, predicate, true);
    let first = run_command(&program, &args, QUERY_TIMEOUT, 4 * 1024 * 1024, true);
    let (result, time_zone, note) = match first {
        Ok(result) if result.success => (result, "UTC", None),
        _ => {
            // Older macOS releases do not know --timezone and interpret the
            // --start/--end strings as local time; convert the UTC window
            // before retrying so it still covers the crash.
            let Some(local_start) = local_show_timestamp(start) else {
                return Err(
                    "log show fallback could not convert query start to local time".to_owned(),
                );
            };
            let Some(local_end) = local_show_timestamp(end) else {
                return Err(
                    "log show fallback could not convert query end to local time".to_owned(),
                );
            };
            let fallback_args = macos_log_show_args(&local_start, &local_end, predicate, false);
            let fallback = run_command(
                &program,
                &fallback_args,
                QUERY_TIMEOUT,
                4 * 1024 * 1024,
                true,
            )?;
            (
                fallback,
                "local",
                Some(
                    "log show did not support --timezone utc; query window and timestamps are local"
                        .to_owned(),
                ),
            )
        }
    };
    if !result.success {
        let detail = result.stderr.trim();
        return Err(if detail.is_empty() {
            "log show exited with an error".to_owned()
        } else {
            format!("log show: {}", truncate_chars(detail, 240))
        });
    }
    let events = filter_event_lines(&result.stdout);
    let (events, truncated) = tail_events(events, EVENT_LIMIT);
    let output_truncated = result.truncated;
    Ok(SystemEventBatch {
        source: "macos-log-show".to_owned(),
        events,
        truncated: truncated || output_truncated,
        time_zone,
        note: match (note, output_truncated) {
            (Some(note), true) => Some(format!(
                "{note}; log show output exceeded 4 MiB; kept the newest tail"
            )),
            (None, true) => Some("log show output exceeded 4 MiB; kept the newest tail".to_owned()),
            (note, false) => note,
        },
    })
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
struct CommandOutput {
    success: bool,
    stdout: String,
    stderr: String,
    /// The captured stdout exceeded the byte cap (head or tail was dropped).
    truncated: bool,
}

#[cfg(windows)]
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
#[cfg(windows)]
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

#[cfg(windows)]
#[repr(C)]
struct JobObjectBasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[cfg(windows)]
#[repr(C)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[cfg(windows)]
#[repr(C)]
struct JobObjectExtendedLimitInformation {
    basic: JobObjectBasicLimitInformation,
    io: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[cfg(windows)]
struct CommandJob(*mut std::ffi::c_void);

#[cfg(windows)]
impl Drop for CommandJob {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(
        attributes: *mut std::ffi::c_void,
        name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn SetInformationJobObject(
        job: *mut std::ffi::c_void,
        class: u32,
        information: *mut std::ffi::c_void,
        length: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: *mut std::ffi::c_void, process: *mut std::ffi::c_void) -> i32;
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
#[link(name = "ntdll")]
unsafe extern "system" {
    /// Resume a process created with `CREATE_SUSPENDED` without needing the
    /// primary thread handle that `std::process::Child` does not expose.
    fn NtResumeProcess(process: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
fn create_command_job() -> Result<CommandJob, String> {
    let job = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
    if job.is_null() {
        return Err(format!(
            "could not create diagnostics command job: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut limits = JobObjectExtendedLimitInformation {
        basic: JobObjectBasicLimitInformation {
            per_process_user_time_limit: 0,
            per_job_user_time_limit: 0,
            limit_flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            minimum_working_set_size: 0,
            maximum_working_set_size: 0,
            active_process_limit: 0,
            affinity: 0,
            priority_class: 0,
            scheduling_class: 0,
        },
        io: IoCounters {
            read_operation_count: 0,
            write_operation_count: 0,
            other_operation_count: 0,
            read_transfer_count: 0,
            write_transfer_count: 0,
            other_transfer_count: 0,
        },
        process_memory_limit: 0,
        job_memory_limit: 0,
        peak_process_memory_used: 0,
        peak_job_memory_used: 0,
    };
    let ok = unsafe {
        SetInformationJobObject(
            job,
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
            (&mut limits as *mut JobObjectExtendedLimitInformation).cast(),
            std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
        )
    };
    if ok == 0 {
        unsafe {
            let _ = CloseHandle(job);
        }
        return Err(format!(
            "could not configure diagnostics command job: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(CommandJob(job))
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn decode_command_output(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let looks_utf16 = bytes.len() >= 8
        && bytes
            .chunks_exact(2)
            .take(64)
            .filter(|pair| pair[1] == 0)
            .count()
            > bytes.len().min(128) / 8;
    if looks_utf16 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn read_capped_chunks<R: std::io::Read>(
    mut reader: R,
    limit: usize,
    keep_tail: bool,
    truncated: &AtomicBool,
    sender: std::sync::mpsc::Sender<Vec<u8>>,
) {
    let mut total = 0usize;
    let mut buffer = [0u8; 8192];
    let mut tail = std::collections::VecDeque::new();
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                if keep_tail {
                    // Chronological platform logs keep the newest bytes: drop
                    // from the front instead of discarding everything past the
                    // cap and losing the events closest to the crash.
                    if count > limit {
                        truncated.store(true, Ordering::Relaxed);
                    }
                    tail.extend(buffer[..count].iter().copied());
                    if tail.len() > limit {
                        tail.drain(..tail.len() - limit);
                        truncated.store(true, Ordering::Relaxed);
                    }
                    continue;
                }
                if total < limit {
                    let keep = (limit - total).min(count);
                    if sender.send(buffer[..keep].to_vec()).is_err() {
                        // The receiver timed out and no longer needs output;
                        // stop draining instead of holding the pipe forever.
                        break;
                    }
                    total += keep;
                    if keep < count {
                        truncated.store(true, Ordering::Relaxed);
                    }
                } else if count > 0 {
                    truncated.store(true, Ordering::Relaxed);
                }
                // Keep reading past the cap so a child never blocks on a full
                // pipe while `try_wait` waits for it to exit.
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    if keep_tail {
        let _ = sender.send(tail.into_iter().collect());
    }
}

#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
fn read_capped<R: std::io::Read>(reader: R, limit: usize) -> Vec<u8> {
    let (sender, receiver) = std::sync::mpsc::channel();
    read_capped_chunks(reader, limit, false, &AtomicBool::new(false), sender);
    receiver.into_iter().flatten().collect()
}

#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
fn read_capped_tail<R: std::io::Read>(reader: R, limit: usize) -> (Vec<u8>, bool) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let truncated = AtomicBool::new(false);
    read_capped_chunks(reader, limit, true, &truncated, sender);
    let output = receiver.into_iter().flatten().collect();
    (output, truncated.load(Ordering::Relaxed))
}

#[cfg(windows)]
fn windows_system_directory() -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = vec![0u16; 260];
    loop {
        let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if len == 0 {
            return None;
        }
        if len < buffer.len() {
            buffer.truncate(len);
            let path = std::path::PathBuf::from(String::from_utf16_lossy(&buffer));
            return path.is_absolute().then_some(path);
        }
        if len >= 32_768 {
            return None;
        }
        buffer.resize(len + 1, 0);
    }
}

#[cfg(unix)]
fn trusted_unix_command(program: &str, directories: &[std::path::PathBuf]) -> Option<String> {
    use std::os::unix::fs::MetadataExt;

    fn trusted_parent_chain(path: &std::path::Path) -> bool {
        let mut current = path.parent();
        while let Some(directory) = current {
            let Ok(metadata) = std::fs::symlink_metadata(directory) else {
                return false;
            };
            if !metadata.is_dir() || metadata.uid() != 0 || metadata.mode() & 0o022 != 0 {
                return false;
            }
            if directory.parent().is_none() {
                break;
            }
            current = directory.parent();
        }
        true
    }

    for directory in directories {
        let Ok(resolved) = std::fs::canonicalize(directory.join(program)) else {
            continue;
        };
        let Ok(metadata) = std::fs::symlink_metadata(&resolved) else {
            continue;
        };
        if !metadata.is_file()
            || metadata.uid() != 0
            || metadata.mode() & 0o022 != 0
            || metadata.mode() & 0o111 == 0
            || !trusted_parent_chain(&resolved)
        {
            continue;
        }
        return Some(resolved.to_string_lossy().into_owned());
    }
    None
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn trusted_platform_command(program: &str) -> Option<String> {
    if program.is_empty()
        || !program
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return None;
    }
    #[cfg(windows)]
    {
        // Use the OS-reported system directory rather than a launcher-provided
        // SystemRoot environment variable that a mod or wrapper could redirect.
        let directory = windows_system_directory()?;
        let path = directory.join(format!("{program}.exe"));
        return std::fs::symlink_metadata(&path)
            .ok()
            .filter(|metadata| metadata.is_file() && !crate::util::file_system::is_link(metadata))
            .map(|_| path.to_string_lossy().into_owned());
    }
    #[cfg(target_os = "linux")]
    {
        // Prefer standard locations, then absolute PATH entries for NixOS/Guix
        // style installs. Resolution accepts system-owned non-writable targets
        // behind root-managed symlinks, while refusing user-writable payloads.
        let mut directories = vec![
            std::path::PathBuf::from("/usr/bin"),
            std::path::PathBuf::from("/bin"),
            std::path::PathBuf::from("/run/current-system/sw/bin"),
            std::path::PathBuf::from("/run/current-system/profile/bin"),
        ];
        if let Some(path_env) = std::env::var_os("PATH") {
            directories.extend(
                std::env::split_paths(&path_env).filter(|directory| directory.is_absolute()),
            );
        }
        return trusted_unix_command(program, &directories);
    }
    #[cfg(target_os = "macos")]
    {
        let directories = [std::path::PathBuf::from("/usr/bin")];
        return trusted_unix_command(program, &directories);
    }
    #[allow(unreachable_code)]
    None
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn run_command(
    program: &str,
    args: &[&str],
    timeout: Duration,
    max_bytes: usize,
    keep_tail: bool,
) -> Result<CommandOutput, String> {
    use std::process::{Command, Stdio};

    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    unsafe {
        use std::os::unix::process::CommandExt;
        command.pre_exec(|| {
            if libc::setpgid(0, 0) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_SUSPENDED: u32 = 0x0000_0004;
        // The child is created suspended so it cannot run user code or spawn a
        // descendant before it belongs to the kill-on-close job object.
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    }
    #[cfg(windows)]
    let command_job = create_command_job()?;
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start {program}: {error}"))?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        let process = child.as_raw_handle().cast();
        let assigned = unsafe { AssignProcessToJobObject(command_job.0, process) };
        if assigned == 0 {
            let error = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "could not assign {program} to diagnostics command job: {error}"
            ));
        }
        let resumed = unsafe { NtResumeProcess(process) };
        if resumed < 0 {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "could not resume {program} after diagnostics job assignment (NTSTATUS {resumed:#010x})"
            ));
        }
    }
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| format!("{program} stdout was not captured"))?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| format!("{program} stderr was not captured"))?;
    let (stdout_tx, stdout_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let (stderr_tx, stderr_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let stdout_truncated = std::sync::Arc::new(AtomicBool::new(false));
    let stderr_truncated = std::sync::Arc::new(AtomicBool::new(false));
    let stdout_flag = std::sync::Arc::clone(&stdout_truncated);
    let stderr_flag = std::sync::Arc::clone(&stderr_truncated);
    let _stdout_reader = std::thread::spawn(move || {
        read_capped_chunks(stdout_pipe, max_bytes, keep_tail, &stdout_flag, stdout_tx);
    });
    let _stderr_reader = std::thread::spawn(move || {
        read_capped_chunks(
            stderr_pipe,
            max_bytes.min(64 * 1024),
            false,
            &stderr_flag,
            stderr_tx,
        );
    });
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    #[cfg(unix)]
                    terminate_process_group(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                #[cfg(unix)]
                terminate_process_group(child.id());
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("waiting for {program} failed: {error}"));
            }
        }
    };
    if timed_out {
        return Err(format!("{program} timed out after {}s", timeout.as_secs()));
    }
    let Some(status) = status else {
        return Err(format!("{program} exited without a status"));
    };
    // A grandchild may inherit the pipe after the direct child exits. Keep
    // collecting chunks for a bounded time so output already produced by the
    // direct child is not lost when the grandchild keeps the pipe open.
    let stdout = collect_pipe(&stdout_rx, PIPE_READER_WAIT);
    let stderr = collect_pipe(&stderr_rx, PIPE_READER_WAIT);
    Ok(CommandOutput {
        success: status.success(),
        stdout: decode_command_output(&stdout),
        stderr: decode_command_output(&stderr),
        truncated: stdout_truncated.load(Ordering::Relaxed),
    })
}

#[cfg(unix)]
fn terminate_process_group(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        unsafe {
            // Commands are put in a private process group before spawning, so
            // a timeout cannot leave a grandchild holding our pipe open.
            let _ = libc::kill(-pid, libc::SIGKILL);
        }
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn collect_pipe(receiver: &std::sync::mpsc::Receiver<Vec<u8>>, wait: Duration) -> Vec<u8> {
    let deadline = Instant::now() + wait;
    let mut out = Vec::new();
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match receiver.recv_timeout(remaining) {
            Ok(chunk) => out.extend_from_slice(&chunk),
            Err(_) => break,
        }
    }
    out
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    fn request() -> SystemEventRequest {
        SystemEventRequest {
            run_id: "run-1".to_owned(),
            crash_dir: std::path::PathBuf::from("unused"),
            trigger: "unclean-session".to_owned(),
            window_start: 1_796_742_000,
            window_end: 1_796_742_900,
        }
    }

    #[test]
    fn xpath_query_uses_utc_window_and_gpu_providers() {
        let query = xpath_query(1_796_742_000, 1_796_742_900);
        assert!(query.contains("@SystemTime>='2026-12-08T"));
        assert!(query.contains("Provider[@Name='nvlddmkm']"));
        assert!(query.contains("Provider[@Name='Display']"));
        assert!(query.contains("Provider[@Name='dxgkrnl']"));
    }

    #[test]
    fn event_xml_parses_provider_id_time_and_data() {
        let xml = r#"<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Display'/><EventID Qualifiers='0'>4101</EventID><TimeCreated SystemTime='2026-12-08T11:00:00.0000000Z'/></System><EventData><Data>\Display driver nvlddmkm stopped responding &amp; recovered</Data><Data>extra</Data></EventData></Event>"#;
        let line = parse_event_xml(xml).expect("event should parse");
        assert!(line.starts_with("2026-12-08T11:00:00.0000000Z provider=Display event_id=4101"));
        assert!(line.contains("stopped responding & recovered"));
        assert!(line.contains("extra"));
        assert!(!line.contains('\n'));
    }

    #[test]
    fn attribute_lookup_ignores_suffix_names_and_respects_utf8_boundary() {
        let suffix = "<Provider EventSourceName='Wrong' Name='Display'/>";
        assert_eq!(
            attribute_value(suffix, "<Provider", "Name").as_deref(),
            Some("Display")
        );
        let padding = "界".repeat(700);
        let long = format!("<Provider Name='Display' Note='{padding}'/>");
        assert_eq!(
            attribute_value(&long, "<Provider", "Name").as_deref(),
            Some("Display")
        );
    }

    #[test]
    fn event_fragments_skip_event_data_containers() {
        let xml = "<Events><Event><EventData><Data>x</Data></EventData></Event><Event><System><EventID>1</EventID></System></Event></Events>";
        let fragments = extract_event_fragments(xml);
        assert_eq!(fragments.len(), 2);
        assert!(fragments.iter().all(|f| f.starts_with("<Event>")));
    }

    #[test]
    fn macos_log_show_args_keep_style_value_next_to_option() {
        assert_eq!(
            macos_log_show_args("2026-12-24 11:28:57", "2026-12-24 11:30:27", "pred", true),
            vec![
                "show",
                "--style",
                "syslog",
                "--timezone",
                "utc",
                "--start",
                "2026-12-24 11:28:57",
                "--end",
                "2026-12-24 11:30:27",
                "--predicate",
                "pred",
            ]
        );
        assert_eq!(
            macos_log_show_args("2026-12-24 19:28:57", "2026-12-24 19:30:27", "pred", false),
            vec![
                "show",
                "--style",
                "syslog",
                "--start",
                "2026-12-24 19:28:57",
                "--end",
                "2026-12-24 19:30:27",
                "--predicate",
                "pred",
            ]
        );
    }

    #[test]
    fn collection_spawn_failure_publishes_unavailable_system_and_report() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(
            dir.path().join("report.txt"),
            "run_id=run-1\nstatus=finished\nsystem_events=pending\n",
        )
        .unwrap();
        let req = SystemEventRequest {
            crash_dir: dir.path().to_path_buf(),
            ..request()
        };

        record_collection_start_failure(&req, &"resource limit");

        let system = std::fs::read_to_string(dir.path().join("system.txt")).unwrap();
        assert!(system.contains("status=unavailable"));
        assert!(
            system
                .contains("reason=could not start system-event collection thread: resource limit")
        );
        assert!(system.contains("time_zone=UTC"));
        assert!(system.contains("no_matching_events=false"));
        assert!(!system.contains("no matching events in the query window"));
        let report = std::fs::read_to_string(dir.path().join("report.txt")).unwrap();
        assert!(report.contains(
            "system_events=unavailable reason=could not start system-event collection thread: resource limit"
        ));
        assert!(report.contains(
            "system_summary=could not start system-event collection thread: resource limit"
        ));
        assert!(!report.contains("pending"));
    }

    #[test]
    fn system_file_write_failure_replaces_written_status() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(
            dir.path().join("report.txt"),
            "run_id=run-1\nstatus=finished\nsystem_events=pending\n",
        )
        .unwrap();
        std::fs::create_dir(dir.path().join("system.txt")).unwrap();
        let req = SystemEventRequest {
            crash_dir: dir.path().to_path_buf(),
            ..request()
        };

        finish_system_event_collection(
            &req,
            Ok(SystemEventBatch {
                source: "test".to_owned(),
                events: vec!["test event".to_owned()],
                ..SystemEventBatch::default()
            }),
            1_796_743_000,
        );

        let report = std::fs::read_to_string(dir.path().join("report.txt")).unwrap();
        assert!(
            report.contains("system_events=unavailable reason=could not write system.txt:"),
            "{report}"
        );
        assert!(
            report.contains("system_summary=could not write system.txt:"),
            "{report}"
        );
        assert!(!report.contains("system_events=written"), "{report}");
        assert!(!report.contains("system_collection=written"), "{report}");
        assert!(report.contains("status=finished"), "{report}");
    }

    #[test]
    fn report_marks_empty_and_unavailable_windows_explicitly() {
        let (text, status, summary) = format_system_report(
            &request(),
            Ok(SystemEventBatch {
                source: "journalctl-kernel".to_owned(),
                events: Vec::new(),
                truncated: false,
                time_zone: "UTC",
                note: None,
            }),
            1_796_743_000,
        );
        assert!(text.contains("status=ok"));
        assert!(text.contains("window_start_utc=2026-12-08T"));
        assert!(text.contains("time_zone=UTC"));
        assert!(text.contains("no_matching_events=true"));
        assert!(text.contains("no matching events in the query window"));
        assert!(status.starts_with("system_events=written source=journalctl-kernel events=0"));
        assert_eq!(summary, "no matching events");

        let (text, status, _) = format_system_report(
            &request(),
            Err("permission denied".to_owned()),
            1_796_743_000,
        );
        assert!(text.contains("status=unavailable"));
        assert!(text.contains("reason=permission denied"));
        assert!(status.contains("system_events=unavailable reason=permission denied"));

        let (local_text, _, _) = format_system_report(
            &request(),
            Ok(SystemEventBatch {
                source: "macos-log-show".to_owned(),
                time_zone: "local",
                note: Some("timestamps are local".to_owned()),
                ..SystemEventBatch::default()
            }),
            1_796_743_000,
        );
        assert!(local_text.contains("time_zone=local\n"));
        assert!(local_text.contains("note=timestamps are local\n"));
    }

    #[test]
    fn multiline_collection_errors_stay_on_one_report_line() {
        let reason = "wevtutil: line one\r\nline two\nstatus=injected";
        let (text, status, summary) =
            format_system_report(&request(), Err(reason.to_owned()), 1_796_743_000);
        let one_line = "wevtutil: line one line two status=injected";
        assert!(text.contains(&format!("reason={one_line}\n")));
        assert_eq!(
            status,
            format!("system_events=unavailable reason={one_line}")
        );
        assert_eq!(summary, one_line);

        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(
            dir.path().join("report.txt"),
            "run_id=run-1\nstatus=finished\nsystem_events=pending\nsystem_collection=stale\n",
        )
        .unwrap();
        update_report(dir.path(), &status, &summary);
        let report = std::fs::read_to_string(dir.path().join("report.txt")).unwrap();
        assert!(report.lines().any(|line| line == status));
        assert!(!report.contains("system_collection=stale"));
        assert!(
            !report.lines().any(|line| line == "status=injected"),
            "newlines in stderr must not inject report fields"
        );
    }

    #[test]
    fn event_filter_keeps_gpu_and_display_related_lines() {
        let lines = filter_event_lines(
            "Dec 08 11:00:01 host kernel: NVRM: Xid (PCI:0000:01:00): 79\n\
             Dec 08 11:00:02 host kernel: unrelated USB message\n\
             Dec 08 11:00:03 host wireplumber: pipewire graph changed\n",
        );
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("Xid"));
        assert!(lines[1].contains("pipewire"));
    }

    #[test]
    fn report_update_replaces_pending_line_and_appends_summary() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(
            dir.path().join("report.txt"),
            "run_id=run-1\nstatus=finished\nsystem_events=pending (collected on next startup)\nnote=x\n",
        )
        .unwrap();
        update_report(
            dir.path(),
            "system_events=written source=test events=0 see system.txt",
            "no matching events",
        );
        let text = std::fs::read_to_string(dir.path().join("report.txt")).unwrap();
        assert!(text.contains("system_events=written source=test events=0"));
        assert!(!text.contains("pending"));
        assert!(text.contains("system_summary=no matching events"));
        assert!(text.contains("note=x"));
    }

    #[test]
    fn live_run_system_events_append_without_clobbering_crash_lines() {
        use std::io::Write;

        let crash_text = "status=crash\nevent=native-crash code=0xc0000005 addr=0x1 tid=1\n\
                          dump_status=ok (helper, flags=0, size=64)\n";
        let status = "system_events=written source=test events=0 see system.txt";
        let summary = "no matching events";
        let dir = tempfile::tempdir().expect("temp dir");
        let report_path = dir.path().join("report.txt");
        let pending = "system_events=pending (collected on next startup)\n";
        std::fs::write(
            &report_path,
            format!("run_id=run-1\nstatus=running\n{pending}"),
        )
        .unwrap();

        append_report_lines(dir.path(), status, summary);
        std::fs::OpenOptions::new()
            .append(true)
            .open(&report_path)
            .unwrap()
            .write_all(crash_text.as_bytes())
            .unwrap();
        append_report_lines(dir.path(), status, summary);
        let report = std::fs::read_to_string(&report_path).unwrap();
        assert!(report.contains("status=running\n"));
        assert!(report.contains("status=crash\nevent=native-crash code=0xc0000005"));
        assert!(report.contains("dump_status=ok (helper, flags=0, size=64)\n"));
        assert!(report.contains(pending));
        assert_eq!(
            report
                .matches("system_collection=written source=test events=0 see system.txt")
                .count(),
            2
        );
        assert!(!report.contains("system_collection=ok"));
        assert_eq!(
            report
                .lines()
                .filter(|line| line.starts_with("status="))
                .count(),
            2,
            "live system-event completion must not append a competing status line: {report}"
        );
        assert!(report.contains(&format!("system_summary={summary}")));
    }

    #[test]
    fn tail_reader_keeps_only_the_last_bytes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("kern.log");
        std::fs::write(&path, b"0123456789").unwrap();
        assert_eq!(read_tail(&path, 4).unwrap(), b"6789");
        assert_eq!(read_tail(&path, 100).unwrap(), b"0123456789");
        assert!(read_tail(&dir.path().join("missing.log"), 4).is_err());
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn capped_reader_drains_the_pipe_after_its_limit() {
        use std::io::Read;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct CountingReader {
            remaining: usize,
            consumed: Arc<AtomicUsize>,
        }
        impl Read for CountingReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.remaining == 0 {
                    return Ok(0);
                }
                let count = self.remaining.min(buf.len());
                buf[..count].fill(b'x');
                self.remaining -= count;
                self.consumed.fetch_add(count, Ordering::Relaxed);
                Ok(count)
            }
        }

        let consumed = Arc::new(AtomicUsize::new(0));
        let reader = CountingReader {
            remaining: 160,
            consumed: Arc::clone(&consumed),
        };
        let output = read_capped(reader, 100);
        assert_eq!(output.len(), 100);
        assert_eq!(consumed.load(Ordering::Relaxed), 160);
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn tail_capped_reader_keeps_the_newest_bytes_and_reports_truncation() {
        let (output, truncated) = read_capped_tail(std::io::Cursor::new(b"0123456789"), 4);
        assert_eq!(output, b"6789");
        assert!(truncated);
        let (output, truncated) = read_capped_tail(std::io::Cursor::new(b"0123456789"), 100);
        assert_eq!(output, b"0123456789");
        assert!(!truncated);
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn command_keeps_output_when_a_grandchild_holds_the_pipe() {
        let args: Vec<&str> = if cfg!(windows) {
            vec!["/C", "echo done & start /B ping -n 4 127.0.0.1"]
        } else {
            vec!["-c", "echo done; sleep 2 &"]
        };
        let program = if cfg!(windows) { "cmd" } else { "sh" };
        let started = Instant::now();
        let output = run_command(program, &args, Duration::from_secs(5), 4096, false)
            .expect("direct child exits without waiting for the grandchild");
        assert!(output.stdout.contains("done"), "stdout={:?}", output.stdout);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the bounded reader returned too slowly: {:?}",
            started.elapsed()
        );
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn platform_commands_resolve_to_absolute_non_linked_files() {
        let name = if cfg!(windows) {
            "wevtutil"
        } else if cfg!(target_os = "macos") {
            "log"
        } else {
            "journalctl"
        };
        if let Some(path) = trusted_platform_command(name) {
            let path = std::path::Path::new(&path);
            assert!(
                path.is_absolute(),
                "platform command must be absolute: {path:?}"
            );
            assert!(!crate::util::file_system::is_link(
                &std::fs::symlink_metadata(path).expect("command metadata")
            ));
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn platform_command_names_reject_paths_and_extensions() {
        for bad in [
            "",
            "../sh",
            "bin/tool",
            r"C:\Windows\System32\cmd",
            "cmd.exe",
        ] {
            assert!(
                trusted_platform_command(bad).is_none(),
                "untrusted program name {bad:?} must not resolve"
            );
        }
    }
}
