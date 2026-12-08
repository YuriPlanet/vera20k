//! Switch-only update channel (Horizon).
//!
//! The desktop updater installs a new release over the running game. A Switch
//! title cannot restart itself, so this path checks the newest release
//! of a repository, offers it in a popup before the main menu is used, and on
//! Update downloads its `.nro` asset into the SD card's `switch/vera20k`
//! folder, verifies its size and SHA-256, replaces the NRO this title runs
//! from, and asks the player to exit and start the game again. It also runs
//! from Vera Options' Check for Updates ([`open_check`]). Nothing is checked
//! or downloaded during a match, so it runs in the frontend only. Only
//! compiled for `target_os = "horizon"`.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use ureq::tls::{RootCerts, TlsConfig};

use crate::app::App;
use crate::app::frontend::state::{FrontendState, ShellMessageBoxPurpose};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::AppState;
use crate::i18n::{tr, tr_fill};
use crate::ui::shell::modal::ShellBox;
use crate::util::time::Instant;

use super::Phase;
use super::notes::ReleaseNotes;

/// The i18n key shown when the update server cannot be reached.
const REASON_NETWORK: &str = "VERA:SwitchUpdateReasonNetwork";
/// The i18n key shown when the SD card refuses the download.
const REASON_STORAGE: &str = "VERA:SwitchUpdateReasonStorage";
/// The i18n key shown when the release itself is incomplete.
const REASON_RELEASE: &str = "VERA:SwitchUpdateReasonRelease";
/// The i18n key shown when the downloaded size disagrees with the release.
const REASON_SIZE: &str = "VERA:SwitchUpdateReasonSize";
/// The i18n key shown when the digest disagrees with the release.
const REASON_HASH: &str = "VERA:SwitchUpdateReasonHash";

/// An update failure stated in the language in use, with the technical error
/// kept as its source: the popup shows the sentence, while the log still
/// prints the cause through `{error:#}`.
#[derive(Debug)]
struct Reason {
    key: &'static str,
    detail: Option<anyhow::Error>,
}

impl Reason {
    fn new(key: &'static str) -> Self {
        Self { key, detail: None }
    }

    fn caused_by(key: &'static str, detail: impl Into<anyhow::Error>) -> Self {
        Self {
            key,
            detail: Some(detail.into()),
        }
    }
}

impl std::fmt::Display for Reason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&tr(self.key))
    }
}

impl std::error::Error for Reason {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.detail
            .as_ref()
            .map(|detail| detail.as_ref() as &(dyn std::error::Error + 'static))
    }
}

/// The sentence a failure popup shows: the first [`Reason`] on the error's
/// chain, else the generic "try again later" line the desktop updater uses.
fn reason_text(error: &anyhow::Error) -> String {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<Reason>())
        .map_or_else(|| tr("VERA:UpdateTryLater"), |reason| tr(reason.key))
}

/// The `owner/repo` whose releases carry the Switch `.nro`. Override it
/// at build time with `VERA20K_SWITCH_UPDATE_REPO`. The asset is chosen by its
/// `.nro` name, preferring one that also names `client` or `switch`.
const REPO: &str = match option_env!("VERA20K_SWITCH_UPDATE_REPO") {
    Some(repo) => repo,
    None => "",
};
/// The release host base URL, supplied at build time only for builds that ship
/// the Switch in-app updater. Empty means the update check reports unavailable.
const BASE: &str = match option_env!("VERA20K_SWITCH_UPDATE_BASE") {
    Some(base) => base,
    None => "",
};

/// The NRO this title runs from, and what an update replaces. `deploy_ftp.py`
/// places the client build here.
const NRO_PATH: &str = "sdmc:/switch/vera20k/vera20k-client.nro";
/// A hard cap on a downloaded NRO.
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const USER_AGENT: &str = "VERA20K-Switch";

/// One release named by the release list.
#[derive(Clone, Debug)]
pub(crate) struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    /// The release page's change list, one change a row.
    pub notes: Vec<String>,
}

/// The offer box's contents: the release to install and its change list,
/// wrapped once for the box's list.
#[derive(Debug)]
pub(crate) struct Offer {
    pub release: Release,
    pub notes: ReleaseNotes,
}

