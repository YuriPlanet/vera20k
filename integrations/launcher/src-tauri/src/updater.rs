use crate::config::app_data_dir;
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
pub const LAUNCHER_RELEASE_TAG_PREFIX: &str = "launcher-v";

const SUPPORTED_UPDATER_VERSION: u32 = 1;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_SIGNATURE_BYTES: usize = 1024;
const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
const LAUNCHER_USER_AGENT: &str = concat!(
    "VERA20k-Desktop-Launcher/",
    env!("CARGO_PKG_VERSION"),
    " (+https://vera20k.org)"
);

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
    pub notes: Vec<String>,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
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

/// Cryptographically verifies a VERA20k release manifest (`latest.json`) and its
/// base64 Ed25519 signature (`manifest.json.sig`) against the pinned update public key.
pub fn verify_engine_manifest(
    manifest_bytes: &[u8],
    sig_bytes: &[u8],
    pubkey_b64: &str,
    platform: &str,
) -> Result<ManifestOffer, String> {
    let header: ManifestHeader =
        serde_json::from_slice(manifest_bytes).map_err(|e| format!("Invalid manifest JSON: {e}"))?;
    let version = SemVer::parse(&header.version)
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
            return Ok(ManifestOffer::NewKey {
                version,
                tag: expected_tag,
            });
        }
        return Err("Manifest Ed25519 signature verification failed".to_string());
    }

    if header.updater > SUPPORTED_UPDATER_VERSION {
        return Ok(ManifestOffer::Manual {
            version,
            tag: expected_tag,
            notes: header.notes,
        });
    }

    let Some(suffix) = installer_suffix(platform) else {
        return Ok(ManifestOffer::Manual {
            version,
            tag: expected_tag,
            notes: header.notes,
        });
    };

    let files_doc: ManifestFiles = serde_json::from_slice(manifest_bytes)
        .map_err(|e| format!("Invalid manifest files table: {e}"))?;
    let Some(entry) = files_doc.files.get(platform) else {
        return Ok(ManifestOffer::Manual {
            version,
            tag: expected_tag,
            notes: header.notes,
        });
    };

    let safe_name = !entry.name.starts_with('.')
        && entry
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    let expected_name = format!("vera20k-{version}{suffix}");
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

    Ok(ManifestOffer::Verified(VerifiedRelease {
        version,
        tag: expected_tag,
        key: entry.key.clone(),
        name: entry.name.clone(),
        sha256: sha_lower,
        size: entry.size,
        notes: header.notes,
    }))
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
            if !clean.is_empty() {
                out.push(clean.to_string());
            }
        }
        if out.len() >= 10 {
            break;
        }
    }
    if out.is_empty() {
        for line in body.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            out.push(line.to_string());
            if out.len() >= 5 {
                break;
            }
        }
    }
    out
}

fn pick_launcher_asset<'a>(
    assets: &'a [GitHubAssetDoc],
    platform: &str,
) -> Option<&'a GitHubAssetDoc> {
    if platform == "macos" {
        if let Some(exact) = assets.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.ends_with(".dmg") && (lower.contains("aarch64") || lower.contains("arm64"))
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
            "macos-x64" => lower.ends_with(".dmg") && (lower.contains("x64") || lower.contains("x86_64") || lower.contains("intel")),
            "windows" => lower.ends_with(".msi") || lower.ends_with("-setup.exe") || lower.ends_with(".exe"),
            "linux" => lower.ends_with(".appimage") || lower.ends_with(".deb"),
            _ => false,
        }
    };
    assets.iter().find(|a| matches_platform(&a.name))
}

fn parse_launcher_tag_semver(tag: &str) -> Option<SemVer> {
    let trimmed = tag.trim();
    if trimmed.len() <= LAUNCHER_RELEASE_TAG_PREFIX.len()
        || !trimmed[..LAUNCHER_RELEASE_TAG_PREFIX.len()]
            .eq_ignore_ascii_case(LAUNCHER_RELEASE_TAG_PREFIX)
    {
        return None;
    }
    SemVer::parse(&trimmed[LAUNCHER_RELEASE_TAG_PREFIX.len()..])
}

