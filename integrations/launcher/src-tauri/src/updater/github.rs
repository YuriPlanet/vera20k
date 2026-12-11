use serde::Deserialize;

use super::manifest::is_valid_sha256_hex;
use super::{
    launcher_manifest_target, validate_updater_url, LauncherUpdateInfo, SemVer,
    LAUNCHER_GITHUB_LATEST_API, LAUNCHER_GITHUB_RELEASES_URL, LEGACY_LAUNCHER_TAG_PREFIX,
    MAX_INSTALLER_BYTES,
};

#[derive(Debug, Deserialize)]
pub(super) struct GitHubReleaseDoc {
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
pub(super) struct GitHubAssetDoc {
    pub(super) name: String,
    pub(super) browser_download_url: String,
    #[serde(default)]
    pub(super) size: Option<u64>,
    #[serde(default)]
    pub(super) digest: Option<String>,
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

pub(super) fn pick_legacy_launcher_asset<'a>(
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

pub(super) fn match_github_launcher_release(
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

pub(super) fn empty_launcher_update_info(current_version_str: &str) -> LauncherUpdateInfo {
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

pub(super) fn launcher_update_info_from_github_doc(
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

pub(super) async fn check_launcher_update_github(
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
