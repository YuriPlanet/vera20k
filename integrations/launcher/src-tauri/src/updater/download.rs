use crate::config::app_data_dir;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

use super::github::check_launcher_update_github;
use super::manifest::{
    fetch_raw_r2_manifest_and_sig, fetch_verified_engine_offer, is_valid_sha256_hex,
    verify_launcher_manifest, ManifestOffer,
};
use super::{
    current_platform_key, validate_updater_url, DownloadGuard, DownloadState,
    InstallerDownloadProgress, InstallerDownloadResult, SemVer, ENGINE_DOWNLOAD_BASE,
    ENGINE_UPDATE_PUBKEY_B64, LAUNCHER_USER_AGENT, MAX_INSTALLER_BYTES,
};

pub(super) fn build_http_client(timeout_secs: u64, allow_redirects: bool) -> Result<reqwest::Client, String> {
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

pub(super) async fn fetch_bounded_bytes(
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

pub(super) fn downloads_dir() -> PathBuf {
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
