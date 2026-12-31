//! Unauthenticated public HTTPS reads from the configured online lobby
//! (`/v1/stats`, the online map library's and the mod library's catalogs and
//! downloads, and optional gallery category metadata). Blocking: call from
//! worker threads only.

use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Context, Result, bail, ensure};

// The deployment sets this at build time; a runtime override supports staging.
pub const PUBLIC_LOBBY_URL: &str = "https://lobby.vera20k.org";
pub const DEFAULT_LOBBY_URL: &str = match option_env!("VERA20K_LOBBY_URL") {
    Some(value) => value,
    None => PUBLIC_LOBBY_URL,
};
pub const CLIENT_VERSION: &str = env!("VERA20K_VERSION");
pub const USER_AGENT: &str =
    concat!("VERA20k/", env!("VERA20K_VERSION"), " multiplayer-client");
pub const PROBE_USER_AGENT: &str = concat!("VERA20k/", env!("VERA20K_VERSION"), " probe");

/// The configured lobby's HTTPS origin: the build's, or `VERA20K_LOBBY_URL`
/// for staging.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn lobby_base_url() -> Result<String> {
    configured_lobby(false)
}

/// [`lobby_base_url`]. The public reads (`public`) may also reach a lobby on
/// this computer without HTTPS, for trying one out.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn configured_lobby(public: bool) -> Result<String> {
    let base = std::env::var("VERA20K_LOBBY_URL").unwrap_or_else(|_| DEFAULT_LOBBY_URL.to_owned());
    ensure!(
        is_lobby(&base, public),
        "the online lobby needs its configured HTTPS service"
    );
    Ok(base)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn is_lobby(url: &str, public: bool) -> bool {
    (url.starts_with("https://") || public && is_local(url)) && !url.contains(['@', '?', '#'])
}

/// Plain HTTP to this computer.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn is_local(url: &str) -> bool {
    ["http://127.0.0.1:", "http://localhost:"]
        .iter()
        .any(|origin| url.starts_with(origin))
}

/// The configured lobby's answer to a public read ([`lobby_get`]).
pub struct LobbyAnswer {
    pub status: u16,
    pub etag: Option<String>,
    /// The byte of the file that the body of a partial answer starts at.
    pub from: Option<u64>,
    pub body: Box<dyn Read>,
}

/// `GET <path>` from the configured lobby, for the reads that need no
/// session (`/v1/stats`, the map library), with `If-None-Match` when
/// `if_none_match` is given. Blocking: worker threads only. Its timeouts are
/// per read, not the session agent's 12 s in all, so a library map still
/// arrives on a slow line.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn lobby_get(path: &str, if_none_match: Option<&str>) -> Result<LobbyAnswer> {
    let tag = if_none_match.map(|tag| ("If-None-Match", tag));
    public_get(&lobby_url(path)?, tag)
}

/// [`lobby_get`] for a file whose first `from` bytes are already here. A
/// server that cannot start there sends the whole file.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn lobby_get_from(path: &str, from: u64) -> Result<LobbyAnswer> {
    let range = format!("bytes={from}-");
    let range = (from > 0).then_some(("Range", range.as_str()));
    public_get(&lobby_url(path)?, range)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn lobby_url(path: &str) -> Result<String> {
    let lobby = configured_lobby(true)?;
    Ok(format!("{}{path}", lobby.trim_end_matches('/')))
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn public_get(url: &str, header: Option<(&str, &str)>) -> Result<LobbyAnswer> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(!is_local(url))
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(std::time::Duration::from_secs(15)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(30)))
        .timeout_per_read(Some(std::time::Duration::from_secs(30)))
        .build()
        .into();
    let mut request = agent.get(url).header("User-Agent", USER_AGENT);
    if let Some((name, value)) = header {
        request = request.header(name, value);
    }
    let response = request
        .call()
        .with_context(|| format!("cannot reach {url}"))?;
    let text = |name: &str| response.headers().get(name)?.to_str().ok();
    Ok(LobbyAnswer {
        status: response.status().as_u16(),
        etag: text("ETag").map(str::to_owned),
        from: text("Content-Range").and_then(range_start),
        body: Box::new(response.into_body().into_reader()),
    })
}

/// Where a `Content-Range: bytes <start>-<end>/<length>` starts.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn range_start(range: &str) -> Option<u64> {
    let (start, _) = range.strip_prefix("bytes ")?.split_once('-')?;
    start.parse().ok()
}