/// A download's progress, shared with its worker.
pub(super) struct Progress {
    pub received: AtomicU64,
    total: AtomicU64,
    pub cancel: AtomicBool,
}

impl Progress {
    fn new(total: u64) -> Self {
        Self {
            received: AtomicU64::new(0),
            total: AtomicU64::new(total),
            cancel: AtomicBool::new(false),
        }
    }
}

fn parse_version(text: &str) -> (u32, u32, u32) {
    let mut parts = text.trim().trim_start_matches('v').split('.');
    let mut part = || parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    (part(), part(), part())
}

/// The running homebrew version, set from `CLIENT_VERSION` by `build.py`
/// (`VERA20K_SWITCH_VERSION`); the GitHub tag is compared against it.
fn current_version() -> String {
    option_env!("VERA20K_SWITCH_VERSION")
        .unwrap_or(env!("CARGO_PKG_VERSION"))
        .to_owned()
}

/// The updater's connections: the Mozilla roots built into this program
/// (`webpki-roots`), since Horizon has no system certificate store. Redirects
/// are followed (`browser_download_url` answers 302 to the asset host).
fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().root_certs(RootCerts::WebPki).build())
        .https_only(true)
        .max_redirects(10)
        .timeout_global(Some(timeout))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .build()
        .into()
}

/// Start the check on a worker; the caller opens the checking box. `asked`
/// tells a clean answer from Options (a notice) from the silent startup check.
pub(super) fn start(asked: bool) -> Result<Phase, &'static str> {
    if cfg!(feature = "horizon-frame-profile") || BASE.is_empty() || REPO.is_empty() {
        return Err("VERA:SwitchUpdateFailed");
    }
    let (sender, result) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("vera-switch-update-check".into())
        .spawn(move || {
            let _ = sender.send(check());
        })
        .map_err(|_| "VERA:SwitchUpdateFailed")?;
    Ok(Phase::SwitchChecking { result, asked })
}

fn get_text(agent: &ureq::Agent, url: &str) -> Result<String> {
    let mut response = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/json")
        .call()
        .map_err(|error| Reason::caused_by(REASON_NETWORK, error))?;
    let mut text = String::new();
    response
        .body_mut()
        .as_reader()
        .read_to_string(&mut text)
        .map_err(|error| Reason::caused_by(REASON_NETWORK, error))?;
    Ok(text)
}

/// The manifest the repository keeps for the Switch build
/// (`switch/latest.json`): the version, the `.nro` to download, its digest
/// and size, and the change list. Read from the repository's raw file, so the
/// check costs no API call.
fn manifest_url() -> String {
    format!("{BASE}/{REPO}/raw/main/switch/latest.json")
}

/// The manifest's release, if the file is there and says a usable one.
fn manifest_release(agent: &ureq::Agent) -> Option<Release> {
    let text = get_text(agent, &manifest_url()).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let version = value
        .get("version")?
        .as_str()?
        .trim_start_matches('v')
        .to_owned();
    let url = value.get("url")?.as_str()?.to_owned();
    let sha256 = value.get("sha256")?.as_str()?.to_ascii_lowercase();
    let size = value.get("size")?.as_u64()?;
    // A download the client cannot verify is not offered.
    if !url.starts_with("https://")
        || sha256.len() != 64
        || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        || !(1..=MAX_BYTES).contains(&size)
    {
        log::warn!(target: "switch::update", "manifest rejected: {version}");
        return None;
    }
    let notes = value
        .get("notes")
        .and_then(|notes| notes.as_array())
        .map(|notes| {
            notes
                .iter()
                .filter_map(|note| note.as_str())
                .map(|note| strip_markdown(note.trim()))
                .filter(|note| !note.is_empty())
                .take(200)
                .collect()
        })
        .unwrap_or_default();
    Some(Release {
        version,
        url,
        sha256,
        size,
        notes,
    })
}

