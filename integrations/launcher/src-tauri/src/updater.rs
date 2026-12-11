use crate::config::{self, app_data_dir};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;

pub const ENGINE_DOWNLOAD_BASE: &str = "https://downloads.vera20k.org/";
pub const ENGINE_UPDATE_PUBKEY_B64: &str = "K5gI254Z8K4QrkyNgfGeZfrNtmmuueyGoCYYEiqDDms=";
pub const ENGINE_GITHUB_RELEASES_URL: &str = "https://github.com/YuriPlanet/vera20k/releases/latest";
pub const LAUNCHER_GITHUB_LATEST_API: &str =
    "https://api.github.com/repos/YuriPlanet/vera20k/releases?per_page=20";
pub const LAUNCHER_GITHUB_RELEASES_URL: &str =
    "https://github.com/YuriPlanet/vera20k/releases";
const LEGACY_LAUNCHER_TAG_PREFIX: &str = "launcher-v";

const SUPPORTED_UPDATER_VERSION: u32 = 1;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_SIGNATURE_BYTES: usize = 1024;
const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
const LAUNCHER_USER_AGENT: &str = concat!(
    "VERA20k-Desktop-Launcher/",
    env!("CARGO_PKG_VERSION"),
    " (+https://vera20k.org)"
);

#[cfg(windows)]
const VERA_INNO_APP_ID: &[u8] = b"{9C9BFC32-A7B8-48ED-A428-72333354BDDB}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl SemVer {
    /// Parses a `MAJOR.MINOR.PATCH` version string, stripping a leading `v`/`V`
    /// and ignoring trailing build/commit suffixes after `:`, `-`, `+`, or whitespace.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let stripped = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let core = stripped
            .split(|c: char| matches!(c, ':' | '-' | '+') || c.is_whitespace())
            .next()?;
        let mut parts = core.split('.');
        let mut parse_part = || -> Option<u32> {
            let digits = parts.next()?;
            let canonical = digits == "0"
                || (!digits.is_empty()
                    && digits.len() <= 9
                    && !digits.starts_with('0')
                    && digits.bytes().all(|b| b.is_ascii_digit()));
            canonical.then(|| digits.parse().ok()).flatten()
        };
        let major = parse_part()?;
        let minor = parse_part()?;
        let patch = parse_part()?;
        parts.next().is_none().then_some(Self {
            major,
            minor,
            patch,
        })
    }

    /// Parses a strict canonical `MAJOR.MINOR.PATCH` string with no prefix or suffix.
    pub fn parse_strict(raw: &str) -> Option<Self> {
        let parsed = Self::parse(raw)?;
        (raw == parsed.to_string()).then_some(parsed)
    }
}

impl std::fmt::Display for SemVer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

pub fn current_platform_key() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "windows"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "macos"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "macos-x64"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "linux"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "linux-arm64"
    } else {
        "unknown"
    }
}

fn installer_suffix(platform: &str) -> Option<&'static str> {
    match platform {
        "windows" => Some("-windows-x64-setup.exe"),
        "macos" => Some("-macos-arm64.dmg"),
        "macos-x64" => Some("-macos-x64.dmg"),
        "linux" => Some("-linux-x64.AppImage"),
        "linux-arm64" => Some("-linux-arm64.AppImage"),
        _ => None,
    }
}

fn launcher_manifest_target(platform: &str) -> Option<(&'static str, &'static str)> {
    match platform {
        "windows" => Some(("windows", "-windows-x64-setup.exe")),
        "macos" | "macos-x64" => Some(("macos", "-macos-universal.dmg")),
        "linux" => Some(("linux", "-linux-x64.deb")),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineUpdateInfo {
    pub current_version: Option<String>,
    pub latest_version: Option<String>,
    pub latest_tag: Option<String>,
    pub update_available: bool,
    pub verified: bool,
    pub verification_status: String,
    pub notes: Vec<String>,
    pub installer_name: Option<String>,
    pub installer_url: Option<String>,
    pub installer_sha256: Option<String>,
    pub installer_size: Option<u64>,
    pub release_page_url: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherUpdateInfo {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub latest_tag: Option<String>,
    pub update_available: bool,
    pub verified: bool,
    pub verification_status: String,
    pub notes: Vec<String>,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub installer_sha256: Option<String>,
    pub installer_size: Option<u64>,
    pub release_page_url: String,
    pub published_at: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub checked_epoch_ms: u64,
    pub platform: String,
    pub engine: EngineUpdateInfo,
    pub launcher: LauncherUpdateInfo,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallerDownloadProgress {
    pub target: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    pub filename: String,
    pub phase: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallerDownloadResult {
    pub path: String,
    pub filename: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub reused_cached: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallApplyResult {
    pub mode: String,
    pub installed_bin: Option<String>,
}

#[derive(Default)]
pub struct DownloadState {
    in_progress: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
}

impl DownloadState {
    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
    }

    fn try_begin(&self) -> Result<DownloadGuard, String> {
        if self
            .in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("An installer download is already in progress.".to_string());
        }
        self.cancel.store(false, Ordering::SeqCst);
        Ok(DownloadGuard {
            in_progress: Arc::clone(&self.in_progress),
            cancel: Arc::clone(&self.cancel),
            cancel_notify: Arc::clone(&self.cancel_notify),
        })
    }
}

struct DownloadGuard {
    in_progress: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
}

impl DownloadGuard {
    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    async fn cancelled(&self) {
        loop {
            let notified = self.cancel_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_cancelled() {
                return;
            }
            notified.await;
            if self.is_cancelled() {
                return;
            }
        }
    }
}

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        self.in_progress.store(false, Ordering::SeqCst);
    }
}

#[derive(Debug, Deserialize)]
struct ManifestHeader {
    version: String,
    tag: String,
    #[serde(default)]
    updater: u32,
    #[serde(default)]
    update_key: Option<String>,
    #[serde(default)]
    notes: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ManifestFiles {
    #[serde(default)]
    files: BTreeMap<String, ManifestFileEntry>,
    #[serde(default)]
    launcher_files: BTreeMap<String, ManifestFileEntry>,
}

#[derive(Debug, Deserialize)]
struct ManifestFileEntry {
    key: String,
    name: String,
    sha256: String,
    size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedRelease {
    pub version: SemVer,
    pub tag: String,
    pub key: String,
    pub name: String,
    pub sha256: String,
    pub size: u64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestOffer {
    Verified(VerifiedRelease),
    Manual {
        version: SemVer,
        tag: String,
        notes: Vec<String>,
    },
    NewKey {
        version: SemVer,
        tag: String,
    },
}

enum VerifiedHeader {
    Trusted {
        version: SemVer,
        tag: String,
        notes: Vec<String>,
    },
    Manual {
        version: SemVer,
        tag: String,
        notes: Vec<String>,
    },
    NewKey {
        version: SemVer,
        tag: String,
    },
}

fn decode_pubkey(b64: &str) -> Option<[u8; 32]> {
    base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()?
        .try_into()
        .ok()
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn verify_signed_manifest_header(
    manifest_bytes: &[u8],
    sig_bytes: &[u8],
    pubkey_b64: &str,
) -> Result<VerifiedHeader, String> {
    let header: ManifestHeader =
        serde_json::from_slice(manifest_bytes).map_err(|e| format!("Invalid manifest JSON: {e}"))?;
    let version = SemVer::parse_strict(&header.version)
        .ok_or_else(|| format!("Manifest has invalid version: {}", header.version))?;
    let expected_tag = format!("v{version}");
    if header.tag != expected_tag {
        return Err(format!(
            "Manifest tag {} does not match version {}",
            header.tag, version
        ));
    }

    let sig_text = std::str::from_utf8(sig_bytes)
        .map_err(|_| "Manifest signature is not valid UTF-8".to_string())?
        .trim();
    let signature = base64::engine::general_purpose::STANDARD
        .decode(sig_text)
        .map_err(|e| format!("Manifest signature is not valid base64: {e}"))?;

    let pinned_key = decode_pubkey(pubkey_b64)
        .ok_or_else(|| "Pinned Ed25519 update public key is malformed".to_string())?;
    let signed_by = |key: &[u8]| {
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
            .verify(manifest_bytes, &signature)
            .is_ok()
    };

    if !signed_by(&pinned_key) {
        let rotated = header.update_key.as_deref().and_then(decode_pubkey);
        if rotated.is_some_and(|k| signed_by(&k)) {
            return Ok(VerifiedHeader::NewKey {
                version,
                tag: expected_tag,
            });
        }
        return Err("Manifest Ed25519 signature verification failed".to_string());
    }

    if header.updater > SUPPORTED_UPDATER_VERSION {
        return Ok(VerifiedHeader::Manual {
            version,
            tag: expected_tag,
            notes: header.notes,
        });
    }

    Ok(VerifiedHeader::Trusted {
        version,
        tag: expected_tag,
        notes: header.notes,
    })
}

fn validate_manifest_file_entry(
    entry: &ManifestFileEntry,
    version: SemVer,
    tag: String,
    expected_name: &str,
    notes: Vec<String>,
) -> Result<VerifiedRelease, String> {
    let safe_name = !entry.name.starts_with('.')
        && entry
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !safe_name || entry.name != expected_name {
        return Err(format!(
            "Manifest names unexpected installer file: {}",
            entry.name
        ));
    }

    let expected_key = format!("releases/v{version}/{}", entry.name);
    if entry.key != expected_key {
        return Err(format!(
            "Manifest names unexpected installer key: {}",
            entry.key
        ));
    }

    if !(1..=MAX_INSTALLER_BYTES).contains(&entry.size) {
        return Err(format!(
            "Manifest installer size {} is out of allowed bounds",
            entry.size
        ));
    }

    let sha_lower = entry.sha256.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&sha_lower) {
        return Err("Manifest installer SHA-256 is malformed".to_string());
    }

    Ok(VerifiedRelease {
        version,
        tag,
        key: entry.key.clone(),
        name: entry.name.clone(),
        sha256: sha_lower,
        size: entry.size,
        notes,
    })
}

/// Cryptographically verifies a VERA20k release manifest (`latest.json`) and its
/// base64 Ed25519 signature (`manifest.json.sig`) against the pinned update public key
/// for the game engine's `files` table.
pub fn verify_engine_manifest(
    manifest_bytes: &[u8],
    sig_bytes: &[u8],
    pubkey_b64: &str,
    platform: &str,
) -> Result<ManifestOffer, String> {
    let (version, expected_tag, notes) =
        match verify_signed_manifest_header(manifest_bytes, sig_bytes, pubkey_b64)? {
            VerifiedHeader::NewKey { version, tag } => {
                return Ok(ManifestOffer::NewKey { version, tag })
            }
            VerifiedHeader::Manual {
                version,
                tag,
                notes,
            } => {
                return Ok(ManifestOffer::Manual {
                    version,
                    tag,
                    notes,
                })
            }
            VerifiedHeader::Trusted {
                version,
                tag,
                notes,
            } => (version, tag, notes),
        };

    let Some(suffix) = installer_suffix(platform) else {
        return Ok(ManifestOffer::Manual {
            version,
            tag: expected_tag,
            notes,
        });
    };

    let files_doc: ManifestFiles = serde_json::from_slice(manifest_bytes)
        .map_err(|e| format!("Invalid manifest files table: {e}"))?;
    let Some(entry) = files_doc.files.get(platform) else {
        return Ok(ManifestOffer::Manual {
            version,
            tag: expected_tag,
            notes,
        });
    };

    let expected_name = format!("vera20k-{version}{suffix}");
    validate_manifest_file_entry(entry, version, expected_tag, &expected_name, notes)
        .map(ManifestOffer::Verified)
}

/// Cryptographically verifies a VERA20k release manifest (`latest.json`) and its
/// base64 Ed25519 signature (`manifest.json.sig`) for the desktop launcher's
/// `launcher_files` table. Returns `Ok(None)` when the signed manifest predates
/// `launcher_files` so callers can fall back to GitHub Releases.
pub fn verify_launcher_manifest(
    manifest_bytes: &[u8],
    sig_bytes: &[u8],
    pubkey_b64: &str,
    platform: &str,
) -> Result<Option<ManifestOffer>, String> {
    let (version, expected_tag, notes) =
        match verify_signed_manifest_header(manifest_bytes, sig_bytes, pubkey_b64)? {
            VerifiedHeader::NewKey { version, tag } => {
                return Ok(Some(ManifestOffer::NewKey { version, tag }))
            }
            VerifiedHeader::Manual {
                version,
                tag,
                notes,
            } => {
                return Ok(Some(ManifestOffer::Manual {
                    version,
                    tag,
                    notes,
                }))
            }
            VerifiedHeader::Trusted {
                version,
                tag,
                notes,
            } => (version, tag, notes),
        };

    let files_doc: ManifestFiles = serde_json::from_slice(manifest_bytes)
        .map_err(|e| format!("Invalid manifest files table: {e}"))?;
    if files_doc.launcher_files.is_empty() {
        return Ok(None);
    }

    let Some((manifest_key, suffix)) = launcher_manifest_target(platform) else {
        return Ok(Some(ManifestOffer::Manual {
            version,
            tag: expected_tag,
            notes,
        }));
    };

    let Some(entry) = files_doc.launcher_files.get(manifest_key) else {
        return Ok(Some(ManifestOffer::Manual {
            version,
            tag: expected_tag,
            notes,
        }));
    };

    let expected_name = format!("vera20k-launcher-{version}{suffix}");
    validate_manifest_file_entry(entry, version, expected_tag, &expected_name, notes)
        .map(|r| Some(ManifestOffer::Verified(r)))
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseDoc {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAssetDoc>,
}

#[derive(Debug, Deserialize)]
struct GitHubAssetDoc {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    digest: Option<String>,
}

fn parse_github_asset_sha256(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    let hex_part = raw.strip_prefix("sha256:").unwrap_or(raw).to_ascii_lowercase();
    is_valid_sha256_hex(&hex_part).then_some(hex_part)
}

fn is_pure_markdown_link(text: &str) -> bool {
    let Some((_, tail)) = text.strip_prefix('[').and_then(|s| s.split_once("](")) else {
        return false;
    };
    tail.strip_suffix(')')
        .is_some_and(|url| !url.is_empty() && !url.contains(')'))
}

fn parse_markdown_bullets(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            let clean = rest.trim();
            if !clean.is_empty() && !is_pure_markdown_link(clean) {
                out.push(clean.to_string());
            }
        }
        if out.len() >= 10 {
            break;
        }
    }
    if out.is_empty() {
        for line in body
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            out.push(line.to_string());
            if out.len() >= 5 {
                break;
            }
        }
    }
    out
}

fn pick_legacy_launcher_asset<'a>(
    assets: &'a [GitHubAssetDoc],
    platform: &str,
) -> Option<&'a GitHubAssetDoc> {
    if platform == "macos" {
        if let Some(exact) = assets.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.ends_with(".dmg")
                && (lower.contains("aarch64")
                    || lower.contains("arm64")
                    || lower.contains("universal"))
        }) {
            return Some(exact);
        }
        return assets.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.ends_with(".dmg")
                && !lower.contains("x64")
                && !lower.contains("x86_64")
                && !lower.contains("intel")
        });
    }
    let matches_platform = |name: &str| {
        let lower = name.to_ascii_lowercase();
        match platform {
            "macos-x64" => {
                lower.ends_with(".dmg")
                    && (lower.contains("universal")
                        || lower.contains("x64")
                        || lower.contains("x86_64")
                        || lower.contains("intel"))
            }
            "windows" => {
                lower.ends_with(".msi") || lower.ends_with("-setup.exe") || lower.ends_with(".exe")
            }
            "linux" => lower.ends_with(".appimage") || lower.ends_with(".deb"),
            _ => false,
        }
    };
    assets.iter().find(|a| matches_platform(&a.name))
}

