//! `--crash-history`: list the local crash, hang, panic and unclean-session
//! directories with one recent summary line each. Read-only and dependency
//! free so it works from a terminal, a bug report or a script.

use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::{MINIDUMP_FALLBACK_NAME, is_primary_crash_dump};

const DEFAULT_LIMIT: usize = 10;
const MAX_LIMIT: usize = 100;
const MAX_TEXT_BYTES: u64 = 256 * 1024;

/// Entry point for `vera20k --crash-history [--limit N] [--dir PATH] [--json]`.
pub fn try_cli(args: &[OsString]) -> Option<i32> {
    if !args.iter().any(|arg| arg == "--crash-history") {
        return None;
    }
    match parse_cli(args).and_then(|options| run(options)) {
        Ok(text) => {
            print!("{text}");
            Some(0)
        }
        Err(error) => {
            eprintln!("error: {error}");
            eprintln!("usage: vera20k --crash-history [--limit N] [--dir <logs/crashes>] [--json]");
            Some(2)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Options {
    dir: PathBuf,
    limit: usize,
    json: bool,
}

fn parse_cli(args: &[OsString]) -> Result<Options, String> {
    let mut saw = false;
    let mut dir = None;
    let mut limit = DEFAULT_LIMIT;
    let mut json = false;
    let mut iter = args.iter();
    while let Some(raw) = iter.next() {
        if raw == "--crash-history" {
            if saw {
                return Err("--crash-history was given more than once".to_owned());
            }
            saw = true;
            continue;
        }
        if raw == "--json" {
            json = true;
            continue;
        }
        let Some(text) = raw.to_str() else {
            return Err("unexpected non-text argument".to_owned());
        };
        if text == "--dir" {
            let value = iter.next().ok_or_else(|| "--dir needs a path".to_owned())?;
            if value.is_empty() {
                return Err("--dir needs a non-empty path".to_owned());
            }
            dir = Some(PathBuf::from(value));
        } else if text == "--limit" {
            let value = iter
                .next()
                .and_then(|value| value.to_str())
                .ok_or_else(|| "--limit needs a number".to_owned())?;
            limit = value
                .parse::<usize>()
                .ok()
                .filter(|limit| (1..=MAX_LIMIT).contains(limit))
                .ok_or_else(|| format!("--limit must be between 1 and {MAX_LIMIT}"))?;
        } else if text.starts_with('-') {
            return Err(format!("unexpected option for --crash-history: {text}"));
        } else {
            return Err(format!("unexpected argument for --crash-history: {text}"));
        }
    }
    if !saw {
        return Err("--crash-history was not given".to_owned());
    }
    Ok(Options {
        dir: dir.unwrap_or_else(default_crash_dir),
        limit,
        json,
    })
}

fn default_crash_dir() -> PathBuf {
    let base = crate::util::platform_dir::get()
        .map(Path::to_path_buf)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("logs").join("crashes")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HistoryEntry {
    run_id: String,
    path: PathBuf,
    kind: &'static str,
    event: String,
    started_at: String,
    code: Option<String>,
    address: Option<String>,
    thread_id: Option<String>,
    hang_count: usize,
    dump_file: Option<String>,
    dump_bytes: u64,
    write_status: Option<String>,
    durability_status: Option<String>,
}

fn read_preview(path: &Path) -> String {
    let Ok(file) = crate::util::file_system::anchored_regular_file(path) else {
        return String::new();
    };
    let mut bytes = Vec::new();
    let _ = file.take(MAX_TEXT_BYTES).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Prefer the crash dump; the in-process fallback is preferred over a late
/// helper dump when both exist, and among hang dumps choose the highest
/// numeric sequence instead of depending on `read_dir` order.
fn dump_rank(name: &str) -> (u8, u64) {
    if name == MINIDUMP_FALLBACK_NAME {
        return (3, 0);
    }
    if is_primary_crash_dump(name) {
        return (2, 0);
    }
    if let Some(sequence) = name
        .strip_prefix("hang-")
        .and_then(|rest| rest.strip_suffix(".dmp"))
        .filter(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|rest| rest.parse::<u64>().ok())
    {
        return (1, sequence);
    }
    (0, 0)
}

fn parse_entry(dir: &Path) -> Option<HistoryEntry> {
    let run_id = dir.file_name()?.to_string_lossy().into_owned();
    let report = read_preview(&dir.join("report.txt"));
    let signal = read_preview(&dir.join("signal.txt"));

    let mut status = String::new();
    let mut event = String::new();
    let mut started_at = String::new();
    let mut code = None;
    let mut address = None;
    let mut thread_id = None;
    let mut write_status = None;
    let mut durability_status = None;
    for line in report.lines().chain(signal.lines()) {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("status=") {
            status = value.trim().to_owned();
        } else if let Some(value) = line.strip_prefix("started_at=") {
            if started_at.is_empty() {
                started_at = value.trim().to_owned();
            }
        } else if let Some(value) = line.strip_prefix("write_status=") {
            let value = value.trim();
            if !value.is_empty() && write_status.is_none() {
                write_status = Some(value.to_owned());
            }
        } else if let Some(value) = line.strip_prefix("durability_status=") {
            let value = value.trim();
            if !value.is_empty() && durability_status.is_none() {
                durability_status = Some(value.to_owned());
            }
        }
        for token in line.split_whitespace() {
            if let Some(value) = token.strip_prefix("event=") {
                event = value.to_owned();
            } else if let Some(value) = token.strip_prefix("code=") {
                if !value.is_empty() {
                    code = Some(value.to_ascii_lowercase());
                }
            } else if let Some(value) = token.strip_prefix("addr=") {
                if !value.is_empty() {
                    address = Some(value.to_ascii_lowercase());
                }
            } else if let Some(value) = token.strip_prefix("tid=") {
                if !value.is_empty() {
                    thread_id = Some(value.to_owned());
                }
            }
        }
    }

    let mut hang_count = 0usize;
    let mut hang_events: Vec<(u64, PathBuf)> = Vec::new();
    let mut dump_file = None;
    let mut dump_bytes = 0u64;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("hang-") && name.ends_with(".txt") {
                let plain = fs::symlink_metadata(entry.path())
                    .is_ok_and(|meta| super::is_plain_file_metadata(&meta));
                if plain {
                    hang_count += 1;
                    if let Some(sequence) = name
                        .strip_prefix("hang-")
                        .and_then(|rest| rest.strip_suffix(".txt"))
                        .and_then(|rest| rest.parse::<u64>().ok())
                    {
                        hang_events.push((sequence, entry.path()));
                    }
                }
            }
            if name.ends_with(".dmp") {
                let size = fs::symlink_metadata(entry.path())
                    .ok()
                    .filter(super::is_plain_file_metadata)
                    .map_or(0, |meta| meta.len());
                if size > 0 {
                    let rank = dump_rank(&name);
                    let better = dump_file
                        .as_deref()
                        .is_none_or(|existing| rank > dump_rank(existing));
                    if better {
                        dump_file = Some(name);
                        dump_bytes = size;
                    }
                }
            }
        }
    }
    let latest_hang_event = hang_events
        .into_iter()
        .max_by_key(|(sequence, _)| *sequence)
        .and_then(|(_, path)| {
            read_preview(&path).lines().find_map(|line| {
                line.trim()
                    .strip_prefix("event=")
                    .map(str::trim)
                    .filter(|event| !event.is_empty())
                    .map(str::to_owned)
            })
        });

    let kind = if matches!(
        event.as_str(),
        "native-crash" | "native-signal" | "native-fastfail" | "native-abrupt-exit"
    ) {
        match event.as_str() {
            "native-fastfail" => "fastfail",
            "native-abrupt-exit" => "abrupt-exit",
            _ => "crash",
        }
    } else if event == "panic" || status == "panic" {
        "panic"
    } else if hang_count > 0 {
        "hang"
    } else if status == "unclean" {
        "unclean"
    } else {
        return None;
    };
    // A hang happens while the game keeps running, so report.txt still says
    // `running` (or later `clean-exit` if it recovered). Show the event from
    // the newest hang report instead of the session's initial state.
    let event = if kind == "hang" {
        latest_hang_event.unwrap_or_else(|| {
            if event.is_empty() || matches!(event.as_str(), "running" | "clean-exit") {
                "main-loop-stall".to_owned()
            } else {
                event
            }
        })
    } else {
        event
    };
    if started_at.is_empty() {
        started_at = run_id.clone();
    }
    Some(HistoryEntry {
        run_id,
        path: dir.to_path_buf(),
        kind,
        event: if event.is_empty() {
            "unknown".to_owned()
        } else {
            event
        },
        started_at,
        code,
        address,
        thread_id,
        hang_count,
        dump_file,
        dump_bytes,
        write_status,
        durability_status,
    })
}

fn collect(dir: &Path) -> Result<Vec<HistoryEntry>, String> {
    let entries = fs::read_dir(dir).map_err(|error| {
        format!(
            "could not read crash history directory {}: {error}",
            dir.display()
        )
    })?;
    let mut history: Vec<_> = entries
        .flatten()
        .filter(|entry| super::is_plain_dir(&entry.path()))
        .filter_map(|entry| parse_entry(&entry.path()))
        .collect();
    history.sort_by(|left, right| {
        right
            .started_at
            .cmp(&left.started_at)
            .then_with(|| right.run_id.cmp(&left.run_id))
    });
    Ok(history)
}

fn run(options: Options) -> Result<String, String> {
    let all = collect(&options.dir)?;
    let total = all.len();
    let shown = total.min(options.limit);
    if options.json {
        return Ok(render_json(&options.dir, total, &all[..shown]));
    }
    let mut out = format!(
        "crash history: {} ({shown} of {total} entries)\n",
        options.dir.display()
    );
    if shown == 0 {
        out.push_str("no crash, hang or unclean-session records\n");
    }
    for entry in &all[..shown] {
        let mut details = format!("event={}", entry.event);
        if let Some(code) = &entry.code {
            details.push_str(&format!(" code={code}"));
        }
        if let Some(address) = &entry.address {
            details.push_str(&format!(" addr={address}"));
        }
        if let Some(thread_id) = &entry.thread_id {
            details.push_str(&format!(" tid={thread_id}"));
        }
        if entry.hang_count > 0 {
            details.push_str(&format!(" hang={}", entry.hang_count));
        }
        if let Some(write_status) = &entry.write_status
            && write_status != "ok"
        {
            details.push_str(&format!(" write_status={write_status}"));
        }
        if let Some(durability_status) = &entry.durability_status
            && durability_status != "ok"
        {
            details.push_str(&format!(" durability_status={durability_status}"));
        }
        let dump = match &entry.dump_file {
            Some(name) => format!("{name} ({})", format_bytes(entry.dump_bytes)),
            None => "none".to_owned(),
        };
        out.push_str(&format!(
            "{}  {:<11}  {}  dump={}  {}\n",
            entry.started_at, entry.kind, details, dump, entry.run_id
        ));
        out.push_str(&format!("  path: {}\n", entry.path.display()));
    }
    Ok(out)
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < MB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{:.2} MB", bytes as f64 / MB)
    }
}

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn render_json(dir: &Path, total: usize, entries: &[HistoryEntry]) -> String {
    let mut out = format!(
        "{{\"dir\":{},\"total\":{},\"shown\":{},\"entries\":[",
        json_string(&dir.display().to_string()),
        total,
        entries.len()
    );
    for (index, entry) in entries.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"run_id\":{},\"path\":{},\"kind\":{},\"event\":{},\"started_at\":{},\"code\":{},\"address\":{},\"thread_id\":{},\"hang_count\":{},\"dump_file\":{},\"dump_bytes\":{},\"write_status\":{},\"durability_status\":{}}}",
            json_string(&entry.run_id),
            json_string(&entry.path.display().to_string()),
            json_string(entry.kind),
            json_string(&entry.event),
            json_string(&entry.started_at),
            entry.code.as_deref().map_or_else(|| "null".to_owned(), json_string),
            entry.address.as_deref().map_or_else(|| "null".to_owned(), json_string),
            entry.thread_id.as_deref().map_or_else(|| "null".to_owned(), json_string),
            entry.hang_count,
            entry.dump_file.as_deref().map_or_else(|| "null".to_owned(), json_string),
            entry.dump_bytes,
            entry.write_status.as_deref().map_or_else(|| "null".to_owned(), json_string),
            entry
                .durability_status
                .as_deref()
                .map_or_else(|| "null".to_owned(), json_string),
        ));
    }
    out.push_str("]}\n");
    out
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    fn fixture_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "vera20k-crash-history-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    #[test]
    fn history_lists_crash_hang_and_unclean_runs_newest_first() {
        let root = fixture_root("list");
        write(
            &root.join("ra2-20261224T164625Z-1/report.txt"),
            "run_id=ra2-20261224T164625Z-1\nstarted_at=2026-12-24T16:46:25Z\nstatus=running\nevent=running\nwrite_status=failed (report evidence may be incomplete)\ndurability_status=failed (fsync did not complete)\n",
        );
        write(
            &root.join("ra2-20261224T164625Z-1/signal.txt"),
            "event=native-crash code=0xc0000005 addr=0x1A9C6000002 tid=13860\n",
        );
        fs::write(
            root.join("ra2-20261224T164625Z-1/minidump.dmp"),
            vec![0u8; 1536],
        )
        .unwrap();
        write(
            &root.join("ra2-20261224T164625Z-1/hang-1.txt"),
            "status=hang\n",
        );

        write(
            &root.join("ra2-20261225T010000Z-2/report.txt"),
            "started_at=2026-12-25T01:00:00Z\nstatus=running\nevent=running\n",
        );
        write(
            &root.join("ra2-20261225T010000Z-2/hang-1.txt"),
            "status=hang\n",
        );
        fs::write(
            root.join("ra2-20261225T010000Z-2/hang-1.dmp"),
            vec![0u8; 2048],
        )
        .unwrap();

        write(
            &root.join("ra2-20261225T020000Z-3/report.txt"),
            "started_at=2026-12-25T02:00:00Z\nstatus=unclean\n",
        );
        write(
            &root.join("ra2-20261225T030000Z-4/report.txt"),
            "started_at=2026-12-25T03:00:00Z\nstatus=clean\nevent=clean-exit\n",
        );
        write(
            &root.join("ra2-20261225T040000Z-5/report.txt"),
            "started_at=2026-12-25T04:00:00Z\nstatus=running\nevent=running\n",
        );

        let entries = collect(&root).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].run_id, "ra2-20261225T020000Z-3");
        assert_eq!(entries[0].kind, "unclean");
        assert_eq!(entries[1].run_id, "ra2-20261225T010000Z-2");
        assert_eq!(entries[1].kind, "hang");
        assert_eq!(entries[1].event, "main-loop-stall");
        assert_eq!(entries[1].hang_count, 1);
        assert_eq!(entries[1].dump_file.as_deref(), Some("hang-1.dmp"));
        assert_eq!(entries[2].kind, "crash");
        assert_eq!(entries[2].code.as_deref(), Some("0xc0000005"));
        assert_eq!(entries[2].address.as_deref(), Some("0x1a9c6000002"));
        assert_eq!(entries[2].thread_id.as_deref(), Some("13860"));
        assert_eq!(entries[2].hang_count, 1);
        assert_eq!(entries[2].dump_file.as_deref(), Some("minidump.dmp"));
        assert_eq!(entries[2].dump_bytes, 1536);
        assert_eq!(
            entries[2].write_status.as_deref(),
            Some("failed (report evidence may be incomplete)")
        );
        assert_eq!(
            entries[2].durability_status.as_deref(),
            Some("failed (fsync did not complete)")
        );

        let text = run(Options {
            dir: root.clone(),
            limit: 2,
            json: false,
        })
        .unwrap();
        assert!(text.contains("2 of 3 entries"), "{text}");
        assert_eq!(text.matches("path:").count(), 2, "{text}");
        let full_text = run(Options {
            dir: root.clone(),
            limit: 3,
            json: false,
        })
        .unwrap();
        assert!(
            full_text.contains("write_status=failed (report evidence may be incomplete)"),
            "{full_text}"
        );
        assert!(
            full_text.contains("durability_status=failed (fsync did not complete)"),
            "{full_text}"
        );
        let json = run(Options {
            dir: root.clone(),
            limit: 3,
            json: true,
        })
        .unwrap();
        assert!(json.contains("\"shown\":3"), "{json}");
        assert!(json.contains("\"kind\":\"hang\""), "{json}");
        assert!(json.contains("\"event\":\"native-crash\""), "{json}");
        assert!(
            json.contains("\"write_status\":\"failed (report evidence may be incomplete)\""),
            "{json}"
        );
        assert!(
            json.contains("\"durability_status\":\"failed (fsync did not complete)\""),
            "{json}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn recovered_hang_after_clean_exit_stays_in_history() {
        let root = fixture_root("recovered-hang");
        let run = root.join("ra2-20261225T060000Z-7");
        write(
            &run.join("report.txt"),
            "started_at=2026-12-25T06:00:00Z\nstatus=clean\nevent=clean-exit\n",
        );
        write(&run.join("hang-1.txt"), "status=hang\n");
        fs::write(run.join("hang-1.dmp"), vec![0u8; 128]).unwrap();
        write(
            &root.join("ra2-20261225T070000Z-8/report.txt"),
            "started_at=2026-12-25T07:00:00Z\nstatus=clean\nevent=clean-exit\n",
        );

        let entries = collect(&root).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].run_id, "ra2-20261225T060000Z-7");
        assert_eq!(entries[0].kind, "hang");
        assert_eq!(entries[0].event, "main-loop-stall");
        assert_eq!(entries[0].hang_count, 1);
        assert_eq!(entries[0].dump_file.as_deref(), Some("hang-1.dmp"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unclean_hang_keeps_hang_kind_and_picks_the_latest_numbered_dump() {
        let root = fixture_root("hang-dumps");
        let run = root.join("ra2-20261225T050000Z-6");
        write(
            &run.join("report.txt"),
            "started_at=2026-12-25T05:00:00Z\nstatus=unclean\nevent=running\n",
        );
        write(
            &run.join("hang-2.txt"),
            "status=hang\nevent=old-hang-event\n",
        );
        write(
            &run.join("hang-10.txt"),
            "status=hang\nevent=main-loop-stall\n",
        );
        fs::write(run.join("hang-2.dmp"), vec![0u8; 222]).unwrap();
        fs::write(run.join("hang-10.dmp"), vec![0u8; 333]).unwrap();

        let entries = collect(&root).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, "hang");
        assert_eq!(entries[0].event, "main-loop-stall");
        assert_eq!(entries[0].hang_count, 2);
        assert_eq!(entries[0].dump_file.as_deref(), Some("hang-10.dmp"));
        assert_eq!(entries[0].dump_bytes, 333);

        fs::write(run.join("minidump.dmp"), vec![0u8; 444]).unwrap();
        let entries = collect(&root).unwrap();
        assert_eq!(entries[0].dump_file.as_deref(), Some("minidump.dmp"));
        assert_eq!(entries[0].dump_bytes, 444);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn timeout_fallback_dump_outranks_hang_dumps_in_history() {
        let root = fixture_root("fallback-dump");
        let run = root.join("ra2-20261225T080000Z-9");
        write(
            &run.join("report.txt"),
            "started_at=2026-12-25T08:00:00Z\nstatus=crash\nevent=native-crash code=0xc0000005 addr=0x1234 tid=42\n",
        );
        write(
            &run.join("hang-1.txt"),
            "status=hang\nevent=main-loop-stall\n",
        );
        fs::write(run.join("hang-1.dmp"), vec![0u8; 128]).unwrap();
        fs::write(run.join("minidump-fallback.dmp"), vec![0u8; 256]).unwrap();

        let entries = collect(&root).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, "crash");
        assert_eq!(
            entries[0].dump_file.as_deref(),
            Some("minidump-fallback.dmp")
        );
        assert_eq!(entries[0].dump_bytes, 256);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn fallback_dump_outranks_a_late_helper_dump_in_history() {
        assert!(dump_rank(MINIDUMP_FALLBACK_NAME) > dump_rank("minidump.dmp"));
        let root = fixture_root("fallback-over-helper");
        let run = root.join("ra2-20261225T090000Z-10");
        write(
            &run.join("report.txt"),
            "started_at=2026-12-25T09:00:00Z\nstatus=crash\nevent=native-crash code=0xc0000005 addr=0x1234 tid=42\ndump_status=ok (in-process best-effort fallback; helper timeout, dump_file=minidump-fallback.dmp)\n",
        );
        fs::write(run.join("minidump.dmp"), vec![0u8; 2048]).unwrap();
        fs::write(run.join("minidump-fallback.dmp"), vec![0u8; 512]).unwrap();

        let entries = collect(&root).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].dump_file.as_deref(),
            Some("minidump-fallback.dmp")
        );
        assert_eq!(entries[0].dump_bytes, 512);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn history_ignores_symlinked_files_in_crash_dirs() {
        use std::os::unix::fs::symlink;

        let root = fixture_root("symlinked-files");
        let outside = root.join("outside.txt");
        write(
            &outside,
            "started_at=2026-12-25T10:00:00Z\nstatus=crash\nevent=native-crash code=0xdeadbeef addr=0x1 tid=1\n",
        );

        let linked_only = root.join("ra2-20261225T100000Z-11");
        fs::create_dir_all(&linked_only).unwrap();
        symlink(&outside, linked_only.join("report.txt")).unwrap();
        symlink(&outside, linked_only.join("signal.txt")).unwrap();
        assert!(collect(&root).unwrap().is_empty());

        fs::remove_dir_all(&linked_only).unwrap();
        let run = root.join("ra2-20261225T110000Z-12");
        write(
            &run.join("report.txt"),
            "started_at=2026-12-25T11:00:00Z\nstatus=crash\nevent=native-crash code=0xc0000005 addr=0x1234 tid=42\n",
        );
        let outside_dump = root.join("outside.dmp");
        fs::write(&outside_dump, vec![0u8; 4096]).unwrap();
        symlink(&outside_dump, run.join("minidump.dmp")).unwrap();
        symlink(&outside, run.join("hang-1.txt")).unwrap();

        let entries = collect(&root).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].hang_count, 0);
        assert_eq!(entries[0].dump_file, None);
        assert_eq!(entries[0].dump_bytes, 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn history_cli_parses_limits_dirs_and_json() {
        let options = parse_cli(&[
            OsString::from("--crash-history"),
            OsString::from("--limit"),
            OsString::from("5"),
            OsString::from("--dir"),
            OsString::from("C:\\logs\\crashes"),
            OsString::from("--json"),
        ])
        .unwrap();
        assert_eq!(options.limit, 5);
        assert!(options.json);
        assert_eq!(options.dir, PathBuf::from("C:\\logs\\crashes"));
        assert!(
            parse_cli(&[
                OsString::from("--crash-history"),
                OsString::from("--limit"),
                OsString::from("0")
            ])
            .is_err()
        );
        assert!(parse_cli(&[OsString::from("--crash-history"), OsString::from("extra")]).is_err());
    }
}