/// The browser build starts no worker thread for these reads
/// ([`crate::app::worker::THREADS`]).
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn lobby_get(_path: &str, _if_none_match: Option<&str>) -> Result<LobbyAnswer> {
    bail!("the browser build reads the lobby only through its session")
}

/// A library's catalog, and the copy of the last one that is kept in the
/// settings folder with its ETag, so an unchanged one is not sent again.
pub struct Catalog {
    pub path: &'static str,
    pub file: &'static str,
    pub tag_file: &'static str,
    pub max_bytes: u64,
}

impl Catalog {
    /// The catalog's bytes, revalidated against the copy in `cache`.
    pub fn read(&self, cache: &Path) -> Result<Vec<u8>> {
        let cached_tag = std::fs::read_to_string(cache.join(self.tag_file)).ok();
        let cached = std::fs::read(cache.join(self.file)).ok();
        let tag = cached_tag.as_deref().filter(|_| cached.is_some());
        let answer = lobby_get(self.path, tag.map(str::trim))?;
        match answer.status {
            304 => cached.context("the cached catalog is gone"),
            200 => {
                let body = read_limited(answer.body, self.max_bytes, None)?;
                if let Some(tag) = answer.etag {
                    // A failed write only costs the next run a full read.
                    let _ = std::fs::create_dir_all(cache)
                        .and_then(|()| std::fs::write(cache.join(self.file), &body))
                        .and_then(|()| std::fs::write(cache.join(self.tag_file), tag));
                }
                Ok(body)
            }
            status => bail!("{} answered {status}", self.path),
        }
    }

    /// Drop a kept copy that turned out to be unreadable.
    pub fn forget(&self, cache: &Path) {
        let _ = std::fs::remove_file(cache.join(self.tag_file));
        let _ = std::fs::remove_file(cache.join(self.file));
    }
}

/// Reads at most `limit` bytes; a `download` can be cancelled and counts what
/// has arrived.
pub fn read_limited(
    mut source: impl Read,
    limit: u64,
    download: Option<(&AtomicBool, &AtomicUsize)>,
) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        if download.is_some_and(|(cancel, _)| cancel.load(Ordering::Relaxed)) {
            bail!("the download was cancelled");
        }
        let count = source.read(&mut buffer)?;
        if count == 0 {
            return Ok(bytes);
        }
        bytes.extend_from_slice(&buffer[..count]);
        ensure!(bytes.len() as u64 <= limit, "the answer is too large");
        if let Some((_, received)) = download {
            received.store(bytes.len(), Ordering::Relaxed);
        }
    }
}

/// Optional gallery metadata for the official lobby. A custom lobby owns its
/// own catalog and never contacts the production website for these categories.
pub fn gallery_categories_get() -> Result<Option<LobbyAnswer>> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    if configured_lobby(true)?.trim_end_matches('/') == PUBLIC_LOBBY_URL {
        return public_get("https://vera20k.org/maps/categories.json", None).map(Some);
    }
    Ok(None)
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn a_download_counts_what_has_arrived() {
        let cancel = AtomicBool::new(false);
        let received = AtomicUsize::new(0);
        let body = vec![7; 70_000];
        let read = read_limited(&body[..], 70_000, Some((&cancel, &received))).unwrap();
        assert_eq!(read.len(), 70_000);
        assert_eq!(received.load(Ordering::Relaxed), 70_000);
    }

    #[test]
    fn only_the_public_reads_may_use_a_lobby_on_this_computer_without_https() {
        for (url, session, public) in [
            ("https://lobby.example.org", true, true),
            ("http://127.0.0.1:8799", false, true),
            ("http://localhost:8799/", false, true),
            ("http://lobby.example.org:80", false, false),
            ("http://127.0.0.1.example.org:80", false, false),
            ("http://127.0.0.1:80@example.org", false, false),
            ("https://lobby.example.org@example.org", false, false),
        ] {
            assert_eq!(is_lobby(url, false), session, "{url}");
            assert_eq!(is_lobby(url, true), public, "{url}");
        }
    }

    #[test]
    fn a_partial_answer_says_where_it_starts() {
        assert_eq!(range_start("bytes 70000-99999/100000"), Some(70_000));
        assert_eq!(range_start("bytes */100000"), None);
        assert_eq!(range_start("items 1-2/3"), None);
    }
}