fn parse_legacy_launcher_tag_semver(tag: &str) -> Option<SemVer> {
    let trimmed = tag.trim();
    if trimmed.len() <= LEGACY_LAUNCHER_TAG_PREFIX.len()
        || !trimmed[..LEGACY_LAUNCHER_TAG_PREFIX.len()]
            .eq_ignore_ascii_case(LEGACY_LAUNCHER_TAG_PREFIX)
    {
        return None;
    }
    SemVer::parse_strict(&trimmed[LEGACY_LAUNCHER_TAG_PREFIX.len()..])
}

fn match_github_launcher_release(
    doc: &GitHubReleaseDoc,
    platform: &str,
) -> Option<(SemVer, Option<usize>)> {
    if doc.draft || doc.prerelease {
        return None;
    }
    let tag = doc.tag_name.trim();
    if let Some(raw_ver) = tag.strip_prefix('v') {
        let version = SemVer::parse_strict(raw_ver)?;
        // Only unified releases that actually ship `vera20k-launcher-*` assets qualify,
        // so engine-only releases (<= v0.4.8) are never mistaken for launcher releases.
        let has_any_launcher = doc
            .assets
            .iter()
            .any(|a| a.name.starts_with(&format!("vera20k-launcher-{version}-")));
        if !has_any_launcher {
            return None;
        }
        let picked_idx = launcher_manifest_target(platform).and_then(|(_, suffix)| {
            let expected = format!("vera20k-launcher-{version}{suffix}");
            doc.assets.iter().position(|a| a.name == expected)
        });
        return Some((version, picked_idx));
    }

    let version = parse_legacy_launcher_tag_semver(tag)?;
    let picked_idx = pick_legacy_launcher_asset(&doc.assets, platform)
        .and_then(|picked| doc.assets.iter().position(|a| std::ptr::eq(a, picked)));
    Some((version, picked_idx))
}

fn empty_launcher_update_info(current_version_str: &str) -> LauncherUpdateInfo {
    LauncherUpdateInfo {
        current_version: current_version_str.to_string(),
        latest_version: None,
        latest_tag: None,
        update_available: false,
        verified: false,
        verification_status: "none".to_string(),
        notes: Vec::new(),
        asset_name: None,
        asset_url: None,
        installer_sha256: None,
        installer_size: None,
        release_page_url: LAUNCHER_GITHUB_RELEASES_URL.to_string(),
        published_at: None,
        error: None,
    }
}

fn launcher_update_info_from_github_doc(
    doc: GitHubReleaseDoc,
    latest_ver: SemVer,
    picked_idx: Option<usize>,
    current_version_str: &str,
) -> LauncherUpdateInfo {
    let current_ver = SemVer::parse(current_version_str);
    let update_available = current_ver.is_some_and(|cur| latest_ver > cur);
    let picked = picked_idx.and_then(|idx| doc.assets.get(idx));
    let notes = doc
        .body
        .as_deref()
        .map(parse_markdown_bullets)
        .unwrap_or_default();
    let release_page_url = doc
        .html_url
        .filter(|u| validate_updater_url(u).is_ok())
        .unwrap_or_else(|| LAUNCHER_GITHUB_RELEASES_URL.to_string());
    let sha = picked.and_then(|a| parse_github_asset_sha256(a.digest.as_deref()));
    let size = picked.and_then(|a| a.size).filter(|&s| (1..=MAX_INSTALLER_BYTES).contains(&s));

    LauncherUpdateInfo {
        current_version: current_version_str.to_string(),
        latest_version: Some(latest_ver.to_string()),
        latest_tag: Some(doc.tag_name),
        update_available,
        verified: sha.is_some(),
        verification_status: "github".to_string(),
        notes,
        asset_name: picked.map(|a| a.name.clone()),
        asset_url: picked
            .map(|a| a.browser_download_url.clone())
            .filter(|u| validate_updater_url(u).is_ok()),
        installer_sha256: sha,
        installer_size: size,
        release_page_url,
        published_at: doc.published_at,
        error: None,
    }
}

pub fn parse_github_launcher_release(
    body_bytes: &[u8],
    current_version_str: &str,
    platform: &str,
) -> Result<LauncherUpdateInfo, String> {
    if let Ok(docs) = serde_json::from_slice::<Vec<GitHubReleaseDoc>>(body_bytes) {
        let mut best: Option<(SemVer, Option<usize>, GitHubReleaseDoc)> = None;
        for doc in docs {
            let Some((ver, picked_idx)) = match_github_launcher_release(&doc, platform) else {
                continue;
            };
            if best.as_ref().is_none_or(|(best_ver, _, _)| ver > *best_ver) {
                best = Some((ver, picked_idx, doc));
            }
        }
        return Ok(match best {
            Some((ver, picked_idx, doc)) => {
                launcher_update_info_from_github_doc(doc, ver, picked_idx, current_version_str)
            }
            None => empty_launcher_update_info(current_version_str),
        });
    }

    let doc: GitHubReleaseDoc = serde_json::from_slice(body_bytes)
        .map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
    let Some((latest_ver, picked_idx)) = match_github_launcher_release(&doc, platform) else {
        return Ok(empty_launcher_update_info(current_version_str));
    };
    Ok(launcher_update_info_from_github_doc(
        doc,
        latest_ver,
        picked_idx,
        current_version_str,
    ))
}