/// The newest release that carries an `.nro`, from the release list.
///
/// `releases/latest` answers with a release the site has already published,
/// and that pointer can still name the previous one after a release is
/// created through the API, so the list is read first: its first entry is the
/// newest release. `releases/latest` stays as the fallback.
fn newest_release(agent: &ureq::Agent) -> Result<serde_json::Value> {
    let list = format!("{BASE}/api/v5/repos/{REPO}/releases?per_page=5&direction=desc");
    if let Ok(text) = get_text(agent, &list)
        && let Ok(serde_json::Value::Array(entries)) =
            serde_json::from_str::<serde_json::Value>(&text)
        && let Some(entry) = entries.into_iter().find(|entry| {
            entry.get("prerelease").and_then(|flag| flag.as_bool()) != Some(true)
                && entry
                    .get("assets")
                    .and_then(|assets| assets.as_array())
                    .is_some_and(|assets| {
                        assets.iter().any(|asset| {
                            asset
                                .get("name")
                                .and_then(|name| name.as_str())
                                .is_some_and(|name| name.to_ascii_lowercase().ends_with(".nro"))
                        })
                    })
        })
    {
        return Ok(entry);
    }
    let api = format!("{BASE}/api/v5/repos/{REPO}/releases/latest");
    let text = get_text(agent, &api)?;
    serde_json::from_str(&text).map_err(|error| Reason::caused_by(REASON_RELEASE, error).into())
}

/// The release page's change list, ready for [`ReleaseNotes`]: one change a
/// row, without the Markdown a release page is written in and GAME.FNT
/// cannot draw. Headings, rules and images carry no change, so they are
/// dropped; bullets, emphasis, code spans and links leave their text.
fn release_notes(body: &str) -> Vec<String> {
    /// Rows beyond this are not read: a release page has dozens, not
    /// thousands, and the box shows eight at a time.
    const MAX_NOTES: usize = 200;
    let mut notes = Vec::new();
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("---") || line.starts_with("![")
        {
            continue;
        }
        let mut text = strip_markdown(line);
        for bullet in ["- ", "* ", "+ ", "\u{2022} "] {
            if let Some(rest) = text.strip_prefix(bullet) {
                text = rest.trim_start().to_owned();
                break;
            }
        }
        // "1. " and "1) " list items.
        let digits = text.chars().take_while(char::is_ascii_digit).count();
        if (1..=3).contains(&digits) {
            let rest = &text[digits..];
            if let Some(rest) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))
                && let Some(rest) = rest.strip_prefix(' ')
            {
                text = rest.trim_start().to_owned();
            }
        }
        if text.is_empty() {
            continue;
        }
        notes.push(text);
        if notes.len() == MAX_NOTES {
            break;
        }
    }
    notes
}

/// A release page's line without its Markdown: `**bold**`, `__bold__` and
/// `code` keep their text, and `[label](url)` keeps its label.
fn strip_markdown(line: &str) -> String {
    let mut text = line.replace("**", "").replace("__", "").replace('`', "");
    while let Some(start) = text.find('[') {
        let Some(close) = text[start..].find("](").map(|at| start + at) else {
            break;
        };
        let Some(end) = text[close..].find(')').map(|at| close + at) else {
            break;
        };
        let label = text[start + 1..close].to_owned();
        text = format!("{}{}{}", &text[..start], label, &text[end + 1..]);
    }
    text.trim().to_owned()
}

/// Read the newest release and, when it is newer than this build, the
/// `.nro` to install and the SHA-256 that verifies it.
fn check() -> Result<Option<Release>> {
    let agent = agent(Duration::from_secs(60));
    // The repository's manifest names the release without the release host's API, whose
    // anonymous quota is small and shared by every player behind one address.
    if let Some(release) = manifest_release(&agent) {
        if parse_version(&release.version) <= parse_version(&current_version()) {
            return Ok(None);
        }
        log::info!(target: "switch::update", "manifest offers {}", release.version);
        return Ok(Some(release));
    }
    let value = newest_release(&agent)?;
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Reason::new(REASON_RELEASE))?
        .to_owned();
    let version = tag.trim_start_matches('v').to_owned();
    if parse_version(&version) <= parse_version(&current_version()) {
        return Ok(None);
    }
    let assets = value
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| Reason::new(REASON_RELEASE))?;

    // The `.nro` asset, preferring one that names `client` or `switch`.
    let mut preferred: Option<&serde_json::Value> = None;
    let mut fallback: Option<&serde_json::Value> = None;
    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".nro") {
            continue;
        }
        fallback.get_or_insert(asset);
        if lower.contains("client") || lower.contains("switch") {
            preferred = Some(asset);
            break;
        }
    }
    let asset = preferred
        .or(fallback)
        .ok_or_else(|| Reason::new(REASON_RELEASE))?;
    let name = asset
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Reason::new(REASON_RELEASE))?;
    let url = asset
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Reason::new(REASON_RELEASE))?
        .to_owned();
    // the release host has no per-asset digest, so the SHA-256 comes from a `<name>.sha256`
    // companion the publisher uploads beside the `.nro`.
    // A release without its companion digest cannot be verified, so it is
    // refused here rather than downloaded unverified.
    let sha256 =
        companion_sha256(&agent, assets, name).ok_or_else(|| Reason::new(REASON_RELEASE))?;

    let size = manifest_size(&agent, assets, &version, &sha256)
        .or_else(|| asset.get("size").and_then(|v| v.as_u64()))
        .unwrap_or(0);

    let notes = release_notes(
        value
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or_default(),
    );

    Ok(Some(Release {
        version,
        url,
        sha256,
        size,
        notes,
    }))
}

