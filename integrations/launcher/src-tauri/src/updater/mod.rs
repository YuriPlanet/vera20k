mod download;
mod github;
#[cfg(all(unix, not(target_os = "macos")))]
mod install_linux;
#[cfg(target_os = "macos")]
mod install_macos;
#[cfg(windows)]
mod install_windows;
mod manifest;
#[cfg(test)]
mod tests;

pub use download::{download_verified_engine_installer, download_verified_launcher_installer};
#[cfg(test)]
pub use github::parse_github_launcher_release;
#[cfg(test)]
pub use manifest::ManifestOffer;

use crate::config;
use serde::Serialize;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(unix)]
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::AppHandle;
use tokio::sync::Notify;

use download::{build_http_client, downloads_dir};
use github::{check_launcher_update_github, empty_launcher_update_info};
use manifest::{
    engine_info_from_offer, fetch_raw_r2_manifest_and_sig, launcher_info_from_r2_offer,
    verify_engine_manifest, verify_launcher_manifest,
};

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
        install_macos::install_engine(&canon_file, raw_path, current_vera_bin)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = current_ra2_dir;
        install_linux::install_engine(&canon_file, &lower_name, current_vera_bin)
    }

    #[cfg(windows)]
    {
        install_windows::install_engine(&canon_file, raw_path, current_vera_bin, current_ra2_dir)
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
        install_windows::install_launcher(app, &canon_file)
    }

    #[cfg(target_os = "macos")]
    {
        install_macos::install_launcher(app, &canon_file, raw_path)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        install_linux::install_launcher(app, &canon_file, &lower_name, raw_path)
    }
}

/// Opens a previously downloaded installer confined strictly to `app_data_dir()/downloads/`.
pub fn open_downloaded_installer(raw_path: &str) -> Result<(), String> {
    let dl_dir = downloads_dir();
    let (canon_file, lower_name) = validate_downloaded_installer_in_dir(raw_path, &dl_dir)?;

    #[cfg(target_os = "macos")]
    {
        let _ = &lower_name;
        install_macos::open_installer(&canon_file)
    }

    #[cfg(windows)]
    {
        install_windows::open_installer(&canon_file, &lower_name)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        install_linux::open_installer(&canon_file, &lower_name, &dl_dir)
    }
}