fn build_http_client(timeout_secs: u64, allow_redirects: bool) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(LAUNCHER_USER_AGENT)
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(timeout_secs))
        .https_only(true);
    if !allow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    builder
        .build()
        .map_err(|e| format!("Failed to initialize HTTPS client: {e}"))
}

async fn fetch_bounded_bytes(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Network error fetching {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} fetching {url}", resp.status()));
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed reading response from {url}: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("Response from {url} exceeded {max_bytes} byte limit"));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

async fn fetch_raw_r2_manifest_and_sig(
    client: &reqwest::Client,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let latest_url = format!("{ENGINE_DOWNLOAD_BASE}latest.json");
    let manifest_bytes = fetch_bounded_bytes(client, &latest_url, MAX_MANIFEST_BYTES).await?;

    // Extract version before verification solely to locate the matching signature path.
    let header: ManifestHeader = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("Invalid latest.json manifest: {e}"))?;
    let ver = SemVer::parse_strict(&header.version)
        .ok_or_else(|| format!("Invalid version in latest.json: {}", header.version))?;
    let sig_url = format!("{ENGINE_DOWNLOAD_BASE}releases/v{ver}/manifest.json.sig");
    let sig_bytes = fetch_bounded_bytes(client, &sig_url, MAX_SIGNATURE_BYTES).await?;
    Ok((manifest_bytes, sig_bytes))
}

async fn fetch_verified_engine_offer(
    client: &reqwest::Client,
    platform: &str,
) -> Result<ManifestOffer, String> {
    let (manifest_bytes, sig_bytes) = fetch_raw_r2_manifest_and_sig(client).await?;
    verify_engine_manifest(&manifest_bytes, &sig_bytes, ENGINE_UPDATE_PUBKEY_B64, platform)
}

fn engine_info_from_offer(
    offer: Result<ManifestOffer, String>,
    current_engine_version: Option<&str>,
) -> EngineUpdateInfo {
    let current_parsed = current_engine_version.and_then(SemVer::parse);
    let current_display = current_parsed
        .map(|v| v.to_string())
        .or_else(|| {
            current_engine_version
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });

    match offer {
        Ok(ManifestOffer::Verified(rel)) => {
            let update_available = current_parsed.is_some_and(|cur| rel.version > cur);
            EngineUpdateInfo {
                current_version: current_display,
                latest_version: Some(rel.version.to_string()),
                latest_tag: Some(rel.tag),
                update_available,
                verified: true,
                verification_status: "verified".to_string(),
                notes: rel.notes,
                installer_name: Some(rel.name),
                installer_url: Some(format!("{ENGINE_DOWNLOAD_BASE}{}", rel.key)),
                installer_sha256: Some(rel.sha256),
                installer_size: Some(rel.size),
                release_page_url: ENGINE_GITHUB_RELEASES_URL.to_string(),
                error: None,
            }
        }
        Ok(ManifestOffer::Manual {
            version,
            tag,
            notes,
        }) => {
            let update_available = current_parsed.is_some_and(|cur| version > cur);
            EngineUpdateInfo {
                current_version: current_display,
                latest_version: Some(version.to_string()),
                latest_tag: Some(tag),
                update_available,
                verified: true,
                verification_status: "manual".to_string(),
                notes,
                installer_name: None,
                installer_url: None,
                installer_sha256: None,
                installer_size: None,
                release_page_url: ENGINE_GITHUB_RELEASES_URL.to_string(),
                error: None,
            }
        }
        Ok(ManifestOffer::NewKey { version, tag }) => {
            let update_available = current_parsed.is_some_and(|cur| version > cur);
            EngineUpdateInfo {
                current_version: current_display,
                latest_version: Some(version.to_string()),
                latest_tag: Some(tag),
                update_available,
                verified: false,
                verification_status: "new_key".to_string(),
                notes: Vec::new(),
                installer_name: None,
                installer_url: None,
                installer_sha256: None,
                installer_size: None,
                release_page_url: ENGINE_GITHUB_RELEASES_URL.to_string(),
                error: None,
            }
        }
        Err(err) => EngineUpdateInfo {
            current_version: current_display,
            latest_version: None,
            latest_tag: None,
            update_available: false,
            verified: false,
            verification_status: "unavailable".to_string(),
            notes: Vec::new(),
            installer_name: None,
            installer_url: None,
            installer_sha256: None,
            installer_size: None,
            release_page_url: ENGINE_GITHUB_RELEASES_URL.to_string(),
            error: Some(err),
        },
    }
}

fn launcher_info_from_r2_offer(offer: ManifestOffer, current_ver_str: &str) -> LauncherUpdateInfo {
    let current_parsed = SemVer::parse(current_ver_str);
    match offer {
        ManifestOffer::Verified(rel) => {
            let update_available = current_parsed.is_some_and(|cur| rel.version > cur);
            LauncherUpdateInfo {
                current_version: current_ver_str.to_string(),
                latest_version: Some(rel.version.to_string()),
                latest_tag: Some(rel.tag),
                update_available,
                verified: true,
                verification_status: "verified".to_string(),
                notes: rel.notes,
                asset_name: Some(rel.name),
                asset_url: Some(format!("{ENGINE_DOWNLOAD_BASE}{}", rel.key)),
                installer_sha256: Some(rel.sha256),
                installer_size: Some(rel.size),
                release_page_url: ENGINE_GITHUB_RELEASES_URL.to_string(),
                published_at: None,
                error: None,
            }
        }
        ManifestOffer::Manual {
            version,
            tag,
            notes,
        } => {
            let update_available = current_parsed.is_some_and(|cur| version > cur);
            LauncherUpdateInfo {
                current_version: current_ver_str.to_string(),
                latest_version: Some(version.to_string()),
                latest_tag: Some(tag),
                update_available,
                verified: true,
                verification_status: "manual".to_string(),
                notes,
                asset_name: None,
                asset_url: None,
                installer_sha256: None,
                installer_size: None,
                release_page_url: ENGINE_GITHUB_RELEASES_URL.to_string(),
                published_at: None,
                error: None,
            }
        }
        ManifestOffer::NewKey { version, tag } => {
            let update_available = current_parsed.is_some_and(|cur| version > cur);
            LauncherUpdateInfo {
                current_version: current_ver_str.to_string(),
                latest_version: Some(version.to_string()),
                latest_tag: Some(tag),
                update_available,
                verified: false,
                verification_status: "new_key".to_string(),
                notes: Vec::new(),
                asset_name: None,
                asset_url: None,
                installer_sha256: None,
                installer_size: None,
                release_page_url: ENGINE_GITHUB_RELEASES_URL.to_string(),
                published_at: None,
                error: None,
            }
        }
    }
}

async fn check_launcher_update_github(
    client: &reqwest::Client,
    current_ver: &str,
    platform: &str,
) -> LauncherUpdateInfo {
    let resp = match client
        .get(LAUNCHER_GITHUB_LATEST_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            let mut info = empty_launcher_update_info(current_ver);
            info.verification_status = "unavailable".to_string();
            info.error = Some(format!("Network error checking launcher releases: {e}"));
            return info;
        }
    };

    if resp.status().as_u16() == 404 {
        return empty_launcher_update_info(current_ver);
    }

    if !resp.status().is_success() {
        let mut info = empty_launcher_update_info(current_ver);
        info.verification_status = "unavailable".to_string();
        info.error = Some(format!("GitHub releases returned HTTP {}", resp.status()));
        return info;
    }

    let mut bytes = Vec::new();
    let mut resp = resp;
    while let Some(chunk) = match resp.chunk().await {
        Ok(c) => c,
        Err(e) => {
            let mut info = empty_launcher_update_info(current_ver);
            info.verification_status = "unavailable".to_string();
            info.error = Some(format!("Failed reading GitHub release response: {e}"));
            return info;
        }
    } {
        if bytes.len().saturating_add(chunk.len()) > 512 * 1024 {
            let mut info = empty_launcher_update_info(current_ver);
            info.verification_status = "unavailable".to_string();
            info.error = Some("GitHub release metadata exceeded size limit.".to_string());
            return info;
        }
        bytes.extend_from_slice(&chunk);
    }

    match parse_github_launcher_release(&bytes, current_ver, platform) {
        Ok(info) => info,
        Err(err) => {
            let mut info = empty_launcher_update_info(current_ver);
            info.verification_status = "unavailable".to_string();
            info.error = Some(err);
            info
        }
    }
}

pub async fn check_all_updates(
    current_engine_version: Option<String>,
) -> Result<UpdateCheckResult, String> {
    let r2_client = build_http_client(15, false)?;
    let platform = current_platform_key();
    let current_launcher_ver = env!("CARGO_PKG_VERSION");

    let (engine, launcher) = match fetch_raw_r2_manifest_and_sig(&r2_client).await {
        Ok((manifest_bytes, sig_bytes)) => {
            let eng_offer = verify_engine_manifest(
                &manifest_bytes,
                &sig_bytes,
                ENGINE_UPDATE_PUBKEY_B64,
                platform,
            );
            let engine = engine_info_from_offer(eng_offer, current_engine_version.as_deref());
            let launcher = match verify_launcher_manifest(
                &manifest_bytes,
                &sig_bytes,
                ENGINE_UPDATE_PUBKEY_B64,
                platform,
            ) {
                Ok(Some(offer)) => launcher_info_from_r2_offer(offer, current_launcher_ver),
                Ok(None) => {
                    // Manifest predates `launcher_files` (e.g. v0.4.8): check GitHub Releases.
                    let gh_client = build_http_client(15, true)?;
                    check_launcher_update_github(&gh_client, current_launcher_ver, platform).await
                }
                Err(err) => {
                    let mut info = empty_launcher_update_info(current_launcher_ver);
                    info.verification_status = "unavailable".to_string();
                    info.error = Some(err);
                    info
                }
            };
            (engine, launcher)
        }
        Err(r2_err) => {
            let engine = engine_info_from_offer(Err(r2_err), current_engine_version.as_deref());
            let gh_client = build_http_client(15, true)?;
            let launcher =
                check_launcher_update_github(&gh_client, current_launcher_ver, platform).await;
            (engine, launcher)
        }
    };

    let checked_epoch_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok(UpdateCheckResult {
        checked_epoch_ms,
        platform: platform.to_string(),
        engine,
        launcher,
    })
}

fn hash_file_sha256(path: &Path) -> Result<(String, u64), String> {
    let mut file =
        File::open(path).map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((hex::encode(hasher.finalize()), total))
}

fn downloads_dir() -> PathBuf {
    app_data_dir().join("downloads")
}