/// Optional per-release metadata. The checksum ties the size to the selected NRO,
/// even when a release has multiple NRO assets.
fn manifest_size(
    agent: &ureq::Agent,
    assets: &[serde_json::Value],
    version: &str,
    sha256: &str,
) -> Option<u64> {
    log::debug!(target: "switch::update", "manifest_size: parsing latest.json for {version}");
    let manifest = assets
        .iter()
        .find(|asset| asset.get("name").and_then(|v| v.as_str()) == Some("latest.json"))?;
    let url = manifest.get("browser_download_url")?.as_str()?;
    let text = get_text(agent, url).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let manifest_version = value.get("version")?.as_str()?;
    let manifest_sha256 = value.get("sha256")?.as_str()?;
    let size = value.get("size")?.as_u64()?;
    if manifest_version.trim_start_matches('v') != version
        || !manifest_sha256.eq_ignore_ascii_case(sha256)
        || !(1..=MAX_BYTES).contains(&size)
    {
        return None;
    }
    Some(size)
}

fn companion_sha256(
    agent: &ureq::Agent,
    assets: &[serde_json::Value],
    nro_name: &str,
) -> Option<String> {
    let wanted = format!("{nro_name}.sha256");
    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if !name.eq_ignore_ascii_case(&wanted) {
            continue;
        }
        let url = asset.get("browser_download_url").and_then(|v| v.as_str())?;
        let text = get_text(agent, url).ok()?;
        let token = text.split_whitespace().next()?.to_ascii_lowercase();
        if token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Some(token);
        }
    }
    None
}

