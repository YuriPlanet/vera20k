use crate::config::{app_data_dir, vera_profile_dir};
use base64::Engine as _;
use reqwest::header::{HeaderValue, AUTHORIZATION, IF_NONE_MATCH};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::AppHandle;

use super::{
    extract_api_error, normalize_lobby_url, LobbyManager, OnlineCatalogMap,
    OnlineMapCatalogResponse, RoomMapDownloadResult, RoomMapUploadResult, MAP_CHUNK_SIZE,
    MAX_ROOM_MAP_BYTES, OFFICIAL_CATEGORIES_URL, OFFICIAL_LOBBY_URL,
};

/// Pauses before sending a map chunk again after a temporary failure.
const UPLOAD_RETRY_WAITS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(8),
];

pub fn is_safe_catalog_filename(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') || name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(|c| c.is_control())
    {
        return false;
    }
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("map")
                || ext.eq_ignore_ascii_case("yrm")
                || ext.eq_ignore_ascii_case("mpr")
        })
}

pub(super) fn build_online_map_preview_url(base_url: &str, sha256: &str) -> Option<String> {
    let sha_lower = sha256.trim().to_ascii_lowercase();
    if sha_lower.len() != 64 || !sha_lower.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let base = base_url.trim().trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("http://")) {
        return None;
    }
    Some(format!("{base}/v1/library/previews/{sha_lower}.png"))
}

pub(super) fn find_installed_catalog_map_path(
    installed_files: &HashMap<String, (u64, PathBuf)>,
    file_name: &str,
    sha256: &str,
    byte_length: u64,
) -> Option<PathBuf> {
    let exact_key = file_name.to_ascii_lowercase();
    let stem_lower = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name)
        .to_ascii_lowercase();
    let stem_map_key = format!("{stem_lower}.map");
    let sha_lower = sha256.trim().to_ascii_lowercase();
    let sha_suffix_key =
        (sha_lower.len() == 64 && sha_lower.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| format!("{stem_lower}-{}.map", &sha_lower[..8]));

    // Prefer content-disambiguated `<stem>-<sha8>.map` ahead of exact/stem names so colliding maps match accurately.
    let candidates = [sha_suffix_key, Some(exact_key), Some(stem_map_key)];
    for key in candidates.into_iter().flatten() {
        if let Some((len, path)) = installed_files.get(&key) {
            if byte_length == 0 || *len == byte_length {
                return Some(path.clone());
            }
        }
    }
    None
}

pub(super) fn choose_map_save_path(maps_dir: &Path, file_name: &str, sha256: &str, bytes: &[u8]) -> PathBuf {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("map");
    let primary = maps_dir.join(format!("{stem}.map"));
    if primary.is_file() {
        if let Ok(existing) = fs::read(&primary) {
            if existing == bytes {
                return primary;
            }
        }
        return maps_dir.join(format!("{stem}-{}.map", &sha256[..8]));
    }
    primary
}

#[derive(Default)]
struct MapDetails {
    dimensions: Option<[u16; 2]>,
    author: Option<String>,
}

fn map_details(index: Option<&Value>) -> HashMap<String, MapDetails> {
    let Some(maps) = index.and_then(|v| v.get("maps")).and_then(Value::as_array) else {
        return HashMap::new();
    };
    maps.iter()
        .filter_map(|row| {
            let dimension = |key: &str| {
                u16::try_from(row.get(key)?.as_u64()?)
                    .ok()
                    .filter(|n| *n > 0)
            };
            let dimensions = dimension("width")
                .zip(dimension("height"))
                .map(|(w, h)| [w, h]);
            let author = row.get("author").and_then(Value::as_str).map(str::to_owned);
            Some((
                row.get("sha256")?.as_str()?.to_owned(),
                MapDetails { dimensions, author },
            ))
        })
        .collect()
}

#[cfg(test)]
#[test]
fn catalog_details_skip_unknown_sizes() {
    let details = map_details(Some(&json!({"maps":[
        {"sha256":"rect","width":200,"height":180,"author":"Sam"},
        {"sha256":"missing","width":0,"height":80}
    ]})));
    assert_eq!(details["rect"].dimensions, Some([200, 180]));
    assert_eq!(details["rect"].author.as_deref(), Some("Sam"));
    assert_eq!(details["missing"].dimensions, None);
    assert!(map_details(None).is_empty());
}