struct VerifiedAssetSpec<'a> {
    target: &'a str,
    filename: &'a str,
    download_url: &'a str,
    allow_redirects: bool,
    expected_size: u64,
    expected_sha256: &'a str,
}

async fn download_verified_asset(
    app: &AppHandle,
    guard: &DownloadGuard,
    spec: VerifiedAssetSpec<'_>,
) -> Result<InstallerDownloadResult, String> {
    let VerifiedAssetSpec {
        target,
        filename,
        download_url,
        allow_redirects,
        expected_size,
        expected_sha256,
    } = spec;
    let safe_name = !filename.is_empty()
        && !filename.starts_with('.')
        && filename
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !safe_name {
        return Err(format!("Refusing unsafe installer filename: {filename}"));
    }
    if !(1..=MAX_INSTALLER_BYTES).contains(&expected_size) {
        return Err(format!(
            "Installer size {expected_size} is out of allowed bounds"
        ));
    }
    let sha_lower = expected_sha256.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&sha_lower) {
        return Err("Expected installer SHA-256 is malformed.".to_string());
    }

    let dl_dir = downloads_dir();
    fs::create_dir_all(&dl_dir)
        .map_err(|e| format!("Failed to create downloads directory: {e}"))?;
    let final_path = dl_dir.join(filename);

    // Instant reuse if the exact verified installer is already cached on disk.
    if final_path.is_file() {
        let fp = final_path.clone();
        let hash_res = tokio::task::spawn_blocking(move || hash_file_sha256(&fp))
            .await
            .ok()
            .and_then(Result::ok);
        if let Some((existing_sha, existing_size)) = hash_res {
            if existing_sha == sha_lower && existing_size == expected_size {
                let _ = app.emit(
                    "installer-download-progress",
                    InstallerDownloadProgress {
                        target: target.to_string(),
                        downloaded_bytes: expected_size,
                        total_bytes: expected_size,
                        percent: 100,
                        filename: filename.to_string(),
                        phase: "done".to_string(),
                    },
                );
                return Ok(InstallerDownloadResult {
                    path: final_path.to_string_lossy().to_string(),
                    filename: filename.to_string(),
                    sha256: sha_lower,
                    size_bytes: expected_size,
                    reused_cached: true,
                });
            }
        }
    }

    let mut builder = reqwest::Client::builder()
        .user_agent(LAUNCHER_USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .https_only(true);
    if !allow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    let dl_client = builder
        .build()
        .map_err(|e| format!("Failed to build download client: {e}"))?;

    let mut resp = tokio::select! {
        res = dl_client.get(download_url).send() => {
            res.map_err(|e| format!("Failed to start download: {e}"))?
        }
        _ = guard.cancelled() => return Err("Download cancelled.".to_string()),
    };
    if !resp.status().is_success() {
        return Err(format!(
            "Download server returned HTTP {} for {filename}",
            resp.status()
        ));
    }

    let part_path = dl_dir.join(format!("{filename}.part"));
    let mut out_file = File::create(&part_path)
        .map_err(|e| format!("Failed to create partial installer file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    let stream_res: Result<(), String> = async {
        loop {
            let maybe_chunk = tokio::select! {
                res = resp.chunk() => res.map_err(|e| format!("Download interrupted: {e}"))?,
                _ = guard.cancelled() => return Err("Download cancelled.".to_string()),
            };
            let Some(chunk) = maybe_chunk else {
                break;
            };
            downloaded = downloaded.saturating_add(chunk.len() as u64);
            if downloaded > expected_size {
                return Err("Downloaded file exceeded verified size.".to_string());
            }
            out_file
                .write_all(&chunk)
                .map_err(|e| format!("Failed writing installer to disk: {e}"))?;
            hasher.update(&chunk);

            if last_emit.elapsed() >= Duration::from_millis(100) || downloaded == expected_size {
                last_emit = Instant::now();
                let pct = ((downloaded.saturating_mul(100)) / expected_size.max(1)).min(100) as u8;
                let _ = app.emit(
                    "installer-download-progress",
                    InstallerDownloadProgress {
                        target: target.to_string(),
                        downloaded_bytes: downloaded,
                        total_bytes: expected_size,
                        percent: pct,
                        filename: filename.to_string(),
                        phase: "downloading".to_string(),
                    },
                );
            }
        }
        out_file
            .flush()
            .map_err(|e| format!("Failed flushing installer file: {e}"))?;
        let _ = out_file.sync_all();
        Ok(())
    }
    .await;

    drop(out_file);

    if let Err(err) = stream_res {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    let _ = app.emit(
        "installer-download-progress",
        InstallerDownloadProgress {
            target: target.to_string(),
            downloaded_bytes: downloaded,
            total_bytes: expected_size,
            percent: 100,
            filename: filename.to_string(),
            phase: "verifying".to_string(),
        },
    );

    if downloaded != expected_size {
        let _ = fs::remove_file(&part_path);
        return Err(format!(
            "Installer size mismatch: expected {expected_size} bytes, got {downloaded} bytes."
        ));
    }

    let actual_sha = hex::encode(hasher.finalize());
    if actual_sha != sha_lower {
        let _ = fs::remove_file(&part_path);
        return Err("Installer SHA-256 verification failed; corrupted file removed.".to_string());
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    if let Err(e) = fs::rename(&part_path, &final_path) {
        let _ = fs::remove_file(&part_path);
        return Err(format!("Failed to finalize verified installer: {e}"));
    }

    let _ = app.emit(
        "installer-download-progress",
        InstallerDownloadProgress {
            target: target.to_string(),
            downloaded_bytes: expected_size,
            total_bytes: expected_size,
            percent: 100,
            filename: filename.to_string(),
            phase: "done".to_string(),
        },
    );

    Ok(InstallerDownloadResult {
        path: final_path.to_string_lossy().to_string(),
        filename: filename.to_string(),
        sha256: sha_lower,
        size_bytes: expected_size,
        reused_cached: false,
    })
}

/// Re-verifies the official Ed25519 manifest on the Rust side and downloads the
/// verified VERA20k engine installer for the current platform into `app_data_dir()/downloads/`,
/// verifying exact byte length and SHA-256 before finalizing.
pub async fn download_verified_engine_installer(
    app: &AppHandle,
    state: &DownloadState,
) -> Result<InstallerDownloadResult, String> {
    let guard = state.try_begin()?;
    let platform = current_platform_key();

    let meta_client = build_http_client(20, false)?;
    let offer = tokio::select! {
        res = fetch_verified_engine_offer(&meta_client, platform) => res?,
        _ = guard.cancelled() => return Err("Download cancelled.".to_string()),
    };
    let release = match offer {
        ManifestOffer::Verified(r) => r,
        ManifestOffer::Manual { version, .. } => {
            return Err(format!(
                "VERA20k v{version} requires manual download from GitHub Releases for this platform."
            ));
        }
        ManifestOffer::NewKey { version, .. } => {
            return Err(format!(
                "VERA20k v{version} uses a rotated signing key; please download it directly from GitHub Releases."
            ));
        }
    };

    let download_url = format!("{ENGINE_DOWNLOAD_BASE}{}", release.key);
    download_verified_asset(
        app,
        &guard,
        VerifiedAssetSpec {
            target: "engine",
            filename: &release.name,
            download_url: &download_url,
            allow_redirects: false,
            expected_size: release.size,
            expected_sha256: &release.sha256,
        },
    )
    .await
}

/// Re-verifies the official Ed25519 manifest on R2 (or falls back to SHA-256 verified
/// GitHub Releases when R2 has not mirrored `launcher_files` yet) and downloads the
/// verified desktop launcher installer for this platform into `app_data_dir()/downloads/`.
pub async fn download_verified_launcher_installer(
    app: &AppHandle,
    state: &DownloadState,
) -> Result<InstallerDownloadResult, String> {
    let guard = state.try_begin()?;
    let platform = current_platform_key();

    let r2_client = build_http_client(20, false)?;
    let r2_fetched = tokio::select! {
        res = fetch_raw_r2_manifest_and_sig(&r2_client) => res,
        _ = guard.cancelled() => return Err("Download cancelled.".to_string()),
    };

    if let Ok((manifest_bytes, sig_bytes)) = r2_fetched {
        // Fail closed on any Ed25519 verification or schema error from R2; only
        // fall back to GitHub when the signed manifest genuinely predates `launcher_files`.
        match verify_launcher_manifest(
            &manifest_bytes,
            &sig_bytes,
            ENGINE_UPDATE_PUBKEY_B64,
            platform,
        )? {
            Some(ManifestOffer::Verified(release)) => {
                let download_url = format!("{ENGINE_DOWNLOAD_BASE}{}", release.key);
                return download_verified_asset(
                    app,
                    &guard,
                    VerifiedAssetSpec {
                        target: "launcher",
                        filename: &release.name,
                        download_url: &download_url,
                        allow_redirects: false,
                        expected_size: release.size,
                        expected_sha256: &release.sha256,
                    },
                )
                .await;
            }
            Some(ManifestOffer::Manual { version, .. }) => {
                return Err(format!(
                    "Launcher v{version} requires manual download from GitHub Releases for this platform."
                ));
            }
            Some(ManifestOffer::NewKey { version, .. }) => {
                return Err(format!(
                    "Launcher v{version} uses a rotated signing key; please download it directly from GitHub Releases."
                ));
            }
            None => {}
        }
    }

    // Fallback: GitHub Releases API with verified SHA-256 asset digest.
    let gh_client = build_http_client(20, true)?;
    let current_ver_str = env!("CARGO_PKG_VERSION");
    let info = tokio::select! {
        res = check_launcher_update_github(&gh_client, current_ver_str, platform) => res,
        _ = guard.cancelled() => return Err("Download cancelled.".to_string()),
    };
    if let Some(err) = info.error {
        return Err(err);
    }
    if let (Some(cur), Some(latest)) = (
        SemVer::parse(current_ver_str),
        info.latest_version.as_deref().and_then(SemVer::parse),
    ) {
        if latest < cur {
            return Err(format!(
                "Refusing to download older launcher release v{latest} over installed v{cur}."
            ));
        }
    }
    let name = info
        .asset_name
        .ok_or_else(|| "No launcher installer is published for this platform yet.".to_string())?;
    let url = validate_updater_url(
        info.asset_url
            .as_deref()
            .ok_or_else(|| "Launcher release asset URL is missing.".to_string())?,
    )?;
    if !url
        .to_ascii_lowercase()
        .starts_with("https://github.com/yuriplanet/vera20k/releases/download/")
    {
        return Err("Refusing unexpected GitHub release asset path.".to_string());
    }
    let sha = info
        .installer_sha256
        .ok_or_else(|| "GitHub release asset lacks a SHA-256 digest; open GitHub Releases manually.".to_string())?;
    let size = info
        .installer_size
        .ok_or_else(|| "GitHub release asset lacks a verified byte size.".to_string())?;

    download_verified_asset(
        app,
        &guard,
        VerifiedAssetSpec {
            target: "launcher",
            filename: &name,
            download_url: &url,
            allow_redirects: true,
            expected_size: size,
            expected_sha256: &sha,
        },
    )
    .await
}

fn parse_validated_https_url(raw: &str) -> Result<reqwest::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '<' | '>')
        })
    {
        return Err("Invalid URL.".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "Malformed URL.".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Only https:// URLs are allowed.".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
        return Err("URL authority is not allowed.".to_string());
    }
    Ok(parsed)
}