/// Download the NRO, verify it, and replace [`NRO_PATH`] with it. Returns the
/// path that now holds the new build. Nothing is left behind on failure or
/// cancellation, and the old NRO is restored if the swap fails.
fn download(release: &Release, progress: Arc<Progress>) -> Result<PathBuf> {
    let target = PathBuf::from(NRO_PATH);
    let dir = target.parent().context("the NRO path has no folder")?;
    std::fs::create_dir_all(dir)
        .map_err(|error| Reason::caused_by(REASON_STORAGE, error))?;
    let partial = dir.join("vera20k-client.nro.part");
    let staging = dir.join("vera20k-client.nro.new");
    let backup = dir.join("vera20k-client.nro.old");
    let _ = std::fs::remove_file(&partial);

    // Full packages can take several minutes on Wi-Fi. Transport reads
    // still time out individually if the connection stops delivering data.
    let agent = agent(Duration::from_secs(15 * 60));
    let mut response = agent
        .get(&release.url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|error| Reason::caused_by(REASON_NETWORK, error))?;
    // the release host may omit the asset size from its release API. The final GET
    // response can still supply it after the download redirects.
    let expected_size = if release.size == 0 {
        response.body().content_length().unwrap_or(0)
    } else {
        release.size
    };
    if expected_size > MAX_BYTES {
        return Err(Reason::new(REASON_SIZE).into());
    }
    progress.total.store(expected_size, Ordering::Relaxed);
    let mut reader = response.body_mut().as_reader();
    let transfer = (|| -> Result<()> {
        let mut file = std::fs::File::create(&partial)
            .map_err(|error| Reason::caused_by(REASON_STORAGE, error))?;
        let mut hasher = ring::digest::Context::new(&ring::digest::SHA256);
        let mut buffer = [0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            if progress.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            let read = reader
                .read(&mut buffer)
                .map_err(|error| Reason::caused_by(REASON_NETWORK, error))?;
            if read == 0 {
                break;
            }
            total += read as u64;
            if total > MAX_BYTES {
                return Err(Reason::new(REASON_SIZE).into());
            }
            file.write_all(&buffer[..read])
                .map_err(|error| Reason::caused_by(REASON_STORAGE, error))?;
            hasher.update(&buffer[..read]);
            progress.received.store(total, Ordering::Relaxed);
        }
        file.flush()
            .map_err(|error| Reason::caused_by(REASON_STORAGE, error))?;
        if expected_size != 0 && total != expected_size {
            return Err(Reason::new(REASON_SIZE).into());
        }
        let digest = hasher.finish();
        let actual: String = digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if actual != release.sha256 {
            return Err(Reason::new(REASON_HASH).into());
        }
        if progress.cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        Ok(())
    })();
    if let Err(error) = transfer {
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }

    // Swap it in. Horizon's fsFsRenameFile refuses an existing target, so the
    // running NRO is moved aside first and put back if the swap fails.
    let _ = std::fs::remove_file(&staging);
    std::fs::rename(&partial, &staging)
        .map_err(|error| Reason::caused_by(REASON_STORAGE, error))?;
    let had_old = target.exists();
    if had_old {
        let _ = std::fs::remove_file(&backup);
        std::fs::rename(&target, &backup)
            .map_err(|error| Reason::caused_by(REASON_STORAGE, error))?;
    }
    if let Err(error) = std::fs::rename(&staging, &target) {
        if had_old {
            let _ = std::fs::rename(&backup, &target);
        }
        let _ = std::fs::remove_file(&staging);
        return Err(Reason::caused_by(REASON_STORAGE, error).into());
    }
    Ok(target)
}

fn close_box(frontend: &mut FrontendState, dialogs: &mut crate::ui::shell::controller::DialogController) {
    if frontend.shell_message_box.is_some() {
        App::close_shell_message_box_from_controller(frontend, dialogs);
    }
}

fn open_checking(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut crate::app::frontend::shell_art::ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    process_assets: &ProcessAssets,
    strings: &crate::app::strings::Strings,
    options_profile: &RetailOptionsProfile,
) {
    let cancel = strings.label("TXT_CANCEL", "Cancel");
    App::open_shell_message_box(
        window,
        renderer,
        shell_art,
        frontend,
        dialogs,
        process_assets,
        options_profile,
        ShellBox::notice(tr("VERA:SwitchUpdateChecking"), cancel),
        ShellMessageBoxPurpose::UpdateCheck,
    );
}

fn open_progress(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut crate::app::frontend::shell_art::ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    process_assets: &ProcessAssets,
    strings: &crate::app::strings::Strings,
    options_profile: &RetailOptionsProfile,
    text: String,
) {
    let cancel = strings.label("TXT_CANCEL", "Cancel");
    App::open_shell_message_box(
        window,
        renderer,
        shell_art,
        frontend,
        dialogs,
        process_assets,
        options_profile,
        ShellBox::notice(text, cancel),
        ShellMessageBoxPurpose::UpdateProgress,
    );
}

fn notice(state: &mut AppState, text: String) {
    App::open_shell_notice(
        &state.platform.window,
        &state.renderer,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.dialogs,
        &state.process_assets,
        &state.strings,
        &state.settings,
        text,
    );
}

/// The offer: a newer release is available. Update downloads it; Later closes.
fn open_offer(state: &mut AppState, release: &Release) {
    let body = tr_fill(
        "VERA:SwitchUpdateAvailable",
        &[
            ("version", &release.version),
            ("current", &current_version()),
        ],
    );
    let update = tr("VERA:Update");
    let later = tr("VERA:Later");
    let notes = ReleaseNotes::new(&state.renderer.bit_font, &release.notes);
    App::open_shell_message_box(
        &state.platform.window,
        &state.renderer,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.dialogs,
        &state.process_assets,
        &state.settings,
        ShellBox::message(body, update, later, String::new()),
        ShellMessageBoxPurpose::SwitchUpdateOffer(Box::new(Offer {
            release: release.clone(),
            notes,
        })),
    );
}

