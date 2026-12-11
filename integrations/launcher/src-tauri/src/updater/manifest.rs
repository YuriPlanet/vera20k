use base64::Engine;
use serde::Deserialize;
use std::collections::BTreeMap;

use super::download::fetch_bounded_bytes;
use super::{
    installer_suffix, launcher_manifest_target, EngineUpdateInfo, LauncherUpdateInfo, SemVer,
    ENGINE_DOWNLOAD_BASE, ENGINE_GITHUB_RELEASES_URL, ENGINE_UPDATE_PUBKEY_B64,
    MAX_INSTALLER_BYTES, MAX_MANIFEST_BYTES, MAX_SIGNATURE_BYTES, SUPPORTED_UPDATER_VERSION,
};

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

pub(super) fn is_valid_sha256_hex(s: &str) -> bool {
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

pub(super) async fn fetch_raw_r2_manifest_and_sig(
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

pub(super) async fn fetch_verified_engine_offer(
    client: &reqwest::Client,
    platform: &str,
) -> Result<ManifestOffer, String> {
    let (manifest_bytes, sig_bytes) = fetch_raw_r2_manifest_and_sig(client).await?;
    verify_engine_manifest(&manifest_bytes, &sig_bytes, ENGINE_UPDATE_PUBKEY_B64, platform)
}

pub(super) fn engine_info_from_offer(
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

pub(super) fn launcher_info_from_r2_offer(offer: ManifestOffer, current_ver_str: &str) -> LauncherUpdateInfo {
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