impl LobbyManager {
    pub async fn fetch_map_catalog(
        &self,
        lobby_url: Option<&str>,
        vera_bin: Option<&str>,
    ) -> Result<OnlineMapCatalogResponse, String> {
        let base = normalize_lobby_url(lobby_url);
        let cache_dir = app_data_dir().join("online-cache");
        let _ = fs::create_dir_all(&cache_dir);
        let catalog_cache = cache_dir.join("catalog.json");
        let etag_cache = cache_dir.join("catalog.etag");

        let mut req_builder = self.http.get(format!("{base}/v1/library/catalog"));
        if let Ok(etag) = fs::read_to_string(&etag_cache) {
            let trimmed = etag.trim();
            if !trimmed.is_empty() && catalog_cache.is_file() {
                if let Ok(hv) = HeaderValue::from_str(trimmed) {
                    req_builder = req_builder.header(IF_NONE_MATCH, hv);
                }
            }
        }

        let res = req_builder
            .send()
            .await
            .map_err(|e| format!("Failed to load online map catalog: {e}"))?;
        let raw_json = if res.status() == reqwest::StatusCode::NOT_MODIFIED {
            fs::read_to_string(&catalog_cache)
                .map_err(|e| format!("Failed to read cached catalog: {e}"))?
        } else if res.status().is_success() {
            let new_etag = res
                .headers()
                .get("etag")
                .and_then(|v| v.to_str().ok())
                .map(String::from);
            let body = res
                .text()
                .await
                .map_err(|e| format!("Failed to read catalog body: {e}"))?;
            let _ = fs::write(&catalog_cache, &body);
            if let Some(et) = new_etag {
                let _ = fs::write(&etag_cache, et);
            }
            body
        } else {
            let st = res.status();
            let txt = res.text().await.unwrap_or_default();
            return Err(extract_api_error(st, &txt));
        };

        let parsed: Value = serde_json::from_str(&raw_json)
            .map_err(|e| format!("Invalid map catalog JSON: {e}"))?;
        let revision = parsed
            .get("revision")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);

        // Descriptive metadata only. The catalog remains usable if either feed fails.
        let (categories_map, mut details) = if base == OFFICIAL_LOBBY_URL {
            let read = |url: String| async move {
                let response = self
                    .http
                    .get(url)
                    .timeout(std::time::Duration::from_secs(5))
                    .send()
                    .await
                    .ok()?
                    .error_for_status()
                    .ok()?;
                response.json::<Value>().await.ok()
            };
            let (categories, index) = tokio::join!(
                read(OFFICIAL_CATEGORIES_URL.to_string()),
                read(format!("{base}/v1/library/index"))
            );
            let categories = categories
                .and_then(|v| v.get("categories").cloned())
                .and_then(|v| serde_json::from_value::<HashMap<String, Vec<String>>>(v).ok())
                .unwrap_or_default();
            (categories, map_details(index.as_ref()))
        } else {
            (HashMap::new(), HashMap::new())
        };