/// Validates that a launcher update / release URL uses HTTPS and points strictly
/// to an official VERA20k host or `github.com/YuriPlanet/...`.
pub fn validate_updater_url(raw: &str) -> Result<String, String> {
    let parsed = parse_validated_https_url(raw)?;
    let host_lower = parsed
        .host_str()
        .ok_or_else(|| "URL host is missing.".to_string())?
        .to_ascii_lowercase();
    match host_lower.as_str() {
        "vera20k.org" | "downloads.vera20k.org" => Ok(parsed.to_string()),
        "github.com" => {
            let path_lower = parsed.path().to_ascii_lowercase();
            if path_lower.starts_with("/yuriplanet/") || path_lower == "/yuriplanet" {
                Ok(parsed.to_string())
            } else {
                Err("Refusing to open non-YuriPlanet GitHub URL.".to_string())
            }
        }
        _ => Err(format!("Refusing to use untrusted updater host: {host_lower}")),
    }
}

/// Validates that an external browser URL uses HTTPS, contains no dangerous characters,
/// and points strictly to an official VERA20k host, `github.com/YuriPlanet/...`,
/// the official Discord invite, or exact-path-pinned menu-music attribution / CC license pages.
pub fn validate_external_url(raw: &str) -> Result<String, String> {
    if let Ok(url) = validate_updater_url(raw) {
        return Ok(url);
    }
    let parsed = parse_validated_https_url(raw)?;
    let host_lower = parsed
        .host_str()
        .ok_or_else(|| "URL host is missing.".to_string())?
        .to_ascii_lowercase();
    let no_query_or_fragment = parsed.query().is_none() && parsed.fragment().is_none();
    let path_lower = parsed.path().trim_end_matches('/').to_ascii_lowercase();
    match host_lower.as_str() {
        "github.com" => Err("Refusing to open non-YuriPlanet GitHub URL.".to_string()),
        "discord.gg" => {
            if no_query_or_fragment && path_lower == "/kmjrun5m5f" {
                Ok(parsed.to_string())
            } else {
                Err("Refusing to open non-official Discord invite URL.".to_string())
            }
        }
        "opengameart.org" => {
            if no_query_or_fragment
                && matches!(
                    path_lower.as_str(),
                    "/content/claimed-by-the-void" | "/content/target-position"
                )
            {
                Ok(parsed.to_string())
            } else {
                Err("Refusing to open non-attribution OpenGameArt URL.".to_string())
            }
        }
        "creatorchords.com" => {
            if no_query_or_fragment
                && matches!(path_lower.as_str(), "/music/circuits" | "/music/anemo")
            {
                Ok(parsed.to_string())
            } else {
                Err("Refusing to open non-attribution CreatorChords URL.".to_string())
            }
        }
        "creativecommons.org" => {
            if no_query_or_fragment
                && matches!(
                    path_lower.as_str(),
                    "/publicdomain/zero/1.0" | "/licenses/by/3.0" | "/licenses/by/4.0"
                )
            {
                Ok(parsed.to_string())
            } else {
                Err("Refusing to open non-attribution Creative Commons URL.".to_string())
            }
        }
        _ => Err(format!("Refusing to open untrusted host: {host_lower}")),
    }
}

pub fn open_external_url(raw: &str) -> Result<(), String> {
    let url = validate_external_url(raw)?;

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg("--")
            .arg(&url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
        Ok(())
    }

    #[cfg(windows)]
    {
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &url])
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
        Ok(())
    }
}

fn validate_downloaded_installer_in_dir(
    raw_path: &str,
    dl_dir: &Path,
) -> Result<(PathBuf, String), String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("Installer path is empty.".to_string());
    }
    let canon_dir = fs::canonicalize(dl_dir)
        .map_err(|_| "Downloads folder does not exist yet.".to_string())?;
    let canon_file = fs::canonicalize(Path::new(trimmed))
        .map_err(|e| format!("Installer file not found: {e}"))?;
    if !canon_file.is_file() || !canon_file.starts_with(&canon_dir) {
        return Err("Refusing to open file outside VERA20k downloads folder.".to_string());
    }
    let lower_name = canon_file
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let allowed_ext = if cfg!(target_os = "macos") {
        lower_name.ends_with(".dmg")
    } else if cfg!(windows) {
        lower_name.ends_with(".exe") || lower_name.ends_with(".msi")
    } else {
        lower_name.ends_with(".appimage") || lower_name.ends_with(".deb")
    };
    if !allowed_ext {
        return Err("Unsupported installer file type for this operating system.".to_string());
    }
    Ok((canon_file, lower_name))
}

fn writable_folder(folder: &Path) -> bool {
    let probe = folder.join(format!(".vera20k-write-probe-{}", std::process::id()));
    let ok = File::create(&probe).is_ok();
    let _ = fs::remove_file(&probe);
    ok
}

fn persist_installed_vera_bin(bin_path: &Path) {
    let mut cfg = config::load_config();
    cfg.vera_bin = Some(bin_path.to_string_lossy().to_string());
    let _ = config::save_config(&cfg);
}

#[cfg(target_os = "macos")]
fn enclosing_app_bundle(path: &Path) -> Option<PathBuf> {
    if path
        .components()
        .any(|c| c.as_os_str() == "AppTranslocation")
        || path.starts_with("/Volumes/")
    {
        return None;
    }
    path.ancestors()
        .find(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        })
        .map(Path::to_path_buf)
}

#[cfg(target_os = "macos")]
fn run_checked(cmd: &mut Command) -> Result<(), String> {
    let prog = cmd.get_program().to_string_lossy().to_string();
    let out = cmd
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run {prog}: {e}"))?;
    if !out.status.success() {
        let detail = String::from_utf8_lossy(&out.stderr);
        let detail = detail.trim();
        return Err(if detail.is_empty() {
            format!("{prog} exited with {}", out.status)
        } else {
            format!("{prog} failed: {detail}")
        });
    }
    Ok(())
}

#[cfg(unix)]
fn spawn_unix_relaunch_and_exit(
    app: &AppHandle,
    cleanup: Option<&Path>,
    program: &Path,
    extra_args: &[&Path],
) -> bool {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;

    let mut restart = Command::new("/bin/sh");
    restart
        .arg("-c")
        .arg(
            "cleanup=$1; shift\n\
             while read -r _line; do :; done\n\
             [ -z \"$cleanup\" ] || rm -rf -- \"$cleanup\"\n\
             exec \"$@\" </dev/null",
        )
        .arg("vera20k-launcher-restart")
        .arg(cleanup.map_or_else(Default::default, Path::as_os_str))
        .arg(program);
    for arg in extra_args {
        restart.arg(arg);
    }
    restart
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);

    let Ok(mut child) = restart.spawn() else {
        return false;
    };
    // Keep the write end of stdin open until the kernel closes all descriptors
    // on process exit, so relaunch happens only after single-instance releases.
    std::mem::forget(child.stdin.take());
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        handle.exit(0);
    });
    true
}

#[cfg(target_os = "macos")]
enum DmgInstallError {
    SignatureInvalid(String),
    Other(String),
}

#[cfg(target_os = "macos")]
fn install_app_from_dmg(
    dmg_path: &Path,
    source_app_name: &str,
    dest_bundle: &Path,
    keep_staging_for_restart: bool,
) -> Result<PathBuf, DmgInstallError> {
    let parent = dest_bundle.parent().ok_or_else(|| {
        DmgInstallError::Other("Destination app bundle has no parent directory.".to_string())
    })?;
    fs::create_dir_all(parent)
        .map_err(|e| DmgInstallError::Other(format!("Cannot create {}: {e}", parent.display())))?;
    if !writable_folder(parent) {
        return Err(DmgInstallError::Other(format!(
            "{} is not writable.",
            parent.display()
        )));
    }

    let staging = parent.join(format!(
        ".{}-update-{}",
        source_app_name.replace(' ', ""),
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| {
        DmgInstallError::Other(format!(
            "Cannot create staging directory {}: {e}",
            staging.display()
        ))
    })?;

    let mount = staging.join("mount");
    fs::create_dir_all(&mount).map_err(|e| {
        DmgInstallError::Other(format!(
            "Cannot create mount point {}: {e}",
            mount.display()
        ))
    })?;

    if let Err(e) = run_checked(
        Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-readonly",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(&mount)
            .arg(dmg_path),
    ) {
        let _ = fs::remove_dir_all(&staging);
        return Err(DmgInstallError::Other(e));
    }

    let staged_bundle = staging.join(source_app_name);
    let copy_res = run_checked(
        Command::new("/usr/bin/ditto")
            .arg(mount.join(source_app_name))
            .arg(&staged_bundle),
    );
    let _ = run_checked(
        Command::new("/usr/bin/hdiutil")
            .args(["detach", "-force"])
            .arg(&mount),
    );
    if let Err(e) = copy_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(DmgInstallError::Other(e));
    }

    if let Err(e) = run_checked(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&staged_bundle),
    ) {
        let _ = fs::remove_dir_all(&staging);
        return Err(DmgInstallError::SignatureInvalid(format!(
            "Downloaded app signature check failed: {e}"
        )));
    }

    let backup = staging.join("previous.app");
    let had_existing = dest_bundle.exists();
    if had_existing {
        if let Err(e) = fs::rename(dest_bundle, &backup) {
            let _ = fs::remove_dir_all(&staging);
            return Err(DmgInstallError::Other(format!(
                "Cannot move existing {}: {e}",
                dest_bundle.display()
            )));
        }
    }
    if let Err(e) = fs::rename(&staged_bundle, dest_bundle) {
        if had_existing {
            let _ = fs::rename(&backup, dest_bundle);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(DmgInstallError::Other(format!(
            "Cannot install {}: {e}",
            dest_bundle.display()
        )));
    }

    if !keep_staging_for_restart {
        let _ = fs::remove_dir_all(&staging);
    }
    Ok(staging)
}

