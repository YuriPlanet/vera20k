use crate::config::{app_data_dir, vera_data_dir};
use crate::vera_cli::{now_unix_ms, prune_old_runs};
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

const KEPT_FAILURE_SNAPSHOTS: usize = 5;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsExportRequest {
    pub pid: Option<u32>,
    pub vera_bin: Option<String>,
    pub run_dir: Option<String>,
    pub dest_path: Option<String>,
    pub exit_summary: Option<Value>,
    pub probe_summary: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsExportResult {
    pub zip_path: String,
    pub file_count: usize,
    pub size_bytes: u64,
}

fn is_sensitive_ini_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "password"
            | "pass"
            | "sessiontoken"
            | "token"
            | "key"
            | "secret"
            | "auth"
            | "authtoken"
            | "tunnelpass"
            | "serverkey"
            | "address"
            | "ip"
            | "playerid"
    ) || lower.contains("password")
        || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("key")
        || lower.contains("ticket")
        || lower.contains("cert")
        || lower.contains("auth")
}

/// Redacts sensitive values in `spawn.ini` while preserving map/rules/house/mode keys for debugging.
pub fn redact_spawn_ini(ini: &str) -> String {
    let mut out = String::with_capacity(ini.len());
    for line in ini.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty()
            && !trimmed.starts_with(';')
            && !trimmed.starts_with('#')
            && !trimmed.starts_with('[')
        {
            if let Some((key, _val)) = line.split_once('=') {
                if is_sensitive_ini_key(key) {
                    out.push_str(key.trim_end());
                    out.push_str("=<REDACTED>\n");
                    continue;
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn diagnostics_root() -> PathBuf {
    app_data_dir().join("diagnostics")
}

/// Persists redacted `spawn.ini` and `spawn_result.json` BEFORE `cleanup_staged_files` removes them.
pub fn save_failure_snapshot(
    pid: u32,
    spawn_ini: Option<&str>,
    spawn_result_bytes: Option<&[u8]>,
) -> Option<PathBuf> {
    let root = diagnostics_root();
    let dir = root.join(format!("run-{pid}"));
    fs::create_dir_all(&dir).ok()?;
    prune_old_runs(&root, "run-", KEPT_FAILURE_SNAPSHOTS);
    if let Some(ini) = spawn_ini {
        let redacted = redact_spawn_ini(ini);
        let _ = fs::write(dir.join("spawn.ini"), redacted.as_bytes());
    }
    if let Some(bytes) = spawn_result_bytes {
        let _ = fs::write(dir.join("spawn_result.json"), bytes);
    }
    Some(dir)
}

fn read_latest_log_from_dirs(dirs: &[PathBuf], max_lines: usize) -> Option<String> {
    let mut candidates: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    for dir in dirs {
        for sub in [dir.join("logs"), dir.clone()] {
            let Ok(entries) = fs::read_dir(&sub) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|ext| {
                            ext.eq_ignore_ascii_case("log") || ext.eq_ignore_ascii_case("txt")
                        })
                {
                    let mtime = e
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(UNIX_EPOCH);
                    candidates.push((p, mtime));
                }
            }
        }
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.1));
    let (latest, _) = candidates.first()?;
    let content = fs::read_to_string(latest).ok()?;
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    Some(lines[start..].join("\n"))
}

/// Pure-Rust spec-compliant ZIP writer using Deflate (method 8) + CRC-32 via `flate2`.
pub fn write_zip_archive(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    let mut central_dir: Vec<u8> = Vec::new();

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| format!("ZIP entry name too long: {name}"))?;
        let uncompressed_len = u32::try_from(data.len())
            .map_err(|_| format!("ZIP entry too large: {name}"))?;

        let mut crc = Crc::new();
        crc.update(data);
        let crc32 = crc.sum();

        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(data)
            .map_err(|e| format!("Failed to compress ZIP entry {name}: {e}"))?;
        let compressed = encoder
            .finish()
            .map_err(|e| format!("Failed to finish ZIP entry {name}: {e}"))?;
        let compressed_len = u32::try_from(compressed.len())
            .map_err(|_| format!("Compressed ZIP entry too large: {name}"))?;

        let local_header_offset =
            u32::try_from(out.len()).map_err(|_| "ZIP archive offset overflow".to_string())?;

        // Local File Header (PK\x03\x04)
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // general purpose bit 11: UTF-8
        out.extend_from_slice(&8u16.to_le_bytes()); // compression method: Deflate
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time (00:00:00)
        out.extend_from_slice(&0x0021u16.to_le_bytes()); // mod date (1980-01-01)
        out.extend_from_slice(&crc32.to_le_bytes());
        out.extend_from_slice(&compressed_len.to_le_bytes());
        out.extend_from_slice(&uncompressed_len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        // Central Directory Header (PK\x01\x02)
        central_dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central_dir.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        central_dir.extend_from_slice(&8u16.to_le_bytes()); // Deflate
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // mod time (00:00:00)
        central_dir.extend_from_slice(&0x0021u16.to_le_bytes()); // mod date (1980-01-01)
        central_dir.extend_from_slice(&crc32.to_le_bytes());
        central_dir.extend_from_slice(&compressed_len.to_le_bytes());
        central_dir.extend_from_slice(&uncompressed_len.to_le_bytes());
        central_dir.extend_from_slice(&name_len.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk number start
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central_dir.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central_dir.extend_from_slice(&local_header_offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);
    }

    let central_dir_offset =
        u32::try_from(out.len()).map_err(|_| "ZIP central directory offset overflow".to_string())?;
    let central_dir_size = u32::try_from(central_dir.len())
        .map_err(|_| "ZIP central directory size overflow".to_string())?;
    let entry_count =
        u16::try_from(entries.len()).map_err(|_| "Too many ZIP entries".to_string())?;

    out.extend_from_slice(&central_dir);

    // End of Central Directory Record (PK\x05\x06)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number
    out.extend_from_slice(&0u16.to_le_bytes()); // start disk
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&central_dir_size.to_le_bytes());
    out.extend_from_slice(&central_dir_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    Ok(out)
}

pub fn export_diagnostics_zip(
    req: &DiagnosticsExportRequest,
) -> Result<DiagnosticsExportResult, String> {
    let mut owned_entries: Vec<(String, Vec<u8>)> = Vec::new();

    let summary = serde_json::json!({
        "launcherVersion": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "exportedEpochMs": now_unix_ms(),
        "pid": req.pid,
        "runDir": req.run_dir,
        "exitSummary": req.exit_summary,
        "probeSummary": req.probe_summary,
    });
    let summary_bytes = serde_json::to_vec_pretty(&summary)
        .map_err(|e| format!("Failed to serialize diagnostics summary: {e}"))?;
    owned_entries.push(("summary.json".to_string(), summary_bytes));

    let snapshot_dir = req.pid.map(|pid| diagnostics_root().join(format!("run-{pid}")));
    let run_path = req
        .run_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    if let Some(ref snap) = snapshot_dir {
        if let Ok(bytes) = fs::read(snap.join("spawn.ini")) {
            owned_entries.push(("spawn.ini".to_string(), bytes));
        }
        if let Ok(bytes) = fs::read(snap.join("spawn_result.json")) {
            owned_entries.push(("spawn_result.json".to_string(), bytes));
        }
    }

    let has_spawn_result = owned_entries.iter().any(|(k, _)| k == "spawn_result.json");
    if !has_spawn_result {
        if let Some(ref rp) = run_path {
            if let Ok(bytes) = fs::read(rp.join("spawn_result.json")) {
                owned_entries.push(("spawn_result.json".to_string(), bytes));
            }
        }
    }

    let mut log_dirs: Vec<PathBuf> = Vec::new();
    if let Some(ref rp) = run_path {
        log_dirs.push(rp.clone());
    }
    log_dirs.push(vera_data_dir(req.vera_bin.as_deref()));

    if let Some(log_text) = read_latest_log_from_dirs(&log_dirs, 400) {
        owned_entries.push(("latest.log".to_string(), log_text.into_bytes()));
    } else if let Some(tail) = req
        .exit_summary
        .as_ref()
        .and_then(|v| v.get("logTail"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        owned_entries.push(("latest.log".to_string(), tail.as_bytes().to_vec()));
    }

    let refs: Vec<(&str, &[u8])> = owned_entries
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_slice()))
        .collect();
    let zip_bytes = write_zip_archive(&refs)?;

    let dest_path = match req
        .dest_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(custom) => PathBuf::from(custom),
        None => diagnostics_root().join(format!("vera20k-diag-{}.zip", now_unix_ms())),
    };

    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create diagnostics output folder: {e}"))?;
        }
    }
    fs::write(&dest_path, &zip_bytes)
        .map_err(|e| format!("Failed to write diagnostics ZIP: {e}"))?;

    Ok(DiagnosticsExportResult {
        zip_path: dest_path.to_string_lossy().to_string(),
        file_count: owned_entries.len(),
        size_bytes: zip_bytes.len() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::DeflateDecoder;
    use std::io::Read;

    #[test]
    fn redact_spawn_ini_strips_secrets_and_keeps_rules() {
        let sample = "[Settings]\nScenario=spawnmap.ini\nGameSpeed=0\nPassword=topsecret\nSessionToken=abc123\nTunnelPass=xyz\nKey=deadbeef\nShortGame=Yes\n";
        let redacted = redact_spawn_ini(sample);
        assert!(redacted.contains("Scenario=spawnmap.ini"));
        assert!(redacted.contains("GameSpeed=0"));
        assert!(redacted.contains("ShortGame=Yes"));
        assert!(redacted.contains("Password=<REDACTED>"));
        assert!(redacted.contains("SessionToken=<REDACTED>"));
        assert!(redacted.contains("TunnelPass=<REDACTED>"));
        assert!(redacted.contains("Key=<REDACTED>"));
        assert!(!redacted.contains("topsecret"));
        assert!(!redacted.contains("abc123"));
        assert!(!redacted.contains("deadbeef"));
    }

    #[test]
    fn redact_spawn_ini_strips_relay_keys_tickets_and_addresses() {
        let sample = "\
[Settings]
Scenario=spawnmap.ini
GameMode=1
ExpectedMapDigest=abcdef0123456789

[Relay]
Address=relay.vera20k.org:4433
PlayerId=42
PacketKey=super-secret-packet-key
PayloadKey=super-secret-payload-key
Ticket=base64-auth-ticket-xyz
OrderingCertificate=cert-blob-999
";
        let redacted = redact_spawn_ini(sample);
        assert!(redacted.contains("Scenario=spawnmap.ini"));
        assert!(redacted.contains("GameMode=1"));
        assert!(redacted.contains("ExpectedMapDigest=abcdef0123456789"));
        assert!(redacted.contains("Address=<REDACTED>"));
        assert!(redacted.contains("PlayerId=<REDACTED>"));
        assert!(redacted.contains("PacketKey=<REDACTED>"));
        assert!(redacted.contains("PayloadKey=<REDACTED>"));
        assert!(redacted.contains("Ticket=<REDACTED>"));
        assert!(redacted.contains("OrderingCertificate=<REDACTED>"));
        assert!(!redacted.contains("super-secret-packet-key"));
        assert!(!redacted.contains("super-secret-payload-key"));
        assert!(!redacted.contains("base64-auth-ticket-xyz"));
        assert!(!redacted.contains("cert-blob-999"));
        assert!(!redacted.contains("relay.vera20k.org"));
    }

    #[test]
    fn zip_archive_roundtrips_with_deflate_decoder() {
        let payload_a = b"{\"ok\":true,\"engine\":\"vera20k\"}\n";
        let payload_b = b"[Settings]\nScenario=spawnmap.ini\nCredits=10000\n";
        let zip = write_zip_archive(&[("summary.json", payload_a), ("spawn.ini", payload_b)])
            .expect("zip write succeeds");

        // Verify Local File Header magic
        assert_eq!(&zip[0..4], b"PK\x03\x04");
        // Verify EOCD magic at tail
        assert_eq!(&zip[zip.len() - 22..zip.len() - 18], b"PK\x05\x06");

        // Parse first entry and decompress raw deflate payload
        let crc_stored = u32::from_le_bytes(zip[14..18].try_into().unwrap());
        let comp_len = u32::from_le_bytes(zip[18..22].try_into().unwrap()) as usize;
        let uncomp_len = u32::from_le_bytes(zip[22..26].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes(zip[26..28].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(zip[28..30].try_into().unwrap()) as usize;
        let name = std::str::from_utf8(&zip[30..30 + name_len]).unwrap();
        assert_eq!(name, "summary.json");
        assert_eq!(uncomp_len, payload_a.len());

        let data_start = 30 + name_len + extra_len;
        let compressed = &zip[data_start..data_start + comp_len];
        let mut decoder = DeflateDecoder::new(compressed);
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, payload_a);

        let mut crc = Crc::new();
        crc.update(&decoded);
        assert_eq!(crc.sum(), crc_stored);

        // Verify Central Directory header signature exists
        let cd_offset = u32::from_le_bytes(zip[zip.len() - 6..zip.len() - 2].try_into().unwrap()) as usize;
        assert_eq!(&zip[cd_offset..cd_offset + 4], b"PK\x01\x02");
    }
}
