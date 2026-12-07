//! Unauthenticated public HTTPS reads from the configured online lobby
//! (`/v1/stats`, the online map library catalog/downloads, and optional gallery
//! category metadata). Blocking: call from worker threads only.

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use anyhow::{Context, ensure};
use anyhow::Result;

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
    let base = std::env::var("VERA20K_LOBBY_URL").unwrap_or_else(|_| DEFAULT_LOBBY_URL.to_owned());
    // Local e2e test switch only (test/dropship-online): a loopback HTTP lobby.
    let loopback = ["http://127.0.0.1:", "http://localhost:"]
        .iter()
        .any(|prefix| base.starts_with(prefix));
    let rest = base.split_once("://").map_or("", |(_, rest)| rest);
    ensure!(
        (base.starts_with("https://") || loopback)
            && !rest.chars().any(|ch| matches!(ch, '@' | '?' | '#')),
        "the online lobby needs its configured HTTPS service"
    );
    Ok(base)
}

/// The configured lobby's answer to a public read ([`lobby_get`]).
pub struct LobbyAnswer {
    pub status: u16,
    pub etag: Option<String>,
    pub body: Box<dyn std::io::Read>,
}

/// `GET <path>` from the configured lobby, for the reads that need no
/// session (`/v1/stats`, the map library), with `If-None-Match` when
/// `if_none_match` is given. Blocking: worker threads only. Its timeouts are
/// per read, not the session agent's 12 s in all, so a library map still
/// arrives on a slow line.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn lobby_get(path: &str, if_none_match: Option<&str>) -> Result<LobbyAnswer> {
    let url = format!("{}{path}", lobby_base_url()?.trim_end_matches('/'));
    public_get(&url, if_none_match)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn public_get(url: &str, if_none_match: Option<&str>) -> Result<LobbyAnswer> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(std::time::Duration::from_secs(15)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(30)))
        .timeout_per_read(Some(std::time::Duration::from_secs(30)))
        .build()
        .into();
    let mut request = agent.get(url).header("User-Agent", USER_AGENT);
    if let Some(tag) = if_none_match {
        request = request.header("If-None-Match", tag);
    }
    let response = request
        .call()
        .with_context(|| format!("cannot reach {url}"))?;
    Ok(LobbyAnswer {
        status: response.status().as_u16(),
        etag: response
            .headers()
            .get("ETag")
            .and_then(|tag| tag.to_str().ok())
            .map(str::to_owned),
        body: Box::new(response.into_body().into_reader()),
    })
}

/// The browser build starts no worker thread for these reads
/// ([`crate::app::worker::THREADS`]).
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn lobby_get(_path: &str, _if_none_match: Option<&str>) -> Result<LobbyAnswer> {
    anyhow::bail!("the browser build reads the lobby only through its session")
}

/// Optional gallery metadata for the official lobby. A custom lobby owns its
/// own catalog and never contacts the production website for these categories.
pub fn gallery_categories_get() -> Result<Option<LobbyAnswer>> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    if lobby_base_url()?.trim_end_matches('/') == PUBLIC_LOBBY_URL {
        return public_get("https://vera20k.org/maps/categories.json", None).map(Some);
    }
    Ok(None)
}