fn open_ready(state: &mut AppState, release: &Release) {
    let body = tr_fill("VERA:SwitchUpdateReady", &[("version", &release.version)]);
    let exit = tr("VERA:SwitchUpdateExit");
    let later = tr("VERA:SwitchUpdateLater");
    App::open_shell_message_box(
        &state.platform.window,
        &state.renderer,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.dialogs,
        &state.process_assets,
        &state.settings,
        ShellBox::message(body, exit, later, String::new()),
        // ExitGame: OK runs the ordinary Exit Game path, Cancel just closes.
        ShellMessageBoxPurpose::ExitGame,
    );
}

fn progress_text(release: &Release, progress: &Progress) -> String {
    let bytes = progress.received.load(Ordering::Relaxed);
    let total = progress.total.load(Ordering::Relaxed);
    let received = bytes as f64 / (1024.0 * 1024.0);
    if total == 0 {
        return tr_fill(
            "VERA:SwitchUpdateDownloadingUnknown",
            &[
                ("version", &release.version),
                ("received", &format!("{received:.1}")),
            ],
        );
    }
    let size = total as f64 / (1024.0 * 1024.0);
    let percent = bytes.min(total) * 100 / total;
    tr_fill(
        "VERA:SwitchUpdateDownloading",
        &[
            ("version", &release.version),
            ("received", &format!("{received:.1}")),
            ("size", &format!("{size:.1}")),
            ("percent", &percent.to_string()),
        ],
    )
}

/// Vera Options' Check for Updates on the Switch: open the box and start the
/// check on a worker.
pub(super) fn open_check(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut crate::app::frontend::shell_art::ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    process_assets: &ProcessAssets,
    strings: &crate::app::strings::Strings,
    options_profile: &RetailOptionsProfile,
) {
    App::destroy_current_shell_dialog(frontend, dialogs);
    match start(true) {
        Ok(phase) => {
            frontend.updater.phase = phase;
            open_checking(
                window,
                renderer,
                shell_art,
                frontend,
                dialogs,
                process_assets,
                strings,
                options_profile,
            );
        }
        Err(reason) => {
            frontend.updater.phase = Phase::Finished;
            App::open_shell_notice(
                window,
                renderer,
                shell_art,
                frontend,
                dialogs,
                process_assets,
                strings,
                options_profile,
                tr_fill("VERA:SwitchUpdateFailed", &[("reason", &tr(reason))]),
            );
        }
    }
}

/// A newer release, waiting for the idle main menu before it asks.
pub(super) fn advance_found(state: &mut AppState, release: Release) -> Option<Instant> {
    let at_rest = crate::app::state::main_menu_at_rest(
        &state.platform,
        &state.renderer,
        &state.shell_art,
        &state.frontend,
        &state.movie_player,
        &state.movies,
        &state.match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
        &state.settings,
        &state.saved_games,
        &state.startup,
        &state.exit,
    ) || crate::app::state::main_menu_not_shown(&state.frontend);
    if at_rest {
        open_offer(state, &release);
        state.frontend.updater.phase = Phase::Finished;
        None
    } else {
        state.frontend.updater.phase = Phase::SwitchFound { release };
        Some(Instant::now() + super::POLL_INTERVAL)
    }
}

/// The offer's answer: 0 Update downloads; anything else (Later/Esc) closes.
pub(crate) fn answer_offer(state: &mut AppState, offer: Offer, answer: usize) {
    if answer == 0 {
        begin_download(state, offer.release);
    }
}

fn begin_download(state: &mut AppState, release: Release) {
    close_box(&mut state.frontend, &mut state.dialogs);
    let progress = Arc::new(Progress::new(release.size));
    let text = progress_text(&release, &progress);
    open_progress(
        &state.platform.window,
        &state.renderer,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.dialogs,
        &state.process_assets,
        &state.strings,
        &state.settings,
        text,
    );
    let (sender, done) = std::sync::mpsc::channel();
    let worker_release = release.clone();
    let worker_progress = Arc::clone(&progress);
    if std::thread::Builder::new()
        .name("vera-switch-update-download".into())
        .spawn(move || {
            let _ = sender.send(download(&worker_release, worker_progress));
        })
        .is_err()
    {
        close_box(&mut state.frontend, &mut state.dialogs);
        state.frontend.updater.phase = Phase::Finished;
        let reason = tr("VERA:UpdateTryLater");
        notice(
            state,
            tr_fill("VERA:SwitchUpdateFailed", &[("reason", &reason)]),
        );
        return;
    }
    state.frontend.updater.phase = Phase::SwitchDownloading {
        release,
        progress,
        result: done,
    };
}