#[cfg(windows)]
fn is_vera_inno_install_folder(folder: &Path) -> bool {
    let mut header = [0u8; 64 + 128];
    let read =
        File::open(folder.join("unins000.dat")).and_then(|mut f| f.read_exact(&mut header));
    read.is_ok()
        && header.starts_with(b"Inno Setup Uninstall Log (b)")
        && header[64..].split(|&b| b == 0).next() == Some(VERA_INNO_APP_ID)
}

/// Installs or updates the VERA20k game engine from a previously verified installer
/// inside `app_data_dir()/downloads/` with minimal or zero manual wizard steps.
pub fn install_downloaded_engine(
    raw_path: &str,
    current_vera_bin: Option<&str>,
    current_ra2_dir: Option<&str>,
) -> Result<InstallApplyResult, String> {
    let dl_dir = downloads_dir();
    let (canon_file, lower_name) = validate_downloaded_installer_in_dir(raw_path, &dl_dir)?;
    if !lower_name.starts_with("vera20k-") || lower_name.starts_with("vera20k-launcher-") {
        return Err("Selected file is not a VERA20k engine installer.".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        let _ = current_ra2_dir;
        let existing_bundle = current_vera_bin
            .filter(|s| !s.trim().is_empty())
            .and_then(|s| fs::canonicalize(Path::new(s)).ok())
            .and_then(|p| enclosing_app_bundle(&p))
            .filter(|b| b.parent().is_some_and(writable_folder));

        let dest_bundle = if let Some(bundle) = existing_bundle {
            bundle
        } else if writable_folder(Path::new("/Applications")) {
            PathBuf::from("/Applications/VERA20K.app")
        } else if let Some(home) = dirs::home_dir() {
            home.join("Applications/VERA20K.app")
        } else {
            open_downloaded_installer(raw_path)?;
            return Ok(InstallApplyResult {
                mode: "launched_installer".to_string(),
                installed_bin: None,
            });
        };

        match install_app_from_dmg(&canon_file, "VERA20K.app", &dest_bundle, false) {
            Ok(_) => {
                let bin = dest_bundle.join("Contents/MacOS/VERA20K");
                persist_installed_vera_bin(&bin);
                Ok(InstallApplyResult {
                    mode: "installed".to_string(),
                    installed_bin: Some(bin.to_string_lossy().to_string()),
                })
            }
            Err(DmgInstallError::SignatureInvalid(err)) => Err(err),
            Err(DmgInstallError::Other(reason)) => {
                open_downloaded_installer(raw_path)
                    .map_err(|open_err| format!("{reason} ({open_err})"))?;
                Ok(InstallApplyResult {
                    mode: "launched_installer".to_string(),
                    installed_bin: None,
                })
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = current_ra2_dir;
        if !lower_name.ends_with(".appimage") {
            return Err("Expected a Linux .AppImage for the VERA20k engine.".to_string());
        }
        let existing_appimage = current_vera_bin
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("AppImage"))
                    && p.parent().is_some_and(writable_folder)
            });

        let dest = if let Some(existing) = existing_appimage {
            existing
        } else {
            let home = dirs::home_dir()
                .ok_or_else(|| "Cannot locate home directory for ~/Applications.".to_string())?;
            let apps = home.join("Applications");
            fs::create_dir_all(&apps)
                .map_err(|e| format!("Failed to create {}: {e}", apps.display()))?;
            apps.join("VERA20K.AppImage")
        };

        let file_name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("VERA20K.AppImage");
        let staged = dest.with_file_name(format!(".{file_name}.update-{}", std::process::id()));
        fs::copy(&canon_file, &staged)
            .map_err(|e| format!("Failed staging AppImage {}: {e}", staged.display()))?;
        let finalize = (|| -> Result<(), String> {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
                .map_err(|e| format!("Failed setting executable permission: {e}"))?;
            File::open(&staged)
                .and_then(|f| f.sync_all())
                .map_err(|e| format!("Failed syncing AppImage to disk: {e}"))?;
            fs::rename(&staged, &dest)
                .map_err(|e| format!("Failed moving AppImage to {}: {e}", dest.display()))?;
            Ok(())
        })();
        if let Err(e) = finalize {
            let _ = fs::remove_file(&staged);
            return Err(e);
        }

        persist_installed_vera_bin(&dest);
        Ok(InstallApplyResult {
            mode: "installed".to_string(),
            installed_bin: Some(dest.to_string_lossy().to_string()),
        })
    }

    #[cfg(windows)]
    {
        let s = canon_file.to_string_lossy();
        let setup = s.strip_prefix(r"\\?\").unwrap_or(&s).replace('/', "\\");
        let existing_folder = current_vera_bin
            .filter(|p| !p.trim().is_empty())
            .and_then(|p| Path::new(p).parent())
            .filter(|dir| is_vera_inno_install_folder(dir) && writable_folder(dir))
            .map(Path::to_path_buf);
        let valid_ra2 = current_ra2_dir
            .filter(|p| !p.trim().is_empty() && config::is_valid_ra2_dir(Path::new(p)));

        if existing_folder.is_some() || valid_ra2.is_some() {
            let target_dir = existing_folder.unwrap_or_else(|| {
                dirs::data_local_dir()
                    .unwrap_or_else(app_data_dir)
                    .join("Programs")
                    .join("VERA20K")
            });
            let mut cmd = Command::new(&setup);
            cmd.args([
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/SP-",
            ]);
            cmd.arg(format!("/DIR={}", target_dir.display()));
            if let Some(ra2) = valid_ra2 {
                cmd.arg(format!("/GAMEDIR={ra2}"));
            }
            if cmd.status().is_ok_and(|s| s.success()) {
                let exe = target_dir.join("vera20k.exe");
                if exe.is_file() {
                    persist_installed_vera_bin(&exe);
                    return Ok(InstallApplyResult {
                        mode: "installed".to_string(),
                        installed_bin: Some(exe.to_string_lossy().to_string()),
                    });
                }
            }
        }

        open_downloaded_installer(raw_path)?;
        Ok(InstallApplyResult {
            mode: "launched_installer".to_string(),
            installed_bin: None,
        })
    }
}

/// Applies a verified desktop launcher update from `app_data_dir()/downloads/` and
/// restarts into the new launcher where supported (Windows passive NSIS `/P /UPDATE /R`,
/// macOS atomic `.app` bundle swap + relaunch, Linux PolicyKit/GUI `.deb` install).
pub fn install_downloaded_launcher(
    app: &AppHandle,
    raw_path: &str,
) -> Result<InstallApplyResult, String> {
    let dl_dir = downloads_dir();
    let (canon_file, lower_name) = validate_downloaded_installer_in_dir(raw_path, &dl_dir)?;
    if !lower_name.starts_with("vera20k-launcher-") {
        return Err("Selected file is not a VERA 20000 LAUNCHER installer.".to_string());
    }

    #[cfg(windows)]
    {
        let s = canon_file.to_string_lossy();
        let setup = s.strip_prefix(r"\\?\").unwrap_or(&s).replace('/', "\\");
        Command::new(&setup)
            .args(["/P", "/UPDATE", "/R"])
            .spawn()
            .map_err(|e| format!("Failed to start launcher updater: {e}"))?;
        let handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            handle.exit(0);
        });
        Ok(InstallApplyResult {
            mode: "restarting".to_string(),
            installed_bin: None,
        })
    }

    #[cfg(target_os = "macos")]
    {
        let running_bundle = std::env::current_exe()
            .ok()
            .and_then(|p| fs::canonicalize(p).ok())
            .and_then(|p| enclosing_app_bundle(&p))
            .filter(|b| b.parent().is_some_and(writable_folder));

        if let Some(bundle) = running_bundle {
            match install_app_from_dmg(&canon_file, "VERA 20000 LAUNCHER.app", &bundle, true) {
                Ok(staging) => {
                    let open_bin = Path::new("/usr/bin/open");
                    let dash_dash = Path::new("--");
                    if spawn_unix_relaunch_and_exit(
                        app,
                        Some(&staging),
                        open_bin,
                        &[dash_dash, bundle.as_path()],
                    ) {
                        return Ok(InstallApplyResult {
                            mode: "restarting".to_string(),
                            installed_bin: None,
                        });
                    }
                    let _ = fs::remove_dir_all(&staging);
                    return Ok(InstallApplyResult {
                        mode: "installed".to_string(),
                        installed_bin: None,
                    });
                }
                Err(DmgInstallError::SignatureInvalid(err)) => return Err(err),
                Err(DmgInstallError::Other(reason)) => {
                    open_downloaded_installer(raw_path)
                        .map_err(|open_err| format!("{reason} ({open_err})"))?;
                    return Ok(InstallApplyResult {
                        mode: "launched_installer".to_string(),
                        installed_bin: None,
                    });
                }
            }
        }

        open_downloaded_installer(raw_path)?;
        Ok(InstallApplyResult {
            mode: "launched_installer".to_string(),
            installed_bin: None,
        })
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if lower_name.ends_with(".deb") {
            let has_tool = |bin: &str| {
                std::env::var_os("PATH").is_some_and(|paths| {
                    std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file())
                })
            };
            if has_tool("pkexec") && has_tool("apt-get") {
                match Command::new("pkexec")
                    .args([
                        "/usr/bin/env",
                        "DEBIAN_FRONTEND=noninteractive",
                        "apt-get",
                        "install",
                        "-y",
                        "--allow-downgrades",
                    ])
                    .arg(&canon_file)
                    .stdin(std::process::Stdio::null())
                    .output()
                {
                    Ok(out) if out.status.success() => {
                        let installed_exe = Path::new("/usr/bin/vera20k-desktop-launcher");
                        if installed_exe.is_file()
                            && spawn_unix_relaunch_and_exit(app, None, installed_exe, &[])
                        {
                            return Ok(InstallApplyResult {
                                mode: "restarting".to_string(),
                                installed_bin: None,
                            });
                        }
                        return Ok(InstallApplyResult {
                            mode: "installed".to_string(),
                            installed_bin: None,
                        });
                    }
                    Ok(out) if matches!(out.status.code(), Some(126 | 127)) => {
                        return Err("Administrator authorization was cancelled.".to_string());
                    }
                    Ok(out) => {
                        let detail = String::from_utf8_lossy(&out.stderr).trim().to_string();
                        if Command::new("xdg-open").arg(&canon_file).spawn().is_ok() {
                            return Ok(InstallApplyResult {
                                mode: "launched_installer".to_string(),
                                installed_bin: None,
                            });
                        }
                        return Err(if detail.is_empty() {
                            format!("Package installation failed ({}).", out.status)
                        } else {
                            format!("Package installation failed: {detail}")
                        });
                    }
                    Err(_) => {}
                }
            }
            if Command::new("xdg-open").arg(&canon_file).spawn().is_ok() {
                return Ok(InstallApplyResult {
                    mode: "launched_installer".to_string(),
                    installed_bin: None,
                });
            }
        }

        open_downloaded_installer(raw_path)?;
        Ok(InstallApplyResult {
            mode: "launched_installer".to_string(),
            installed_bin: None,
        })
    }
}