fn launcher_update_info_from_doc(
    doc: GitHubReleaseDoc,
    latest_ver: SemVer,
    current_version_str: &str,
    platform: &str,
) -> LauncherUpdateInfo {
    let current_ver = SemVer::parse(current_version_str);
    let update_available = current_ver.is_some_and(|cur| latest_ver > cur);
    let picked = pick_launcher_asset(&doc.assets, platform);
    let notes = doc
        .body
        .as_deref()
        .map(parse_markdown_bullets)
        .unwrap_or_default();
    let release_page_url = doc
        .html_url
        .filter(|u| validate_updater_url(u).is_ok())
        .unwrap_or_else(|| LAUNCHER_GITHUB_RELEASES_URL.to_string());

    LauncherUpdateInfo {
        current_version: current_version_str.to_string(),
        latest_version: Some(latest_ver.to_string()),
        latest_tag: Some(doc.tag_name),
        update_available,
        notes,
        asset_name: picked.map(|a| a.name.clone()),
        asset_url: picked
            .map(|a| a.browser_download_url.clone())
            .filter(|u| validate_updater_url(u).is_ok()),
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
    // `/repos/YuriPlanet/vera20k/releases?per_page=20` returns an array mixing
    // engine releases (`v0.4.x`) and launcher releases (`launcher-v*`). Only
    // stable `launcher-v*` releases qualify so engine tags are never offered as
    // launcher updates.
    if let Ok(docs) = serde_json::from_slice::<Vec<GitHubReleaseDoc>>(body_bytes) {
        let mut best: Option<(SemVer, GitHubReleaseDoc)> = None;
        for doc in docs {
            if doc.draft || doc.prerelease {
                continue;
            }
            let Some(ver) = parse_launcher_tag_semver(&doc.tag_name) else {
                continue;
            };
            if best.as_ref().is_none_or(|(best_ver, _)| ver > *best_ver) {
                best = Some((ver, doc));
            }
        }
        return match best {
            Some((ver, doc)) => Ok(launcher_update_info_from_doc(
                doc,
                ver,
                current_version_str,
                platform,
            )),
            None => Ok(LauncherUpdateInfo {
                current_version: current_version_str.to_string(),
                latest_version: None,
                latest_tag: None,
                update_available: false,
                notes: Vec::new(),
                asset_name: None,
                asset_url: None,
                release_page_url: LAUNCHER_GITHUB_RELEASES_URL.to_string(),
                published_at: None,
                error: None,
            }),
        };
    }

    let doc: GitHubReleaseDoc =
        serde_json::from_slice(body_bytes).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
    let latest_ver = parse_launcher_tag_semver(&doc.tag_name)
        .or_else(|| SemVer::parse(&doc.tag_name))
        .ok_or_else(|| format!("GitHub release tag is not valid SemVer: {}", doc.tag_name))?;
    Ok(launcher_update_info_from_doc(
        doc,
        latest_ver,
        current_version_str,
        platform,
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

async fn fetch_verified_engine_offer(
    client: &reqwest::Client,
    platform: &str,
) -> Result<ManifestOffer, String> {
    let latest_url = format!("{ENGINE_DOWNLOAD_BASE}latest.json");
    let manifest_bytes = fetch_bounded_bytes(client, &latest_url, MAX_MANIFEST_BYTES).await?;

    // Extract version before verification solely to locate the matching signature path.
    let header: ManifestHeader = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("Invalid latest.json manifest: {e}"))?;
    let ver = SemVer::parse(&header.version)
        .ok_or_else(|| format!("Invalid version in latest.json: {}", header.version))?;
    let sig_url = format!("{ENGINE_DOWNLOAD_BASE}releases/v{ver}/manifest.json.sig");
    let sig_bytes = fetch_bounded_bytes(client, &sig_url, MAX_SIGNATURE_BYTES).await?;

    verify_engine_manifest(&manifest_bytes, &sig_bytes, ENGINE_UPDATE_PUBKEY_B64, platform)
}

async fn check_engine_update(
    client: &reqwest::Client,
    current_engine_version: Option<&str>,
    platform: &str,
) -> EngineUpdateInfo {
    let current_parsed = current_engine_version.and_then(SemVer::parse);
    let current_display = current_parsed
        .map(|v| v.to_string())
        .or_else(|| current_engine_version.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));

    match fetch_verified_engine_offer(client, platform).await {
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

async fn check_launcher_update(client: &reqwest::Client, platform: &str) -> LauncherUpdateInfo {
    let current_ver = env!("CARGO_PKG_VERSION").to_string();
    let resp = match client
        .get(LAUNCHER_GITHUB_LATEST_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return LauncherUpdateInfo {
                current_version: current_ver,
                latest_version: None,
                latest_tag: None,
                update_available: false,
                notes: Vec::new(),
                asset_name: None,
                asset_url: None,
                release_page_url: LAUNCHER_GITHUB_RELEASES_URL.to_string(),
                published_at: None,
                error: Some(format!("Network error checking launcher releases: {e}")),
            };
        }
    };

    // 404 is expected before the first GitHub release of the launcher is published.
    if resp.status().as_u16() == 404 {
        return LauncherUpdateInfo {
            current_version: current_ver,
            latest_version: None,
            latest_tag: None,
            update_available: false,
            notes: Vec::new(),
            asset_name: None,
            asset_url: None,
            release_page_url: LAUNCHER_GITHUB_RELEASES_URL.to_string(),
            published_at: None,
            error: None,
        };
    }

    if !resp.status().is_success() {
        return LauncherUpdateInfo {
            current_version: current_ver,
            latest_version: None,
            latest_tag: None,
            update_available: false,
            notes: Vec::new(),
            asset_name: None,
            asset_url: None,
            release_page_url: LAUNCHER_GITHUB_RELEASES_URL.to_string(),
            published_at: None,
            error: Some(format!(
                "GitHub releases returned HTTP {}",
                resp.status()
            )),
        };
    }

    let mut bytes = Vec::new();
    let mut resp = resp;
    while let Some(chunk) = match resp.chunk().await {
        Ok(c) => c,
        Err(e) => {
            return LauncherUpdateInfo {
                current_version: current_ver,
                latest_version: None,
                latest_tag: None,
                update_available: false,
                notes: Vec::new(),
                asset_name: None,
                asset_url: None,
                release_page_url: LAUNCHER_GITHUB_RELEASES_URL.to_string(),
                published_at: None,
                error: Some(format!("Failed reading GitHub release response: {e}")),
            };
        }
    } {
        if bytes.len().saturating_add(chunk.len()) > 512 * 1024 {
            return LauncherUpdateInfo {
                current_version: current_ver,
                latest_version: None,
                latest_tag: None,
                update_available: false,
                notes: Vec::new(),
                asset_name: None,
                asset_url: None,
                release_page_url: LAUNCHER_GITHUB_RELEASES_URL.to_string(),
                published_at: None,
                error: Some("GitHub release metadata exceeded size limit.".to_string()),
            };
        }
        bytes.extend_from_slice(&chunk);
    }

    match parse_github_launcher_release(&bytes, &current_ver, platform) {
        Ok(info) => info,
        Err(err) => LauncherUpdateInfo {
            current_version: current_ver,
            latest_version: None,
            latest_tag: None,
            update_available: false,
            notes: Vec::new(),
            asset_name: None,
            asset_url: None,
            release_page_url: LAUNCHER_GITHUB_RELEASES_URL.to_string(),
            published_at: None,
            error: Some(err),
        },
    }
}

pub async fn check_all_updates(
    current_engine_version: Option<String>,
) -> Result<UpdateCheckResult, String> {
    let r2_client = build_http_client(15, false)?;
    let gh_client = build_http_client(15, true)?;
    let platform = current_platform_key();
    let (engine, launcher) = tokio::join!(
        check_engine_update(&r2_client, current_engine_version.as_deref(), platform),
        check_launcher_update(&gh_client, platform),
    );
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

/// Re-verifies the official Ed25519 manifest on the Rust side and downloads the
/// verified VERA20k installer for the current platform into `app_data_dir()/downloads/`,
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

    let dl_dir = downloads_dir();
    fs::create_dir_all(&dl_dir)
        .map_err(|e| format!("Failed to create downloads directory: {e}"))?;
    let final_path = dl_dir.join(&release.name);

    // Instant reuse if the exact verified installer is already cached on disk.
    if final_path.is_file() {
        let fp = final_path.clone();
        let hash_res = tokio::task::spawn_blocking(move || hash_file_sha256(&fp))
            .await
            .ok()
            .and_then(Result::ok);
        if let Some((existing_sha, existing_size)) = hash_res {
            if existing_sha == release.sha256 && existing_size == release.size {
                let _ = app.emit(
                    "installer-download-progress",
                    InstallerDownloadProgress {
                        downloaded_bytes: release.size,
                        total_bytes: release.size,
                        percent: 100,
                        filename: release.name.clone(),
                        phase: "done".to_string(),
                    },
                );
                return Ok(InstallerDownloadResult {
                    path: final_path.to_string_lossy().to_string(),
                    filename: release.name,
                    sha256: release.sha256,
                    size_bytes: release.size,
                    reused_cached: true,
                });
            }
        }
    }

    let dl_client = reqwest::Client::builder()
        .user_agent(LAUNCHER_USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .build()
        .map_err(|e| format!("Failed to build download client: {e}"))?;

    let download_url = format!("{ENGINE_DOWNLOAD_BASE}{}", release.key);
    let mut resp = tokio::select! {
        res = dl_client.get(&download_url).send() => {
            res.map_err(|e| format!("Failed to start download: {e}"))?
        }
        _ = guard.cancelled() => return Err("Download cancelled.".to_string()),
    };
    if !resp.status().is_success() {
        return Err(format!(
            "Download server returned HTTP {} for {}",
            resp.status(),
            release.name
        ));
    }

    let part_path = dl_dir.join(format!("{}.part", release.name));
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
            if downloaded > release.size {
                return Err("Downloaded file exceeded verified manifest size.".to_string());
            }
            out_file
                .write_all(&chunk)
                .map_err(|e| format!("Failed writing installer to disk: {e}"))?;
            hasher.update(&chunk);

            if last_emit.elapsed() >= Duration::from_millis(100) || downloaded == release.size {
                last_emit = Instant::now();
                let pct = ((downloaded.saturating_mul(100)) / release.size.max(1)).min(100) as u8;
                let _ = app.emit(
                    "installer-download-progress",
                    InstallerDownloadProgress {
                        downloaded_bytes: downloaded,
                        total_bytes: release.size,
                        percent: pct,
                        filename: release.name.clone(),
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
            downloaded_bytes: downloaded,
            total_bytes: release.size,
            percent: 100,
            filename: release.name.clone(),
            phase: "verifying".to_string(),
        },
    );

    if downloaded != release.size {
        let _ = fs::remove_file(&part_path);
        return Err(format!(
            "Installer size mismatch: expected {} bytes, got {} bytes.",
            release.size, downloaded
        ));
    }

    let actual_sha = hex::encode(hasher.finalize());
    if actual_sha != release.sha256 {
        let _ = fs::remove_file(&part_path);
        return Err(
            "Installer SHA-256 verification failed; corrupted file removed.".to_string(),
        );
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
            downloaded_bytes: release.size,
            total_bytes: release.size,
            percent: 100,
            filename: release.name.clone(),
            phase: "done".to_string(),
        },
    );

    Ok(InstallerDownloadResult {
        path: final_path.to_string_lossy().to_string(),
        filename: release.name,
        sha256: release.sha256,
        size_bytes: release.size,
        reused_cached: false,
    })
}

fn parse_validated_https_url(raw: &str) -> Result<reqwest::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '<' | '>'))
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
        lower_name.ends_with(".appimage")
    };
    if !allowed_ext {
        return Err("Unsupported installer file type for this operating system.".to_string());
    }
    Ok((canon_file, lower_name))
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
        assert!(SemVer::parse("0.4.7").unwrap() > SemVer::parse("0.4.6").unwrap());
        assert!(SemVer::parse("0.10.0").unwrap() > SemVer::parse("0.4.9").unwrap());
        assert_eq!(SemVer::parse("01.2.3"), None);
        assert_eq!(SemVer::parse("not-a-version"), None);
    }

    #[test]
    fn verify_engine_manifest_accepts_valid_ed25519_and_rejects_tampering_or_traversal() {
        let (kp, pub_b64) = make_keypair();
        let sha = "a".repeat(64);
        let manifest = format!(
            r#"{{
              "version": "0.4.7",
              "tag": "v0.4.7",
              "updater": 1,
              "update_key": "{pub_b64}",
              "notes": ["Improved AI harvesting.", "Fixed replay desync."],
              "files": {{
                "macos": {{
                  "key": "releases/v0.4.7/vera20k-0.4.7-macos-arm64.dmg",
                  "name": "vera20k-0.4.7-macos-arm64.dmg",
                  "sha256": "{sha}",
                  "size": 52000000
                }}
              }}
            }}"#
        );
        let sig = sign_b64(&kp, manifest.as_bytes());
        let offer = verify_engine_manifest(manifest.as_bytes(), &sig, &pub_b64, "macos")
            .expect("valid signed manifest should verify");
        match offer {
            ManifestOffer::Verified(rel) => {
                assert_eq!(rel.version, SemVer::parse("0.4.7").unwrap());
                assert_eq!(rel.name, "vera20k-0.4.7-macos-arm64.dmg");
                assert_eq!(rel.notes.len(), 2);
                assert_eq!(rel.sha256, sha);
            }
            other => panic!("expected Verified offer, got {other:?}"),
        }

        // Tampered manifest fails signature check
        let tampered = manifest.replace("52000000", "52000001");
        assert!(verify_engine_manifest(tampered.as_bytes(), &sig, &pub_b64, "macos").is_err());

        // Path traversal key signed even by valid key is rejected
        let bad_key_manifest = manifest.replace(
            "releases/v0.4.7/vera20k-0.4.7-macos-arm64.dmg",
            "releases/v0.4.7/../evil.dmg",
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
    fn parse_github_release_picks_platform_asset_and_markdown_bullets() {
        let json = r###"[
          {
            "tag_name": "v0.4.8",
            "html_url": "https://github.com/YuriPlanet/vera20k/releases/tag/v0.4.8",
            "published_at": "2026-12-08T12:00:00Z",
            "body": "- Engine release should be ignored by launcher updater",
            "assets": [
              {"name": "vera20k-0.4.8-macos-arm64.dmg", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.8/vera20k-0.4.8-macos-arm64.dmg"}
            ]
          },
          {
            "tag_name": "launcher-v0.3.0",
            "prerelease": true,
            "html_url": "https://github.com/YuriPlanet/vera20k/releases/tag/launcher-v0.3.0",
            "assets": []
          },
          {
            "tag_name": "launcher-v0.2.0",
            "html_url": "https://github.com/YuriPlanet/vera20k/releases/tag/launcher-v0.2.0",
            "published_at": "2026-12-05T12:00:00Z",
            "body": "## Changes\n- Added Ed25519 verified engine updater\n- Added GitHub launcher release checker\n",
            "assets": [
              {"name": "VERA.20.000.LAUNCHER_0.2.0_aarch64.dmg", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.2.0/VERA.20.000.LAUNCHER_0.2.0_aarch64.dmg"},
              {"name": "VERA 20 000 LAUNCHER_0.2.0_x64-setup.exe", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.2.0/VERA%2020%20000%20LAUNCHER_0.2.0_x64-setup.exe"},
              {"name": "vera-20-000-launcher_0.2.0_amd64.deb", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.2.0/vera-20-000-launcher_0.2.0_amd64.deb"}
            ]
          }
        ]"###;
        let mac = parse_github_launcher_release(json.as_bytes(), "0.1.0", "macos").unwrap();
        assert!(mac.update_available);
        assert_eq!(mac.latest_version.as_deref(), Some("0.2.0"));
        assert_eq!(mac.latest_tag.as_deref(), Some("launcher-v0.2.0"));
        assert_eq!(
            mac.asset_name.as_deref(),
            Some("VERA.20.000.LAUNCHER_0.2.0_aarch64.dmg")
        );
        assert_eq!(
            mac.notes,
            vec![
                "Added Ed25519 verified engine updater",
                "Added GitHub launcher release checker"
            ]
        );

        let up_to_date = parse_github_launcher_release(json.as_bytes(), "0.2.0", "windows").unwrap();
        assert!(!up_to_date.update_available);
        assert_eq!(
            up_to_date.asset_name.as_deref(),
            Some("VERA 20 000 LAUNCHER_0.2.0_x64-setup.exe")
        );

        let linux = parse_github_launcher_release(json.as_bytes(), "0.1.0", "linux").unwrap();
        assert!(linux.update_available);
        assert_eq!(
            linux.asset_name.as_deref(),
            Some("vera-20-000-launcher_0.2.0_amd64.deb")
        );

        // An engine-only releases array must never offer an engine release as a launcher update.
        let engine_only = r###"[{"tag_name":"v0.4.8","html_url":"https://github.com/YuriPlanet/vera20k/releases/tag/v0.4.8","assets":[{"name":"vera20k-0.4.8-macos-arm64.dmg","browser_download_url":"https://github.com/YuriPlanet/vera20k/releases/download/v0.4.8/vera20k-0.4.8-macos-arm64.dmg"}]}]"###;
        let none_yet = parse_github_launcher_release(engine_only.as_bytes(), "0.1.0", "macos").unwrap();
        assert!(!none_yet.update_available);
        assert!(none_yet.latest_version.is_none());
        assert!(none_yet.error.is_none());
    }

    #[test]
    fn validate_external_url_allows_only_official_https_hosts() {
        assert!(validate_external_url("https://github.com/YuriPlanet/vera20k/releases/latest").is_ok());
        assert!(validate_external_url("https://vera20k.org/download/macos").is_ok());
        assert!(validate_external_url("https://downloads.vera20k.org/latest.json").is_ok());
        assert!(validate_external_url("https://discord.gg/kmjRUn5m5F").is_ok());
        assert!(validate_external_url("https://discord.gg/kmjRUn5m5F?x=1").is_err());
        assert!(validate_external_url("https://discord.gg/random-server").is_err());

        // Exact-path-pinned music attribution & CC license URLs open in the browser...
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
            // ...but updater release/asset URLs never permit third-party hosts.
            assert!(validate_updater_url(allowed).is_err(), "updater must reject {allowed}");
        }
        assert!(validate_updater_url("https://discord.gg/kmjRUn5m5F").is_err());
        assert!(validate_updater_url("https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.1.0/app.dmg").is_ok());

        // Arbitrary paths, queries, or fragments on attribution hosts are rejected.
        for disallowed in [
            "https://opengameart.org/content/other-track",
            "https://opengameart.org/content/claimed-by-the-void?ref=evil",
            "https://opengameart.org/content/target-position#frag",
            "https://creatorchords.com/music/other/",
            "https://creatorchords.com/music/circuits/?dl=1",
            "https://creativecommons.org/licenses/by-nc/4.0/",
            "https://creativecommons.org/licenses/by/4.0/?x=1",
        ] {
            assert!(validate_external_url(disallowed).is_err(), "should reject {disallowed}");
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
    fn pick_launcher_asset_prefers_arm64_over_x86_64_on_macos() {
        let assets = vec![
            GitHubAssetDoc {
                name: "VERA 20 000 LAUNCHER_0.2.0_x86_64.dmg".to_string(),
                browser_download_url: "https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.2.0/x86_64.dmg".to_string(),
            },
            GitHubAssetDoc {
                name: "VERA 20 000 LAUNCHER_0.2.0_aarch64.dmg".to_string(),
                browser_download_url: "https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.2.0/aarch64.dmg".to_string(),
            },
        ];
        assert_eq!(
            pick_launcher_asset(&assets, "macos").map(|a| a.name.as_str()),
            Some("VERA 20 000 LAUNCHER_0.2.0_aarch64.dmg")
        );
        assert_eq!(
            pick_launcher_asset(&assets, "macos-x64").map(|a| a.name.as_str()),
            Some("VERA 20 000 LAUNCHER_0.2.0_x86_64.dmg")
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

        let valid_ext = if cfg!(target_os = "macos") {
            "vera20k-0.4.7.dmg"
        } else if cfg!(windows) {
            "vera20k-0.4.7.exe"
        } else {
            "vera20k-0.4.7.AppImage"
        };
        let ok_file = dl_dir.join(valid_ext);
        let bad_ext = dl_dir.join("script.sh");
        let escaped = outside.join(valid_ext);
        fs::write(&ok_file, b"ok").unwrap();
        fs::write(&bad_ext, b"no").unwrap();
        fs::write(&escaped, b"no").unwrap();

        assert!(validate_downloaded_installer_in_dir(ok_file.to_str().unwrap(), &dl_dir).is_ok());
        assert!(validate_downloaded_installer_in_dir(bad_ext.to_str().unwrap(), &dl_dir).is_err());
        assert!(validate_downloaded_installer_in_dir(escaped.to_str().unwrap(), &dl_dir).is_err());

        let _ = fs::remove_dir_all(&base);
    }
}