        // Index installed files in VERA20k/Maps once (`lowercase_name -> (len, full_path)`)
        // so catalog entries get exact `installed` status + direct local paths (matching `.yrm`, `.map`, and `-<sha8>.map`).
        let maps_dir = vera_profile_dir(vera_bin).join("Maps");
        let installed_files: HashMap<String, (u64, PathBuf)> = fs::read_dir(&maps_dir)
            .ok()
            .into_iter()
            .flat_map(|it| it.flatten())
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                let fname = e.file_name().to_str()?.to_ascii_lowercase();
                Some((fname, (meta.len(), e.path())))
            })
            .collect();

        let empty = Vec::new();
        let raw_maps = parsed
            .get("maps")
            .and_then(|v| v.as_array())
            .unwrap_or(&empty);

        let mut maps = Vec::with_capacity(raw_maps.len());
        for entry in raw_maps {
            let Some(sha256) = entry.get("sha256").and_then(|v| v.as_str()) else {
                continue;
            };
            let file_name = entry
                .get("file_name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !is_safe_catalog_filename(file_name) {
                continue;
            }
            let name = entry
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(file_name);
            let players = entry
                .get("players")
                .and_then(|v| v.as_u64())
                .unwrap_or(2) as u32;
            let byte_length = entry
                .get("byte_length")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let installed_path = find_installed_catalog_map_path(
                &installed_files,
                file_name,
                sha256,
                byte_length,
            )
            .map(|p| p.to_string_lossy().to_string());
            let installed = installed_path.is_some();
            let preview_url = build_online_map_preview_url(&base, sha256);

            let details = details.remove(sha256).unwrap_or_default();
            maps.push(OnlineCatalogMap {
                dimensions: details.dimensions,
                author: details.author,
                sha256: sha256.to_string(),
                name: name.to_string(),
                file_name: file_name.to_string(),
                players,
                byte_length,
                categories: categories_map.get(sha256).cloned().unwrap_or_default(),
                installed,
                installed_path,
                preview_url,
            });
        }

        let total = maps.len();
        Ok(OnlineMapCatalogResponse {
            revision,
            total,
            maps,
        })
    }

    pub async fn download_library_map(
        &self,
        lobby_url: Option<&str>,
        vera_bin: Option<&str>,
        sha256: &str,
        file_name: &str,
    ) -> Result<String, String> {
        let sha_lower = sha256.trim().to_ascii_lowercase();
        if sha_lower.len() != 64 || !sha_lower.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid map SHA-256".to_string());
        }
        if !is_safe_catalog_filename(file_name) {
            return Err("Invalid map filename".to_string());
        }
        let base = normalize_lobby_url(lobby_url);
        let res = self
            .http
            .get(format!("{base}/v1/library/maps/{sha_lower}"))
            .send()
            .await
            .map_err(|e| format!("Failed to download map: {e}"))?;
        if !res.status().is_success() {
            let st = res.status();
            let txt = res.text().await.unwrap_or_default();
            return Err(extract_api_error(st, &txt));
        }
        let bytes = res
            .bytes()
            .await
            .map_err(|e| format!("Failed to read map bytes: {e}"))?;
        let actual_sha = hex::encode(Sha256::digest(&bytes));
        if actual_sha != sha_lower {
            return Err("Downloaded map SHA-256 mismatch".to_string());
        }

        let maps_dir = vera_profile_dir(vera_bin).join("Maps");
        fs::create_dir_all(&maps_dir).map_err(|e| format!("Failed to create Maps dir: {e}"))?;

        let dest = choose_map_save_path(&maps_dir, file_name, &sha_lower, &bytes);
        let tmp = dest.with_extension("part");
        fs::write(&tmp, &bytes).map_err(|e| format!("Failed to save map: {e}"))?;
        fs::rename(&tmp, &dest).map_err(|e| format!("Failed to finalize map: {e}"))?;

        Ok(dest.to_string_lossy().to_string())
    }

    pub async fn upload_room_map(
        &self,
        app: &AppHandle,
        map_path: &str,
    ) -> Result<RoomMapUploadResult, String> {
        let bytes = fs::read(map_path).map_err(|e| format!("Failed to read map: {e}"))?;
        if bytes.is_empty() {
            return Err("Map file is empty.".to_string());
        }
        if bytes.len() > MAX_ROOM_MAP_BYTES {
            return Err("Map exceeds the 8 MiB Protocol v4 upload limit.".to_string());
        }
        let sha256 = hex::encode(Sha256::digest(&bytes));
        let byte_length = bytes.len() as u64;

        let mut offset = 0usize;
        let mut chunks_uploaded = 0usize;
        let mut skipped_by_library = false;

        while offset < bytes.len() {
            let end = (offset + MAP_CHUNK_SIZE).min(bytes.len());
            let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(&bytes[offset..end]);
            let chunk = json!({
                "digest": sha256,
                "byte_length": byte_length,
                "offset": offset as u64,
                "data": encoded,
            });
            // The lobby accepts a chunk it already has, so a lost reply is safe
            // to send again.
            let mut waits = UPLOAD_RETRY_WAITS.iter();
            let reply = loop {
                match self.try_command(app, "map_upload", chunk.clone()).await {
                    Ok(reply) => break reply,
                    Err(e) => match waits.next().filter(|_| e.temporary) {
                        Some(wait) => tokio::time::sleep(*wait).await,
                        None => return Err(e.message),
                    },
                }
            };
            chunks_uploaded += 1;
            offset = end;

            let got_available = reply.events.iter().any(|ev| {
                ev.get("kind").and_then(|k| k.as_str()) == Some("map_available")
                    && ev
                        .get("payload")
                        .and_then(|p| p.get("digest"))
                        .and_then(|d| d.as_str())
                        .map(|d| d.eq_ignore_ascii_case(&sha256))
                        .unwrap_or(false)
            });
            if got_available && offset < bytes.len() {
                skipped_by_library = true;
                break;
            }
        }

        Ok(RoomMapUploadResult {
            sha256,
            byte_length,
            chunks_uploaded,
            skipped_by_library,
        })
    }

    pub async fn download_room_map(
        &self,
        vera_bin: Option<&str>,
        sha256: &str,
        file_name: &str,
        on_transfer: impl FnOnce(),
    ) -> Result<RoomMapDownloadResult, String> {
        let sha_lower = sha256.trim().to_ascii_lowercase();
        if sha_lower.len() != 64 || !sha_lower.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid room map SHA-256.".to_string());
        }
        let (base, token) = {
            let guard = self.session.lock().await;
            let Some(sess) = guard.as_ref() else {
                return Err("Not signed in to VERA 20000 Online.".to_string());
            };
            (sess.lobby_url.clone(), sess.token.clone())
        };

        // 1. Check user's existing VERA20k/Maps directory by SHA-256 first.
        let maps_dir = vera_profile_dir(vera_bin).join("Maps");
        if let Ok(entries) = fs::read_dir(&maps_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    if let Ok(bytes) = fs::read(&p) {
                        if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                            return Ok(RoomMapDownloadResult {
                                path: p.to_string_lossy().to_string(),
                                sha256: sha_lower,
                                byte_length: bytes.len() as u64,
                            });
                        }
                    }
                }
            }
        }

        // A renamed or cached local copy needs verification, not a transfer.
        on_transfer();
        // 2. Try library single-GET first if available.
        let mut downloaded_bytes: Option<Vec<u8>> = None;
        if let Ok(r) = self
            .http
            .get(format!("{base}/v1/library/maps/{sha_lower}"))
            .send()
            .await
        {
            if r.status().is_success() {
                if let Ok(bytes) = r.bytes().await {
                    if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                        downloaded_bytes = Some(bytes.to_vec());
                    }
                }
            }
        }

        // 3. Fall back to authenticated room chunked download: `GET /v1/maps/<sha256>?offset=<n>`
        let full_bytes = if let Some(b) = downloaded_bytes {
            b
        } else {
            let mut buf: Vec<u8> = Vec::new();
            let mut offset: u64 = 0;
            for _ in 0..512 {
                let res = self
                    .http
                    .get(format!("{base}/v1/maps/{sha_lower}?offset={offset}"))
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .send()
                    .await
                    .map_err(|e| format!("Room map chunk request failed: {e}"))?;
                let st = res.status();
                let txt = res.text().await.unwrap_or_default();
                if !st.is_success() {
                    return Err(extract_api_error(st, &txt));
                }
                let chunk: Value =
                    serde_json::from_str(&txt).map_err(|e| format!("Invalid chunk JSON: {e}"))?;
                let data_b64 = chunk.get("data").and_then(|v| v.as_str()).unwrap_or("");
                let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(data_b64)
                    .map_err(|e| format!("Invalid room map base64url chunk: {e}"))?;
                offset += decoded.len() as u64;
                buf.extend_from_slice(&decoded);
                if chunk
                    .get("complete")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                    || decoded.is_empty()
                {
                    break;
                }
            }
            if hex::encode(Sha256::digest(&buf)) != sha_lower {
                return Err("Downloaded room map SHA-256 mismatch.".to_string());
            }
            buf
        };

        fs::create_dir_all(&maps_dir).map_err(|e| format!("Failed to create Maps dir: {e}"))?;
        let safe_name = if is_safe_catalog_filename(file_name) {
            file_name.to_string()
        } else {
            format!("room-{}.map", &sha_lower[..8])
        };
        let dest = choose_map_save_path(&maps_dir, &safe_name, &sha_lower, &full_bytes);
        let tmp = dest.with_extension("part");
        fs::write(&tmp, &full_bytes).map_err(|e| format!("Failed to save room map: {e}"))?;
        fs::rename(&tmp, &dest).map_err(|e| format!("Failed to finalize room map: {e}"))?;

        Ok(RoomMapDownloadResult {
            path: dest.to_string_lossy().to_string(),
            sha256: sha_lower,
            byte_length: full_bytes.len() as u64,
        })
    }

    pub(super) async fn ensure_match_map_downloaded(
        &self,
        base: &str,
        token: &str,
        vera_bin: &str,
        ra2_dir: Option<&str>,
        match_id: &str,
        sha256: &str,
    ) -> Result<String, String> {
        let sha_lower = sha256.to_ascii_lowercase();
        let cache_dir = app_data_dir().join("online-cache").join("maps");
        fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
        let cached = cache_dir.join(format!("{sha_lower}.map"));
        if cached.is_file() {
            if let Ok(bytes) = fs::read(&cached) {
                if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                    return Ok(cached.to_string_lossy().to_string());
                }
            }
        }

        // Check user's existing VERA20k/Maps and loose files in ra2_dir by SHA-256 first
        let mut local_dirs = vec![vera_profile_dir(Some(vera_bin)).join("Maps")];
        if let Some(rd) = ra2_dir.filter(|s| !s.trim().is_empty()) {
            local_dirs.push(PathBuf::from(rd));
        }
        for dir in local_dirs {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_file() {
                        continue;
                    }
                    let is_map_ext = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| {
                            e.eq_ignore_ascii_case("map")
                                || e.eq_ignore_ascii_case("yrm")
                                || e.eq_ignore_ascii_case("mpr")
                        });
                    if !is_map_ext {
                        continue;
                    }
                    if let Ok(bytes) = fs::read(&p) {
                        if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                            return Ok(p.to_string_lossy().to_string());
                        }
                    }
                }
            }
        }

        // Try downloading from library first (single GET), else chunked `/v1/maps/<sha256>?offset=&match_id=`
        if let Ok(r) = self
            .http
            .get(format!("{base}/v1/library/maps/{sha_lower}"))
            .send()
            .await
        {
            if r.status().is_success() {
                if let Ok(bytes) = r.bytes().await {
                    if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                        fs::write(&cached, &bytes).map_err(|e| e.to_string())?;
                        return Ok(cached.to_string_lossy().to_string());
                    }
                }
            }
        }

        // Chunked room/watch download (32,768-byte base64url chunks)
        let mut full_bytes: Vec<u8> = Vec::new();
        let mut offset: u64 = 0;
        for _ in 0..512 {
            let res = self
                .http
                .get(format!(
                    "{base}/v1/maps/{sha_lower}?offset={offset}&match_id={match_id}"
                ))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .send()
                .await
                .map_err(|e| format!("Map chunk request failed: {e}"))?;
            let st = res.status();
            let txt = res.text().await.unwrap_or_default();
            if !st.is_success() {
                return Err(extract_api_error(st, &txt));
            }
            let chunk: Value =
                serde_json::from_str(&txt).map_err(|e| format!("Invalid chunk JSON: {e}"))?;
            let data_b64 = chunk
                .get("data")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(data_b64)
                .map_err(|e| format!("Invalid map chunk base64url: {e}"))?;
            offset += decoded.len() as u64;
            full_bytes.extend_from_slice(&decoded);
            if chunk
                .get("complete")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                break;
            }
            if decoded.is_empty() {
                break;
            }
        }

        if hex::encode(Sha256::digest(&full_bytes)) != sha_lower {
            return Err("Watch map SHA-256 verification failed".to_string());
        }
        fs::write(&cached, &full_bytes).map_err(|e| e.to_string())?;
        Ok(cached.to_string_lossy().to_string())
    }
}