/// Opens a previously downloaded installer confined strictly to `app_data_dir()/downloads/`.
pub fn open_downloaded_installer(raw_path: &str) -> Result<(), String> {
    let dl_dir = downloads_dir();
    let (canon_file, lower_name) = validate_downloaded_installer_in_dir(raw_path, &dl_dir)?;
    #[cfg(all(unix, not(target_os = "macos")))]
    let canon_dir = fs::canonicalize(&dl_dir).unwrap_or(dl_dir);

    #[cfg(target_os = "macos")]
    {
        let _ = &lower_name;
        Command::new("open")
            .arg("--")
            .arg(&canon_file)
            .spawn()
            .map_err(|e| format!("Failed to open installer: {e}"))?;
        Ok(())
    }

    #[cfg(windows)]
    {
        let s = canon_file.to_string_lossy();
        let normalized = s.strip_prefix(r"\\?\").unwrap_or(&s).replace('/', "\\");
        if lower_name.ends_with(".msi") {
            Command::new("msiexec")
                .args(["/i", &normalized])
                .spawn()
                .map_err(|e| format!("Failed to launch MSI installer: {e}"))?;
        } else {
            Command::new(&normalized)
                .spawn()
                .map_err(|e| format!("Failed to launch installer: {e}"))?;
        }
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if lower_name.ends_with(".appimage") {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = fs::metadata(&canon_file) {
                let mut perms = meta.permissions();
                perms.set_mode(perms.mode() | 0o100);
                let _ = fs::set_permissions(&canon_file, perms);
            }
        } else if lower_name.ends_with(".deb") && Command::new("xdg-open").arg(&canon_file).spawn().is_ok() {
            return Ok(());
        }
        let parent = canon_file.parent().unwrap_or(canon_dir.as_path());
        Command::new("xdg-open")
            .arg(parent)
            .spawn()
            .map_err(|e| format!("Failed to reveal installer: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn make_keypair() -> (Ed25519KeyPair, String) {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub_b64 = base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref());
        (kp, pub_b64)
    }

    fn sign_b64(kp: &Ed25519KeyPair, bytes: &[u8]) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD
            .encode(kp.sign(bytes).as_ref())
            .into_bytes()
    }

    #[test]
    fn parse_semver_handles_tags_build_suffixes_and_ordering() {
        assert_eq!(
            SemVer::parse("0.4.6"),
            Some(SemVer {
                major: 0,
                minor: 4,
                patch: 6
            })
        );
        assert_eq!(SemVer::parse("v0.4.7"), SemVer::parse("0.4.7"));
        assert_eq!(
            SemVer::parse("0.4.6:d0e3bb8b1d03d440"),
            SemVer::parse("0.4.6")
        );
        assert_eq!(SemVer::parse("v1.2.3-20261205"), SemVer::parse("1.2.3"));
        assert_eq!(SemVer::parse_strict("v1.2.3"), None);
        assert_eq!(SemVer::parse_strict("1.2.3-20261205"), None);
        assert_eq!(
            SemVer::parse_strict("1.2.3"),
            Some(SemVer {
                major: 1,
                minor: 2,
                patch: 3
            })
        );
        assert!(SemVer::parse("0.4.7").unwrap() > SemVer::parse("0.4.6").unwrap());
        assert!(SemVer::parse("0.10.0").unwrap() > SemVer::parse("0.4.9").unwrap());
        assert_eq!(SemVer::parse("01.2.3"), None);
        assert_eq!(SemVer::parse("not-a-version"), None);
    }

    #[test]
    fn verify_engine_and_launcher_manifest_accepts_ed25519_and_rejects_tampering() {
        let (kp, pub_b64) = make_keypair();
        let sha = "a".repeat(64);
        let lsha = "b".repeat(64);
        let manifest = format!(
            r#"{{
              "version": "0.4.9",
              "tag": "v0.4.9",
              "updater": 1,
              "update_key": "{pub_b64}",
              "notes": ["Improved AI harvesting.", "Fixed replay desync."],
              "files": {{
                "macos": {{
                  "key": "releases/v0.4.9/vera20k-0.4.9-macos-arm64.dmg",
                  "name": "vera20k-0.4.9-macos-arm64.dmg",
                  "sha256": "{sha}",
                  "size": 52000000
                }},
                "linux-arm64": {{
                  "key": "releases/v0.4.9/vera20k-0.4.9-linux-arm64.AppImage",
                  "name": "vera20k-0.4.9-linux-arm64.AppImage",
                  "sha256": "{sha}",
                  "size": 49000000
                }}
              }},
              "launcher_files": {{
                "windows": {{
                  "key": "releases/v0.4.9/vera20k-launcher-0.4.9-windows-x64-setup.exe",
                  "name": "vera20k-launcher-0.4.9-windows-x64-setup.exe",
                  "sha256": "{lsha}",
                  "size": 14000000
                }},
                "macos": {{
                  "key": "releases/v0.4.9/vera20k-launcher-0.4.9-macos-universal.dmg",
                  "name": "vera20k-launcher-0.4.9-macos-universal.dmg",
                  "sha256": "{lsha}",
                  "size": 24000000
                }},
                "linux": {{
                  "key": "releases/v0.4.9/vera20k-launcher-0.4.9-linux-x64.deb",
                  "name": "vera20k-launcher-0.4.9-linux-x64.deb",
                  "sha256": "{lsha}",
                  "size": 12000000
                }}
              }}
            }}"#
        );
        let sig = sign_b64(&kp, manifest.as_bytes());
        for platform in ["macos", "linux-arm64"] {
            let offer = verify_engine_manifest(manifest.as_bytes(), &sig, &pub_b64, platform)
                .expect("valid signed manifest should verify");
            assert!(matches!(offer, ManifestOffer::Verified(_)));
        }

        // Both Apple Silicon (`macos`) and Intel (`macos-x64`) resolve the universal launcher DMG.
        for (platform, expected_name) in [
            ("windows", "vera20k-launcher-0.4.9-windows-x64-setup.exe"),
            ("macos", "vera20k-launcher-0.4.9-macos-universal.dmg"),
            ("macos-x64", "vera20k-launcher-0.4.9-macos-universal.dmg"),
            ("linux", "vera20k-launcher-0.4.9-linux-x64.deb"),
        ] {
            let offer = verify_launcher_manifest(manifest.as_bytes(), &sig, &pub_b64, platform)
                .expect("valid launcher manifest")
                .expect("launcher_files present");
            match offer {
                ManifestOffer::Verified(rel) => {
                    assert_eq!(rel.version, SemVer::parse("0.4.9").unwrap());
                    assert_eq!(rel.name, expected_name);
                    assert_eq!(rel.sha256, lsha);
                }
                other => panic!("expected Verified launcher offer, got {other:?}"),
            }
        }

        // ARM64 Linux has no `.deb` yet, so it degrades cleanly to Manual with notes.
        assert!(matches!(
            verify_launcher_manifest(manifest.as_bytes(), &sig, &pub_b64, "linux-arm64"),
            Ok(Some(ManifestOffer::Manual { .. }))
        ));

        // Manifests before v0.4.9 lack `launcher_files` and return Ok(None) for GitHub fallback.
        let legacy_manifest = format!(
            r#"{{"version":"0.4.8","tag":"v0.4.8","updater":1,"update_key":"{pub_b64}","files":{{}}}}"#
        );
        let legacy_sig = sign_b64(&kp, legacy_manifest.as_bytes());
        assert_eq!(
            verify_launcher_manifest(legacy_manifest.as_bytes(), &legacy_sig, &pub_b64, "macos")
                .unwrap(),
            None
        );

        // Tampered manifest fails signature check
        let tampered = manifest.replace("24000000", "24000001");
        assert!(verify_launcher_manifest(tampered.as_bytes(), &sig, &pub_b64, "macos").is_err());

        // Path traversal key signed even by valid key is rejected
        let bad_key_manifest = manifest.replace(
            "releases/v0.4.9/vera20k-0.4.9-macos-arm64.dmg",
            "releases/v0.4.9/../evil.dmg",
        );
        let bad_sig = sign_b64(&kp, bad_key_manifest.as_bytes());
        assert!(
            verify_engine_manifest(bad_key_manifest.as_bytes(), &bad_sig, &pub_b64, "macos")
                .is_err()
        );
    }

    #[test]
    fn verify_engine_manifest_returns_new_key_when_signed_by_rotated_key() {
        let (_old_kp, old_pub_b64) = make_keypair();
        let (new_kp, new_pub_b64) = make_keypair();
        let manifest = format!(
            r#"{{
              "version": "0.5.0",
              "tag": "v0.5.0",
              "updater": 1,
              "update_key": "{new_pub_b64}",
              "notes": ["Key rotation test"],
              "files": {{}}
            }}"#
        );
        let sig = sign_b64(&new_kp, manifest.as_bytes());
        let offer = verify_engine_manifest(manifest.as_bytes(), &sig, &old_pub_b64, "macos")
            .expect("rotated key manifest should return NewKey");
        assert_eq!(
            offer,
            ManifestOffer::NewKey {
                version: SemVer::parse("0.5.0").unwrap(),
                tag: "v0.5.0".to_string(),
            }
        );
    }

    #[test]
    fn parse_github_release_matches_unified_v_tags_and_ignores_engine_only_releases() {
        let sha = "c".repeat(64);
        let payload = serde_json::json!([
            {
                "tag_name": "v0.4.10-20261211-120000",
                "prerelease": true,
                "assets": [
                    {
                        "name": "vera20k-launcher-0.4.10-macos-universal-20261211-120000-abcdef0.dmg",
                        "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.10-20261211-120000/x.dmg"
                    }
                ]
            },
            {
                "tag_name": "v0.4.9",
                "html_url": "https://github.com/YuriPlanet/vera20k/releases/tag/v0.4.9",
                "published_at": "2026-12-11T12:00:00Z",
                "body": "### Changes since v0.4.8\n\n- Unified desktop launcher release.\n- [All changes](https://github.com/YuriPlanet/vera20k/compare/v0.4.8...v0.4.9)\n",
                "assets": [
                    {"name": "vera20k-0.4.9-windows-x64-setup.exe", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-0.4.9-windows-x64-setup.exe"},
                    {"name": "vera20k-0.4.9-macos-arm64.dmg", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-0.4.9-macos-arm64.dmg"},
                    {"name": "vera20k-0.4.9-macos-x64.dmg", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-0.4.9-macos-x64.dmg"},
                    {"name": "vera20k-0.4.9-linux-x64.AppImage", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-0.4.9-linux-x64.AppImage"},
                    {"name": "vera20k-launcher-0.4.9-windows-x64-setup.exe", "size": 14123456, "digest": format!("sha256:{sha}"), "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-launcher-0.4.9-windows-x64-setup.exe"},
                    {"name": "vera20k-launcher-0.4.9-macos-universal.dmg", "size": 24123456, "digest": format!("sha256:{sha}"), "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-launcher-0.4.9-macos-universal.dmg"},
                    {"name": "vera20k-launcher-0.4.9-linux-x64.deb", "size": 12123456, "digest": format!("sha256:{sha}"), "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-launcher-0.4.9-linux-x64.deb"}
                ]
            },
            {
                "tag_name": "v0.4.8",
                "html_url": "https://github.com/YuriPlanet/vera20k/releases/tag/v0.4.8",
                "assets": [
                    {"name": "vera20k-0.4.8-macos-arm64.dmg", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.8/vera20k-0.4.8-macos-arm64.dmg"}
                ]
            }
        ]);
        let json_bytes = serde_json::to_vec(&payload).unwrap();

        for (platform, expected) in [
            ("windows", "vera20k-launcher-0.4.9-windows-x64-setup.exe"),
            ("macos", "vera20k-launcher-0.4.9-macos-universal.dmg"),
            ("macos-x64", "vera20k-launcher-0.4.9-macos-universal.dmg"),
            ("linux", "vera20k-launcher-0.4.9-linux-x64.deb"),
        ] {
            let info = parse_github_launcher_release(&json_bytes, "0.4.8", platform).unwrap();
            assert!(info.update_available);
            assert_eq!(info.latest_version.as_deref(), Some("0.4.9"));
            assert_eq!(info.latest_tag.as_deref(), Some("v0.4.9"));
            assert_eq!(info.asset_name.as_deref(), Some(expected));
            assert_eq!(info.installer_sha256.as_deref(), Some(sha.as_str()));
            assert!(info.verified);
            assert_eq!(info.notes, vec!["Unified desktop launcher release."]);
        }

        // An engine-only releases array must never offer an engine release as a launcher update.
        let engine_only = serde_json::to_vec(&serde_json::json!([{
            "tag_name": "v0.4.8",
            "html_url": "https://github.com/YuriPlanet/vera20k/releases/tag/v0.4.8",
            "assets": [{
                "name": "vera20k-0.4.8-macos-arm64.dmg",
                "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.8/vera20k-0.4.8-macos-arm64.dmg"
            }]
        }])).unwrap();
        let none_yet =
            parse_github_launcher_release(&engine_only, "0.1.0", "macos").unwrap();
        assert!(!none_yet.update_available);
        assert!(none_yet.latest_version.is_none());
        assert_eq!(none_yet.verification_status, "none");
        assert!(none_yet.error.is_none());
    }

    #[test]
    fn validate_external_url_allows_only_official_https_hosts() {
        assert!(
            validate_external_url("https://github.com/YuriPlanet/vera20k/releases/latest").is_ok()
        );
        assert!(validate_external_url("https://vera20k.org/download/macos").is_ok());
        assert!(validate_external_url("https://downloads.vera20k.org/latest.json").is_ok());
        assert!(validate_external_url("https://discord.gg/kmjRUn5m5F").is_ok());
        assert!(validate_external_url("https://discord.gg/kmjRUn5m5F?x=1").is_err());
        assert!(validate_external_url("https://discord.gg/random-server").is_err());

        for allowed in [
            "https://opengameart.org/content/claimed-by-the-void",
            "https://opengameart.org/content/target-position",
            "https://creatorchords.com/music/circuits/",
            "https://creatorchords.com/music/anemo/",
            "https://creativecommons.org/publicdomain/zero/1.0/",
            "https://creativecommons.org/licenses/by/3.0/",
            "https://creativecommons.org/licenses/by/4.0/",
        ] {
            assert!(validate_external_url(allowed).is_ok(), "should allow {allowed}");
            assert!(validate_updater_url(allowed).is_err(), "updater must reject {allowed}");
        }
        assert!(validate_updater_url("https://discord.gg/kmjRUn5m5F").is_err());
        assert!(
            validate_updater_url(
                "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-launcher-0.4.9-macos-universal.dmg"
            )
            .is_ok()
        );

        for disallowed in [
            "https://opengameart.org/content/other-track",
            "https://opengameart.org/content/claimed-by-the-void?ref=evil",
            "https://opengameart.org/content/target-position#frag",
            "https://creatorchords.com/music/other/",
            "https://creatorchords.com/music/circuits/?dl=1",
            "https://creativecommons.org/licenses/by-nc/4.0/",
            "https://creativecommons.org/licenses/by/4.0/?x=1",
        ] {
            assert!(
                validate_external_url(disallowed).is_err(),
                "should reject {disallowed}"
            );
        }

        assert!(validate_external_url("https://github.com/someone-else/evil").is_err());
        assert!(validate_external_url("http://github.com/YuriPlanet/vera20k").is_err());
        assert!(validate_external_url("file:///etc/passwd").is_err());
        assert!(validate_external_url("https://evil.example.com/payload").is_err());
        assert!(validate_external_url("https://github.com@evil.example.com/x").is_err());
        assert!(validate_external_url("https://github.com:8443/YuriPlanet/vera20k").is_err());
        assert!(validate_external_url("https://github.com/YuriPlanet/vera20k\\evil").is_err());
        assert!(validate_external_url("https://github.com/YuriPlanet/vera20k?q=\"x\"").is_err());
        assert!(validate_external_url("https://github.com/foo bar").is_err());
    }

    #[test]
    fn verify_engine_manifest_handles_manual_and_malformed_fields() {
        let (kp, pub_b64) = make_keypair();
        let future_manifest = format!(
            r#"{{
              "version": "1.0.0",
              "tag": "v1.0.0",
              "updater": 2,
              "update_key": "{pub_b64}",
              "notes": ["Requires newer updater"],
              "files": {{}}
            }}"#
        );
        let sig = sign_b64(&kp, future_manifest.as_bytes());
        assert!(matches!(
            verify_engine_manifest(future_manifest.as_bytes(), &sig, &pub_b64, "macos").unwrap(),
            ManifestOffer::Manual { .. }
        ));

        let bad_tag = future_manifest.replace("v1.0.0", "v9.9.9");
        let bad_tag_sig = sign_b64(&kp, bad_tag.as_bytes());
        assert!(verify_engine_manifest(bad_tag.as_bytes(), &bad_tag_sig, &pub_b64, "macos").is_err());

        let bad_sha = r#"{
              "version": "0.4.8",
              "tag": "v0.4.8",
              "updater": 1,
              "files": {
                "macos": {
                  "key": "releases/v0.4.8/vera20k-0.4.8-macos-arm64.dmg",
                  "name": "vera20k-0.4.8-macos-arm64.dmg",
                  "sha256": "not-hex",
                  "size": 1024
                }
              }
            }"#;
        let bad_sha_sig = sign_b64(&kp, bad_sha.as_bytes());
        assert!(verify_engine_manifest(bad_sha.as_bytes(), &bad_sha_sig, &pub_b64, "macos").is_err());
    }

    #[test]
    fn pick_legacy_launcher_asset_prefers_arm64_and_universal_on_macos() {
        let assets = vec![
            GitHubAssetDoc {
                name: "VERA 20000 LAUNCHER_0.2.0_x86_64.dmg".to_string(),
                browser_download_url: "https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.2.0/x86_64.dmg".to_string(),
                size: None,
                digest: None,
            },
            GitHubAssetDoc {
                name: "VERA 20000 LAUNCHER_0.2.0_aarch64.dmg".to_string(),
                browser_download_url: "https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.2.0/aarch64.dmg".to_string(),
                size: None,
                digest: None,
            },
        ];
        assert_eq!(
            pick_legacy_launcher_asset(&assets, "macos").map(|a| a.name.as_str()),
            Some("VERA 20000 LAUNCHER_0.2.0_aarch64.dmg")
        );
        assert_eq!(
            pick_legacy_launcher_asset(&assets, "macos-x64").map(|a| a.name.as_str()),
            Some("VERA 20000 LAUNCHER_0.2.0_x86_64.dmg")
        );
    }

    #[test]
    fn download_state_prevents_concurrent_downloads_and_releases_on_drop() {
        let st = DownloadState::default();
        let g1 = st.try_begin().expect("first acquire succeeds");
        assert!(st.try_begin().is_err(), "second concurrent acquire must fail");
        st.request_cancel();
        assert!(g1.is_cancelled());
        drop(g1);
        let g2 = st.try_begin().expect("re-acquire succeeds after drop");
        assert!(!g2.is_cancelled());
    }

    #[test]
    fn validate_downloaded_installer_enforces_dir_boundary_and_os_extension() {
        let base = std::env::temp_dir().join(format!(
            "vera_updater_dl_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let dl_dir = base.join("downloads");
        let outside = base.join("outside");
        fs::create_dir_all(&dl_dir).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let valid_names: &[&str] = if cfg!(target_os = "macos") {
            &["vera20k-0.4.9-macos-arm64.dmg"]
        } else if cfg!(windows) {
            &["vera20k-0.4.9-windows-x64-setup.exe"]
        } else {
            &[
                "vera20k-0.4.9-linux-x64.AppImage",
                "vera20k-launcher-0.4.9-linux-x64.deb",
            ]
        };
        for name in valid_names {
            let ok_file = dl_dir.join(name);
            fs::write(&ok_file, b"ok").unwrap();
            assert!(validate_downloaded_installer_in_dir(ok_file.to_str().unwrap(), &dl_dir).is_ok());
        }
        let bad_ext = dl_dir.join("script.sh");
        let escaped = outside.join(valid_names[0]);
        fs::write(&bad_ext, b"no").unwrap();
        fs::write(&escaped, b"no").unwrap();

        assert!(validate_downloaded_installer_in_dir(bad_ext.to_str().unwrap(), &dl_dir).is_err());
        assert!(validate_downloaded_installer_in_dir(escaped.to_str().unwrap(), &dl_dir).is_err());

        let _ = fs::remove_dir_all(&base);
    }
}