pub(super) fn advance_checking(
    state: &mut AppState,
    result: Receiver<anyhow::Result<Option<Release>>>,
    asked: bool,
) -> Option<Instant> {
    match result.try_recv() {
        Ok(Ok(Some(release))) => {
            close_box(&mut state.frontend, &mut state.dialogs);
            // Ask at the idle main menu, whether the startup check or Options
            // found it.
            state.frontend.updater.phase = Phase::SwitchFound { release };
            Some(Instant::now() + super::POLL_INTERVAL)
        }
        Ok(Ok(None)) => {
            state.frontend.updater.phase = Phase::Finished;
            if asked {
                close_box(&mut state.frontend, &mut state.dialogs);
                let text = tr_fill(
                    "VERA:SwitchUpdateUpToDate",
                    &[("version", &current_version())],
                );
                notice(state, text);
            }
            None
        }
        Ok(Err(error)) => {
            log::warn!("Switch updater: check failed: {error:#}");
            state.frontend.updater.phase = Phase::Finished;
            if asked {
                close_box(&mut state.frontend, &mut state.dialogs);
                let reason = reason_text(&error);
                let text = tr_fill("VERA:SwitchUpdateFailed", &[("reason", &reason)]);
                notice(state, text);
            }
            None
        }
        Err(TryRecvError::Empty) => {
            state.frontend.updater.phase = Phase::SwitchChecking { result, asked };
            Some(Instant::now() + super::POLL_INTERVAL)
        }
        Err(TryRecvError::Disconnected) => {
            state.frontend.updater.phase = Phase::Finished;
            None
        }
    }
}

pub(super) fn advance_downloading(
    state: &mut AppState,
    release: Release,
    progress: Arc<Progress>,
    result: Receiver<anyhow::Result<PathBuf>>,
) -> Option<Instant> {
    match result.try_recv() {
        Ok(Ok(path)) => {
            close_box(&mut state.frontend, &mut state.dialogs);
            state.frontend.updater.phase = Phase::Finished;
            log::info!(
                "Switch updater: installed {} at {}",
                release.version,
                path.display()
            );
            open_ready(state, &release);
            None
        }
        Ok(Err(error)) => {
            log::warn!("Switch updater: download failed: {error:#}");
            close_box(&mut state.frontend, &mut state.dialogs);
            state.frontend.updater.phase = Phase::Finished;
            // Cancelling the progress box stops the transfer; that answer is
            // not an update failure and gets no notice.
            if !progress.cancel.load(Ordering::Relaxed) {
                let reason = reason_text(&error);
                let text = tr_fill("VERA:SwitchUpdateFailed", &[("reason", &reason)]);
                notice(state, text);
            }
            None
        }
        Err(TryRecvError::Empty) => {
            if let Some(message_box) = state.frontend.shell_message_box.as_mut()
                && matches!(
                    message_box.purpose,
                    ShellMessageBoxPurpose::UpdateProgress
                )
            {
                message_box.shell_box.body = progress_text(&release, &progress);
            }
            state.frontend.updater.phase = Phase::SwitchDownloading {
                release,
                progress,
                result,
            };
            Some(Instant::now() + super::POLL_INTERVAL)
        }
        Err(TryRecvError::Disconnected) => {
            state.frontend.updater.phase = Phase::Finished;
            None
        }
    }
}

/// The checking box's button: stop waiting for the check.
pub(super) fn cancel_check(frontend: &mut FrontendState) {
    frontend.updater.phase = Phase::Finished;
}

pub(super) fn cancel_download(frontend: &mut FrontendState) {
    if let Phase::SwitchDownloading { progress, .. } = &frontend.updater.phase {
        progress.cancel.store(true, Ordering::Relaxed);
    }
}
