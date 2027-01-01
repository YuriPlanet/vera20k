//! Authored campaign room choices, verified against the installed series.
//! The accepted room is shared above the simulation; loading consumes its
//! authored launch and a local proof of the exact bytes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::app::frontend::online_owners::MultiplayerSetupOwner;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::lan_service::LanService;
use crate::app::match_bootstrap::PreparedCampaignStart;
pub use crate::app::match_protocol::campaign_room::{
    CampaignRoom, PlayingSource, stage_player_limit,
};
use crate::app::match_runtime::session::{CampaignResume, MatchSession, SessionMode};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolVisit;
use crate::app::strings::Strings;
use crate::map::campaign_manifest::{CampaignManifest, CampaignStage};
use crate::map::houses::HouseRoster;
use crate::map::source::{LoadedMapIni, LoadedMapSource, is_logical_name};
use crate::sim::campaign_carry_over::StageCarryOver;
use crate::ui::campaign_shell::CampaignSide;
use crate::ui::shell::controller::DialogController;
use crate::ui::skirmish_shell::map_browser::{Campaigns, MissionPick};
use crate::util::config::GameConfig;
use crate::util::file_system;

mod briefing;
mod installed;
use briefing::MissionKeys;
pub use briefing::{RoomBriefing, room_briefing};

const CAMPAIGNS: &str = "campaigns";
const MANIFEST: &str = "campaign.ini";

pub(super) struct CampaignSeries {
    id: String,
    manifest: CampaignManifest,
    installed_label: Option<String>,
    mission_keys: Vec<MissionKeys>,
}

impl CampaignSeries {
    fn title(&self, strings: &Strings, locale: &str) -> String {
        match self.installed_label.as_deref() {
            Some(key) if !key.is_empty() => {
                return strings
                    .table()
                    .and_then(|csf| csf.get(key))
                    .filter(|text| !text.is_empty())
                    .unwrap_or(key)
                    .to_owned();
            }
            None => return self.manifest.title(locale).to_owned(),
            _ => {}
        }
        self.manifest
            .stages
            .first()
            .map_or_else(|| self.id.clone(), |s| s.map.clone())
    }

    fn mission_title(&self, index: usize, strings: &Strings, locale: &str) -> String {
        if let Some(keys) = self
            .mission_keys
            .get(index)
            .filter(|keys| !keys.title.is_empty())
            && let Some(csf) = strings.table()
        {
            let key = &keys.title;
            // The short title after the campaign/number in a save name fits
            // the room's narrow caption. Other translations keep their UI name.
            let save_key = format!("{key}Sav");
            if let Some((_, title)) = csf.get(&save_key).and_then(|s| s.split_once(" - "))
                && !title.is_empty()
            {
                return title.to_owned();
            }
            if let Some(title) = csf.get(key).filter(|name| !name.is_empty()) {
                return title.to_owned();
            }
        }
        self.manifest.stages[index].title(locale).to_owned()
    }
}

/// An installed campaign uses its menu emblem. Authored missions without
/// one never borrow a previous map's picture.
pub fn emblem(process: &ProcessAssets, series: &str) -> Option<CampaignSide> {
    let registry = process.campaigns()?.get(installed::index(series)?)?;
    CampaignSide::ALL
        .into_iter()
        .find(|side| registry.id().eq_ignore_ascii_case(side.campaign_name()))
}

/// Build the online host's local picker from the same catalog used to
/// validate room selections. Merely browsing never publishes an option.
pub(super) fn chooser(
    entries: &[CampaignSeries],
    room: Option<&CampaignRoom>,
    strings: &Strings,
    process: &ProcessAssets,
) -> Campaigns {
    let locale = crate::i18n::selected_language();
    let mut list = Campaigns::new(room.map(|room| MissionPick {
        series: room.series().to_owned(),
        stage: room.stage().to_owned(),
    }));
    for entry in entries {
        list.add_series(
            &entry.id,
            entry.title(strings, &locale),
            emblem(process, &entry.id),
            entry
                .manifest
                .stages
                .iter()
                .enumerate()
                .map(|(index, stage)| {
                    (
                        stage.id.clone(),
                        entry.mission_title(index, strings, &locale),
                    )
                }),
        );
    }
    list
}

pub(super) fn online_labels(
    entries: &[CampaignSeries],
    room: &CampaignRoom,
    strings: &Strings,
) -> (String, String) {
    let locale = crate::i18n::selected_language();
    if let Some(entry) = selected_series(entries, room)
        && let Some(index) = entry.manifest.stage_index(room.stage())
    {
        let mut title = entry.title(strings, &locale);
        if entry.installed_label.is_some()
            && let Some(end) = title.find(" - ")
        {
            title.truncate(end);
        }
        (title, entry.mission_title(index, strings, &locale))
    } else {
        (room.series().to_owned(), room.stage().to_owned())
    }
}

fn campaign_roots(game_config: Option<&GameConfig>) -> Vec<PathBuf> {
    game_config.map_or_else(Vec::new, |config| {
        crate::map::source::game_folders(&config.paths.ra2_dir)
            .into_iter()
            .rev()
            .map(|root| root.join(CAMPAIGNS))
            .collect()
    })
}

pub(super) fn discover(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
) -> Vec<CampaignSeries> {
    let mut series = Vec::new();
    let mut seen = BTreeSet::new();
    for root in campaign_roots(game_config) {
        let Ok(entries) = file_system::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(id) = entry.file_name().into_string() else {
                continue;
            };
            let series_path = entry.path();
            if !is_logical_name(&id)
                || !file_system::is_file(series_path.join(MANIFEST))
                || !seen.insert(id.to_ascii_lowercase())
            {
                continue;
            }
            let result = confined_manifest(&root, &series_path)
                .and_then(|path| Ok(CampaignManifest::load(path)?));
            match result {
                Ok(manifest) => series.push(CampaignSeries {
                    id,
                    manifest,
                    installed_label: None,
                    mission_keys: Vec::new(),
                }),
                Err(error) => log::debug!("Campaign series {id} is unavailable: {error:#}"),
            }
        }
    }
    let locale = crate::i18n::selected_language();
    series.sort_by_cached_key(|entry| {
        (
            entry.manifest.title(&locale).to_lowercase(),
            entry.id.clone(),
        )
    });
    series.extend(installed::series(process_assets));
    series
}

fn confined_manifest(root: &Path, series: &Path) -> Result<PathBuf> {
    let root = file_system::canonicalize(root)?;
    let series = file_system::canonicalize(series)?;
    ensure!(
        series != root && series.starts_with(&root),
        "campaign series escaped its library"
    );
    let path = file_system::canonicalize(series.join(MANIFEST))?;
    ensure!(
        path.starts_with(&series),
        "campaign manifest escaped its series"
    );
    Ok(path)
}

fn find_manifest(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    id: &str,
) -> Result<(Option<PathBuf>, CampaignManifest)> {
    ensure!(is_logical_name(id), "invalid campaign series");
    if let Some(index) = installed::index(id) {
        return Ok((None, installed::manifest(process_assets, index)?));
    }
    for root in campaign_roots(game_config) {
        let Ok(entries) = file_system::read_dir(&root) else {
            continue;
        };
        let mut matches = entries.flatten().filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(id))
                && file_system::is_file(entry.path().join(MANIFEST))
        });
        if let Some(entry) = matches.next() {
            ensure!(matches.next().is_none(), "ambiguous campaign series {id}");
            let path = confined_manifest(&root, &entry.path())?;
            let manifest = CampaignManifest::load(&path)?;
            return Ok((Some(path), manifest));
        }
    }
    anyhow::bail!("campaign series {id} is unavailable")
}

fn checked_manifest(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    room: &CampaignRoom,
) -> Result<(Option<PathBuf>, CampaignManifest)> {
    room.validate()?;
    let (path, manifest) = find_manifest(game_config, process_assets, room.series())?;
    ensure!(
        manifest.digest == room.manifest_sha256(),
        "campaign manifest differs from the host"
    );
    Ok((path, manifest))
}

pub fn load_manifest(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    room: &CampaignRoom,
) -> Result<CampaignManifest> {
    checked_manifest(game_config, process_assets, room).map(|(_, manifest)| manifest)
}

struct CampaignMap {
    name: String,
    loaded: LoadedMapIni,
    roster: HouseRoster,
    effective_digest: String,
}

fn stage_map(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    manifest_path: Option<&Path>,
    stage: &CampaignStage,
) -> Result<CampaignMap> {
    let name = Path::new(&stage.map)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| is_logical_name(name))
        .context("campaign map has no logical name")?;
    let config = game_config.context("campaign has no game configuration")?;
    let assets = process_assets
        .manager()
        .context("campaign has no game assets")?;
    let load = |name| crate::map::source::load_network_map_ini(&config.paths.ra2_dir, name, assets);
    let loaded = if let Some(path) = manifest_path {
        let series = path
            .parent()
            .context("campaign manifest has no series directory")?;
        let map = file_system::canonicalize(series.join(&stage.map))?;
        ensure!(map.starts_with(series), "campaign map escaped its series");
        let loaded = load(map.to_str().context("campaign map path is not UTF-8")?)?;
        ensure!(
            matches!(&loaded.source, LoadedMapSource::Loose { path, .. } if path == &map),
            "campaign map resolved to another file"
        );
        loaded
    } else {
        load(&stage.map)?
    };
    crate::map::source::validate_network_map_content(&loaded.ini, false)?;
    let roster = crate::map::houses::parse_house_roster(&loaded.ini, &[], None);
    stage.validate_house_names(roster.houses.iter().map(|house| house.name.as_str()))?;
    let effective_digest =
        crate::map::source::effective_network_map_digest(&loaded.ini, false, false);
    let (_, digest) = loaded
        .source
        .physical_identity()
        .context("campaign map has no digest")?;
    ensure!(
        stage
            .map_sha256
            .as_deref()
            .is_none_or(|expected| expected == digest),
        "campaign map differs from the manifest"
    );
    Ok(CampaignMap {
        name: name.to_owned(),
        loaded,
        roster,
        effective_digest,
    })
}

fn verified_map(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    room: &CampaignRoom,
) -> Result<(CampaignManifest, usize, CampaignMap)> {
    let (path, manifest) = checked_manifest(game_config, process_assets, room)?;
    let index = manifest
        .stage_index(room.stage())
        .context("unknown campaign stage")?;
    let stage = &manifest.stages[index];
    ensure!(
        room.player_limit() == stage_player_limit(stage),
        "campaign room player limit differs from its stage"
    );
    let map = stage_map(game_config, process_assets, path.as_deref(), stage)?;
    ensure!(
        map.loaded
            .source
            .physical_identity()
            .is_some_and(|(_, digest)| digest == room.map_sha256()),
        "campaign map differs from the host"
    );
    ensure!(
        map.effective_digest == room.effective_map_digest(),
        "campaign map includes differ from the host"
    );
    Ok((manifest, index, map))
}

pub fn verify_current(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    room: &CampaignRoom,
) -> Result<()> {
    verified_map(game_config, process_assets, room).map(|_| ())
}

pub fn prepare_current(
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &ProcessAssets,
    room: &CampaignRoom,
) -> Result<PreparedCampaignStart> {
    let (manifest, index, map) = verified_map(game_config, process_assets, room)?;
    let file = &manifest.stages[index].map;
    let map_name = if installed::index(room.series()).is_some() {
        file.clone()
    } else {
        format!("{CAMPAIGNS}/{}/{file}", room.series())
    };
    let launch = session
        .network_setup()
        .context("campaign requires a network setup")?;
    let authored = room.compile(
        session.campaign_launch_humans(),
        &manifest.stages[index],
        index,
    )?;
    let primary_houses = authored.primary_house_names(&map.roster, &map.loaded.ini)?;
    let local_source = if session.local_connection_watches() {
        None
    } else {
        Some(
            room.source(&launch.local_player().name)
                .context("local campaign role not admitted")?,
        )
    };
    Ok(PreparedCampaignStart {
        authored,
        primary_houses,
        map_name,
        map_source: map.loaded.source,
        map_effective_digest: room.effective_map_digest().to_owned(),
        local_source,
        game_speed: launch.options.game_speed,
    })
}

pub fn prepared_start(
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &ProcessAssets,
) -> Result<Option<PreparedCampaignStart>> {
    session
        .campaign_room()
        .map(|room| prepare_current(game_config, session, process_assets, room))
        .transpose()
}

fn selected_room(
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &ProcessAssets,
    series: &str,
    id: &str,
    previous: Option<&CampaignRoom>,
    carry_over: StageCarryOver,
) -> Result<CampaignRoom> {
    let (path, manifest) = find_manifest(game_config, process_assets, series)?;
    if let Some(previous) = previous {
        ensure!(
            previous.manifest_sha256() == manifest.digest,
            "campaign manifest changed"
        );
    }
    let stage = manifest.stage(id).context("unknown campaign stage")?;
    let map = stage_map(game_config, process_assets, path.as_deref(), stage)?;
    let (_, map_sha256) = map
        .loaded
        .source
        .physical_identity()
        .context("campaign map has no digest")?;
    let (playing_sources, difficulty, attempt) = if let Some(previous) = previous {
        (
            previous.playing_sources().to_vec(),
            previous.difficulty(),
            previous
                .attempt
                .checked_add(1)
                .context("campaign attempt exhausted")?,
        )
    } else {
        (Vec::new(), 1, 1)
    };
    let room = CampaignRoom::new(
        series.to_owned(),
        stage.id.clone(),
        manifest.digest.clone(),
        map_sha256.to_owned(),
        map.effective_digest,
        attempt,
        stage_player_limit(stage),
        difficulty,
        playing_sources,
        carry_over,
    )
    .with_roster(session.campaign_launch_humans(), stage);
    room.validate()?;
    if session.campaign_result().is_some() {
        room.validate_stage_count(stage)?;
    }
    Ok(room)
}

pub fn prepare_stage(
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &ProcessAssets,
    id: &str,
    carry_over: StageCarryOver,
) -> Result<CampaignRoom> {
    let previous = session.campaign_room().context("no active campaign room")?;
    selected_room(
        game_config,
        session,
        process_assets,
        previous.series(),
        id,
        Some(previous),
        carry_over,
    )
}

/// Publication rebinds names against the current admitted participants after
/// joins or leaves. Source IDs are assigned from this canonical projection.
pub fn publication(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    session: &MatchSession,
) -> Result<Option<CampaignRoom>> {
    let Some(room) = session.campaign_room() else {
        return Ok(None);
    };
    let manifest = load_manifest(game_config, process_assets, room)?;
    let stage = manifest
        .stage(room.stage())
        .context("unknown campaign stage")?;
    let room = room
        .clone()
        .with_roster(session.campaign_launch_humans(), stage);
    room.validate()?;
    Ok(Some(room))
}

pub fn report_local_files(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    verified: bool,
) -> Result<()> {
    let local = session
        .network_setup()
        .context("campaign has no network setup")?
        .local_player_index;
    let status = u8::from(verified);
    session.set_network_map_status(local, status)?;
    if let Some(protocol) = protocol.as_mut() {
        protocol.accept_eligible = verified;
        if !session.host() && !protocol.external {
            protocol.report_map_status(status);
        }
    }
    if !verified {
        super::chat_notice(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            "VERA:CampaignRoomUnavailable",
            &[],
        );
    }
    Ok(())
}

pub fn online_map_metadata(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    room: &CampaignRoom,
) -> Result<(
    String,
    crate::app::match_runtime::session::NetworkMapMetadata,
)> {
    let (manifest, index, map) = verified_map(game_config, process_assets, room)?;
    let stage = &manifest.stages[index];
    let (bytes, _) = map
        .loaded
        .source
        .physical_identity()
        .context("campaign has no physical map")?;
    let capacity = stage_player_limit(stage);
    Ok((
        map.name,
        crate::app::match_runtime::session::NetworkMapMetadata {
            display_name: stage.title(&crate::i18n::selected_language()).to_owned(),
            player_capacity: i32::from(capacity),
            official: false,
            byte_length: i32::try_from(bytes)?,
            digest: String::new(),
            source_sha256: room.map_sha256().to_owned(),
            effective_digest: room.effective_map_digest().to_owned(),
        },
    ))
}

fn speed_and_options(session: &MatchSession) -> Result<i32> {
    session
        .network_setup()
        .map(|launch| launch.options.game_speed)
        .context("campaign has no setup")
}

fn committed_room(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    room: Option<CampaignRoom>,
) -> Result<()> {
    let speed = speed_and_options(session)?;
    let campaign = room.is_some();
    session.accept_campaign_room(room, speed)?;
    super::invalidate_network_agreement(protocol, session)?;
    if campaign {
        report_local_files(
            renderer,
            route,
            multiplayer_setup,
            protocol,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            true,
        )?;
    }
    super::actions::queue(protocol, super::NetworkSetupRequest::PublishOptions);
    Ok(())
}

pub(super) fn set_difficulty(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    difficulty: i32,
) -> Result<()> {
    let mut room = session
        .campaign_room()
        .context("no selected campaign")?
        .clone();
    if room.set_difficulty(difficulty) {
        committed_room(
            renderer,
            route,
            multiplayer_setup,
            protocol,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            Some(room),
        )?;
    }
    Ok(())
}

/// The room its host gets back opens on `room`'s mission, with its difficulty
/// and carry-over. The host starts it.
pub fn reopen_on(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    process_assets: &ProcessAssets,
    strings: &Strings,
    room: CampaignRoom,
) -> Result<()> {
    verify_current(game_config, process_assets, &room)?;
    committed_room(
        renderer,
        route,
        multiplayer_setup,
        protocol,
        wol,
        dialogs,
        shell_layout,
        session,
        session_mode,
        strings,
        Some(room),
    )
}

/// As [`reopen_on`] for a room the lobby gave back, which starts a mission
/// its players voted for by itself while they are the same.
pub fn resume_in_wol_room<'a>(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    process_assets: &ProcessAssets,
    strings: &Strings,
    resume: CampaignResume,
    reopened_players: impl ExactSizeIterator<Item = &'a str> + Clone,
) -> Result<()> {
    let auto_start = starts_itself(&resume, session, reopened_players);
    reopen_on(
        game_config,
        renderer,
        route,
        multiplayer_setup,
        protocol,
        wol,
        dialogs,
        shell_layout,
        session,
        session_mode,
        process_assets,
        strings,
        resume.room,
    )?;
    if auto_start {
        super::actions::request_campaign_start(
            game_config,
            renderer,
            shell_art,
            route,
            multiplayer_setup,
            protocol,
            wol,
            dialogs,
            shell_layout,
            lan_service,
            session,
            session_mode,
            process_assets,
            strings,
            false,
        )?;
    }
    Ok(())
}

/// Whether a reopened room starts its mission without its host: only one the
/// players voted for, and only while they are all back and nobody else is.
fn starts_itself<'a>(
    resume: &CampaignResume,
    session: &MatchSession,
    reopened_players: impl ExactSizeIterator<Item = &'a str> + Clone,
) -> bool {
    resume.voted
        && same_players(&resume.room, reopened_players)
        && session.network_setup().is_some_and(|launch| {
            let seated = launch.humans.iter().map(|human| human.name.as_str());
            same_players(&resume.room, seated)
        })
}

fn same_players<'a>(
    room: &CampaignRoom,
    players: impl ExactSizeIterator<Item = &'a str> + Clone,
) -> bool {
    players.len() == room.playing_sources().len()
        && room.player_names().all(|expected| {
            players
                .clone()
                .any(|name| expected.eq_ignore_ascii_case(name))
        })
}

fn selected_series<'a>(
    entries: &'a [CampaignSeries],
    room: &CampaignRoom,
) -> Option<&'a CampaignSeries> {
    entries.iter().find(|entry| {
        entry.id.eq_ignore_ascii_case(room.series()) && entry.manifest.digest == room.manifest_sha256()
    })
}

pub(super) fn visible_stage<'a>(
    protocol: Option<&'a NetworkSetupProtocol>,
    session: &MatchSession,
) -> Option<&'a CampaignStage> {
    let room = session.campaign_room()?;
    let entries = &protocol?.campaign_catalog;
    selected_series(entries, room)?.manifest.stage(room.stage())
}

pub(super) fn stage_label(
    protocol: Option<&NetworkSetupProtocol>,
    session: &MatchSession,
) -> Option<String> {
    let room = session.campaign_room()?;
    Some(visible_stage(protocol, session).map_or_else(
        || room.stage().to_owned(),
        |stage| stage.title(&crate::i18n::selected_language()).to_owned(),
    ))
}

pub(super) fn difficulty(session: &MatchSession) -> Option<i32> {
    session.campaign_room().map(|room| room.difficulty())
}

fn choice(value: i32, text: String) -> crate::ui::multiplayer_setup::SetupChoice {
    crate::ui::multiplayer_setup::SetupChoice {
        value,
        text,
        swatch: None,
        greyed: false,
    }
}

/// Find the selector value without depending on the translated title or
/// the custom campaigns preceding installed missions in the room catalog.
pub fn installed_campaign_choice(protocol: &NetworkSetupProtocol, first_map: &str) -> Option<i32> {
    let index = protocol.campaign_catalog.iter().position(|entry| {
        entry.installed_label.is_some()
            && entry
                .manifest
                .stages
                .first()
                .is_some_and(|stage| stage.map.eq_ignore_ascii_case(first_map))
    })?;
    i32::try_from(index + 1).ok()
}

pub(super) fn setup_selectors(
    entries: &[CampaignSeries],
    room: Option<&CampaignRoom>,
    host: bool,
    stock_mode_label: &str,
    translate: impl Fn(&str, &str) -> String,
) -> Vec<crate::ui::multiplayer_setup::SetupCombo> {
    use crate::ui::multiplayer_setup::{CAMPAIGN_SERIES, CAMPAIGN_STAGE, SetupCombo};

    if (entries.is_empty() || !host) && room.is_none() {
        return Vec::new();
    }
    let locale = crate::i18n::selected_language();
    let mut choices = vec![choice(0, stock_mode_label.to_owned())];
    choices.extend(entries.iter().enumerate().filter_map(|(index, entry)| {
        Some(choice(
            i32::try_from(index + 1).ok()?,
            match &entry.installed_label {
                Some(key) if !key.is_empty() => translate(key, &entry.manifest.stages.first()?.map),
                Some(_) => entry.manifest.stages.first()?.map.clone(),
                None => entry.manifest.title(&locale).to_owned(),
            },
        ))
    }));
    let selected = if let Some(room) = room {
        Some(
            entries
                .iter()
                .position(|entry| entry.id.eq_ignore_ascii_case(room.series()))
                .map_or_else(
                    || {
                        let fallback = choices.len();
                        choices.push(choice(-1, room.series().to_owned()));
                        fallback
                    },
                    |index| index + 1,
                ),
        )
    } else {
        Some(0)
    };
    let mut selectors = vec![SetupCombo {
        id: CAMPAIGN_SERIES,
        row: 0,
        enabled: host,
        visible: true,
        selected,
        choices,
        list_w: 0,
    }];
    if let Some(room) = room {
        let mut choices = selected_series(entries, room).map_or_else(Vec::new, |entry| {
            entry
                .manifest
                .stages_by_title(&locale)
                .into_iter()
                .filter_map(|stage| {
                    let index = i32::try_from(entry.manifest.stage_index(&stage.id)?).ok()?;
                    Some(choice(index, stage.title(&locale).to_owned()))
                })
                .collect::<Vec<_>>()
        });
        let selected = selected_series(entries, room)
            .and_then(|entry| entry.manifest.stage_index(room.stage()))
            .and_then(|stage| {
                choices
                    .iter()
                    .position(|choice| i32::try_from(stage).ok() == Some(choice.value))
            });
        let selected = selected.or_else(|| {
            choices.push(choice(-1, room.stage().to_owned()));
            Some(choices.len() - 1)
        });
        selectors.push(SetupCombo {
            id: CAMPAIGN_STAGE,
            row: 0,
            enabled: host,
            visible: true,
            selected,
            choices,
            list_w: 0,
        });
    }
    selectors
}

pub(super) fn role_choices(
    protocol: Option<&NetworkSetupProtocol>,
    session: &MatchSession,
    name: &str,
) -> (
    Vec<crate::ui::multiplayer_setup::SetupChoice>,
    Option<usize>,
) {
    let room = session.campaign_room();
    let assigned = room.and_then(|room| {
        room.playing_sources()
            .iter()
            .find(|seat| seat.player.eq_ignore_ascii_case(name))
    });
    stage_role_choices(visible_stage(protocol, session), assigned, room)
}

/// A stage with no assignable roles has one caption for the entire roster.
pub fn fixed_role(stage: &CampaignStage) -> Option<&'static str> {
    stage.roles.is_empty().then(|| {
        if stage_player_limit(stage) > 1 {
            "VERA:CampaignSharedHouse"
        } else {
            "VERA:CampaignOwnHouse"
        }
    })
}

fn stage_role_choices(
    stage: Option<&CampaignStage>,
    assigned: Option<&PlayingSource>,
    room: Option<&CampaignRoom>,
) -> (
    Vec<crate::ui::multiplayer_setup::SetupChoice>,
    Option<usize>,
) {
    if let Some(label) = stage.and_then(fixed_role) {
        return (vec![choice(-1, crate::i18n::tr(label))], Some(0));
    }
    let mut choices = stage.map_or_else(Vec::new, |stage| {
        stage
            .roles
            .iter()
            .enumerate()
            .filter_map(|(index, role)| {
                let mut label = format!("{} ({})", role.name, role.house);
                if room.is_some_and(|room| {
                    room.playing_sources().iter().any(|other| {
                        Some(other) != assigned && other.role.eq_ignore_ascii_case(&role.name)
                    })
                }) {
                    label.push('+');
                }
                Some(choice(i32::try_from(index).ok()?, label))
            })
            .collect::<Vec<_>>()
    });
    if let Some(index) = stage.and_then(|stage| {
        stage.roles.iter().position(|role| {
            assigned.is_some_and(|seat| role.name.eq_ignore_ascii_case(&seat.role))
        })
    }) {
        return (choices, Some(index));
    }
    let text = assigned.filter(|seat| !seat.role.is_empty()).map_or_else(
        || crate::i18n::tr("VERA:CampaignRoleMissing"),
        |seat| seat.role.clone(),
    );
    let index = choices.len();
    choices.push(choice(-1, text));
    (choices, Some(index))
}

pub(super) enum Edit {
    Mission(MissionPick),
    Combo { control: u16, row: u8, value: i32 },
}

fn select_mission(
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &ProcessAssets,
    entries: &[CampaignSeries],
    pick: &MissionPick,
) -> Result<CampaignRoom> {
    let entry = entries
        .iter()
        .find(|entry| entry.id == pick.series)
        .context("unknown campaign")?;
    let stage = entry
        .manifest
        .stage(&pick.stage)
        .context("unknown campaign mission")?;
    let previous = session
        .campaign_room()
        .filter(|room| room.series() == entry.id);
    let room = selected_room(
        game_config,
        session,
        process_assets,
        &entry.id,
        &stage.id,
        previous,
        Default::default(),
    )?;
    ensure!(
        room.manifest_sha256() == entry.manifest.digest,
        "campaign catalog changed"
    );
    Ok(room)
}

pub(super) fn select(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    process_assets: &ProcessAssets,
    strings: &Strings,
    edit: Edit,
) -> Result<()> {
    use crate::ui::multiplayer_setup::{CAMPAIGN_SERIES, CAMPAIGN_STAGE};

    ensure!(session.host(), "only the host edits campaigns");
    if matches!(
        edit,
        Edit::Combo {
            control: CAMPAIGN_SERIES,
            value: 0,
            ..
        }
    ) {
        return committed_room(
            renderer,
            route,
            multiplayer_setup,
            protocol,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            None,
        );
    }
    if super::dialog(wol.as_ref(), shell_layout, session, session_mode).wol()
        && !crate::app::shell_wol::lobby_campaign_rooms(wol.as_ref())
    {
        super::chat_notice(
            renderer,
            route,
            multiplayer_setup,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            "VERA:CampaignRoomOnlineUnsupported",
            &[],
        );
        return Ok(());
    }
    let next = (|| -> Result<Option<CampaignRoom>> {
        let entries = &protocol.as_ref().context("no setup")?.campaign_catalog;
        let (control, row, value) = match edit {
            Edit::Mission(pick) => {
                return select_mission(game_config, session, process_assets, entries, &pick)
                    .map(Some);
            }
            Edit::Combo {
                control,
                row,
                value,
            } => (control, row, value),
        };
        if control == CAMPAIGN_SERIES {
            let entry = entries
                .get(usize::try_from(value - 1)?)
                .context("unknown campaign series")?;
            let first = entry
                .manifest
                .stages
                .first()
                .context("campaign has no stages")?;
            return selected_room(
                game_config,
                session,
                process_assets,
                &entry.id,
                &first.id,
                None,
                Default::default(),
            )
            .map(Some);
        }
        let room = session.campaign_room().context("no selected campaign")?;
        let entry = selected_series(entries, room).context("campaign manifest unavailable")?;
        let index = usize::try_from(value)?;
        if control == CAMPAIGN_STAGE {
            let stage = entry.manifest.stages.get(index).context("unknown stage")?;
            return selected_room(
                game_config,
                session,
                process_assets,
                &entry.id,
                &stage.id,
                Some(room),
                Default::default(),
            )
            .map(Some);
        }
        let mut room = room.clone();
        let stage = entry
            .manifest
            .stage(room.stage())
            .context("unknown campaign stage")?;
        let roster = session
            .network_setup()
            .context("no admitted campaign setup")?;
        let player = roster
            .humans
            .iter()
            .find(|human| human.raw_slot_index == Some(row))
            .context("unknown campaign participant")?;
        room = room.with_roster(roster.humans.iter(), stage);
        let prior = room
            .source(&player.name)
            .and_then(|source| usize::try_from(source).ok())
            .context("campaign participant is not playing")?;
        let role = stage.roles.get(index).context("unknown campaign role")?;
        room.assign_role(prior, &role.name);
        Ok(Some(room))
    })();
    match next {
        Ok(room) => committed_room(
            renderer,
            route,
            multiplayer_setup,
            protocol,
            wol,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            room,
        ),
        Err(error) => {
            log::warn!("Campaign setup edit refused: {error:#}");
            super::chat_notice(
                renderer,
                route,
                multiplayer_setup,
                wol,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                "VERA:CampaignRoomUnavailable",
                &[],
            );
            Ok(())
        }
    }
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;
    use crate::skirmish_launch::SkirmishLaunchSession;

    fn two_player_launch() -> SkirmishLaunchSession {
        let profile = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        let mut launch: SkirmishLaunchSession =
            serde_json::from_value(profile["launch"].clone()).unwrap();
        launch.opponents.clear();
        launch.ai_player_count = 0;
        launch.humans[0].name = "ZHost".into();
        let mut guest = launch.humans[0].clone();
        guest.name = "AGuest".into();
        guest.raw_slot_index = Some(1);
        launch.humans.push(guest);
        launch
    }

    #[test]
    fn a_stage_without_roles_shares_the_map_faction_unless_explicitly_solo() {
        let manifest = CampaignManifest::read(
            "campaign.ini",
            &b"[Stage First]\nMap=stable.map\n[Stage Solo]\nMap=solo.map\nMaxPlayers=1\n"[..],
        )
        .unwrap();
        let assigned = PlayingSource {
            player: "Host".into(),
            role: String::new(),
        };
        let (choices, selected) =
            stage_role_choices(Some(&manifest.stages[0]), Some(&assigned), None);
        assert_eq!(selected, Some(0));
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].value, -1);
        assert_eq!(choices[0].text, crate::i18n::tr("VERA:CampaignSharedHouse"));
        let (solo, _) = stage_role_choices(manifest.stage("Solo"), Some(&assigned), None);
        assert_eq!(solo[0].text, crate::i18n::tr("VERA:CampaignOwnHouse"));
    }

    #[test]
    fn shared_campaign_seats_respect_stage_and_room_limits() {
        let manifest = CampaignManifest::read(
            "campaign.ini",
            b"[Stage Solo]\nMap=a.map\nMaxPlayers=1\n\
              [Stage Pair]\nMap=b.map\nMinPlayers=2\n\
              [Stage Group]\nMap=c.map\nMaxPlayers=128\n\
              [Stage Named]\nMap=d.map\nMaxPlayers=3\n[Roles Named]\nLead=Blue\nWing=Blue\n"
                .as_slice(),
        )
        .unwrap();
        let limits = manifest
            .stages
            .iter()
            .map(stage_player_limit)
            .collect::<Vec<_>>();
        let cap = crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT as u8;
        assert_eq!(limits, [1, cap, cap, 3]);
        let (choices, selected) = stage_role_choices(manifest.stage("Pair"), None, None);
        assert_eq!(selected, Some(0));
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].value, -1);
        assert_eq!(choices[0].text, crate::i18n::tr("VERA:CampaignSharedHouse"));
    }

    #[test]
    fn shared_campaign_uses_the_map_player_for_each_connected_player() {
        use crate::app::match_runtime::session::NetworkReturnContext;
        use crate::rules::ini_parser::IniFile;

        let manifest = CampaignManifest::read(
            "campaign.ini",
            b"[Stage First]\nMap=first.map\n[Stage Solo]\nMap=solo.map\nMaxPlayers=1\n".as_slice(),
        )
        .unwrap();
        let stage = &manifest.stages[0];
        let launch = two_player_launch();
        let room = CampaignRoom::new(
            "match".into(),
            stage.id.clone(),
            manifest.digest.clone(),
            "a".repeat(64),
            "b".repeat(64),
            1,
            stage_player_limit(stage),
            1,
            Vec::new(),
            Default::default(),
        )
        .with_roster(launch.humans.iter(), stage);
        assert_eq!(room.player_names().collect::<Vec<_>>(), ["AGuest", "ZHost"]);
        assert!(
            room.playing_sources()
                .iter()
                .all(|seat| seat.role.is_empty())
        );
        assert!(room.validate_stage_count(&manifest.stages[1]).is_err());
        let mut invalid = room.clone();
        invalid.assign_role(1, "Extra");
        assert!(invalid.compile(launch.humans.iter(), stage, 0).is_err());

        let map = IniFile::from_str("[Basic]\nPlayer=Blue\n[Houses]\n0=Red\n1=Blue\n");
        let roster = crate::map::houses::parse_house_roster(&map, &[], None);
        let authored = room.compile(launch.humans.iter(), stage, 0).unwrap();
        let primary_houses = authored.primary_house_names(&roster, &map).unwrap();
        assert_eq!(primary_houses, ["Blue", "Blue"]);
        let start = PreparedCampaignStart {
            authored,
            primary_houses,
            map_name: stage.map.clone(),
            map_source: LoadedMapSource::LegacyFallback {
                label: stage.map.clone(),
            },
            map_effective_digest: room.effective_map_digest().to_owned(),
            local_source: room.source(&launch.local_player().name),
            game_speed: 3,
        };
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(launch, true, None, false)
            .unwrap();
        session.accept_campaign_room(Some(room), 3).unwrap();
        session.prepare_network_timing(2, || 0).unwrap();
        session.freeze_network_start(19, Some(start)).unwrap();
        assert_eq!(session.network_source_sender(0), Some(1));
        assert_eq!(session.network_source_sender(1), Some(0));
        assert_eq!(session.network_owner_sources("Blue"), [0, 1]);
        assert!(session.network_teammate_connected(0));
        assert!(session.disconnect_network_participant(1));
        assert!(!session.network_teammate_connected(0));
        assert_eq!(session.network_source_owner(0).as_deref(), Some("Blue"));
    }

    #[test]
    fn players_can_join_a_role_and_keep_it_after_roster_changes() {
        let manifest = CampaignManifest::read(
            "campaign.ini",
            b"[Stage First]\nMap=a.map\n[Roles First]\nLead=Blue\nScout=Red\n\
              [Stage Second]\nMap=b.map\n[Roles Second]\nLead=Blue\n\
              [Stage Third]\nMap=c.map\n"
                .as_slice(),
        )
        .unwrap();
        let [first, second, third] = manifest.stages.as_slice() else {
            unreachable!()
        };
        let launch = two_player_launch();
        let mut room = CampaignRoom::new(
            "test".into(),
            first.id.clone(),
            manifest.digest.clone(),
            "a".repeat(64),
            "b".repeat(64),
            1,
            stage_player_limit(first),
            1,
            Vec::new(),
            Default::default(),
        )
        .with_roster(launch.humans.iter(), first);
        let (choices, selected) =
            stage_role_choices(Some(first), Some(&room.playing_sources()[1]), Some(&room));
        assert_eq!(selected, Some(1));
        assert_eq!(choices[0].text, "Lead (Blue)+");
        room.assign_role(1, "Lead");
        let room = room.with_roster(launch.humans.iter().rev(), first);
        let start = room.compile(launch.humans.iter(), first, 0).unwrap();
        assert_eq!(start.player_count(), 2);
        assert!(
            start
                .roles()
                .iter()
                .all(|role| role.name == "Lead" && role.house == "Blue")
        );
        let room = room.with_roster(launch.humans.iter(), third);
        assert!(
            room.playing_sources()
                .iter()
                .all(|seat| seat.role.is_empty())
        );
        let room = room.with_roster(launch.humans.iter(), second);
        assert!(
            room.playing_sources()
                .iter()
                .all(|seat| seat.role == "Lead")
        );
        assert_eq!(
            room.compile(launch.humans.iter(), second, 1)
                .unwrap()
                .player_count(),
            2
        );
    }

    #[test]
    #[ignore = "requires retail RA2_DIR for the installed campaign maps"]
    fn both_players_can_start_each_installed_campaign_mission_without_a_manifest() {
        use crate::app::match_runtime::session::NetworkReturnContext;
        use crate::assets::asset_manager::MediaArchiveMode;

        let (root, assets) =
            crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
        let config = GameConfig::load_with_game(Some(&root)).unwrap();
        let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        process.reload_campaigns(&assets);
        process.return_from_loading(assets);
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(two_player_launch(), true, None, false)
            .unwrap();
        let entries = discover(Some(&config), &process);
        for first in ["ALL01UMD.MAP", "SOV01UMD.MAP"] {
            let entry = entries
                .iter()
                .find(|series| series.manifest.stages[0].map.eq_ignore_ascii_case(first))
                .unwrap();
            assert_eq!(entry.manifest.stages.len(), 7, "{first}");
            for (index, stage) in entry.manifest.stages.iter().enumerate() {
                let pick = MissionPick {
                    series: entry.id.clone(),
                    stage: stage.id.clone(),
                };
                let room =
                    select_mission(Some(&config), &session, &process, &entries, &pick).unwrap();
                assert!(session.campaign_room().is_none());
                assert_eq!(room.stage(), stage.id);
                assert_eq!(room.series(), entry.id);
                assert_eq!(room.attempt, 1);
                let wire = serde_json::to_vec(&room).unwrap();
                let received: CampaignRoom = serde_json::from_slice(&wire).unwrap();
                let start = prepare_current(Some(&config), &session, &process, &received).unwrap();
                assert_eq!(start.primary_houses.len(), 2);
                assert_eq!(start.primary_houses[0], start.primary_houses[1]);
                assert_eq!(start.local_source, Some(1));
                assert_eq!(start.map_name, stage.map);
                assert_eq!(start.authored.mission_counter(), (index + 1) as i32);
                assert_eq!(
                    stage.routes.get("next").copied(),
                    (index < 6).then_some(index + 1)
                );
            }
        }
    }

    #[test]
    fn installed_campaign_choice_ignores_custom_duplicates_and_translated_names() {
        use crate::ui::multiplayer_setup::{SetupDialog, SetupFlavor};
        let mut protocol = NetworkSetupProtocol::new(
            SetupDialog {
                host: true,
                flavor: SetupFlavor::Lan,
                modern: false,
            },
            false,
        );
        for (id, label) in [("custom", None), ("installed/0", Some("TITLE"))] {
            protocol.campaign_catalog.push(CampaignSeries {
                id: id.into(),
                manifest: CampaignManifest::read(
                    "campaign.ini",
                    &b"[Stage First]\nMap=All01umd.map\n"[..],
                )
                .unwrap(),
                installed_label: label.map(str::to_owned),
                mission_keys: Vec::new(),
            });
        }
        let selectors = setup_selectors(&protocol.campaign_catalog, None, true, "Spiel", |_, _| {
            "Alliierte".into()
        });
        let installed = &selectors[0].choices[2];
        assert_eq!(installed.text, "Alliierte");
        assert_eq!(
            installed_campaign_choice(&protocol, "ALL01UMD.MAP"),
            Some(installed.value)
        );
        assert_eq!(installed_campaign_choice(&protocol, "Other.map"), None);
    }

    #[test]
    fn installed_campaigns_keep_the_localized_stock_mode_as_choice_zero() {
        let manifest = CampaignManifest::read(
            "campaigns/match/campaign.ini",
            &b"[Stage First]\nMap=stable.map\n"[..],
        )
        .unwrap();
        let series = [CampaignSeries {
            id: "match".into(),
            manifest,
            installed_label: None,
            mission_keys: Vec::new(),
        }];
        let selectors = setup_selectors(&series, None, true, "Kooperativ", |_, fallback| {
            fallback.to_owned()
        });
        let combo = &selectors[0];
        assert_eq!(combo.id, crate::ui::multiplayer_setup::CAMPAIGN_SERIES);
        assert_eq!(combo.selected, Some(0));
        assert_eq!(combo.choices[0].value, 0);
        assert_eq!(combo.choices[0].text, "Kooperativ");
    }

    #[test]
    fn room_compiles_shared_houses_and_source_scoped_grants_in_canonical_order() {
        let manifest = CampaignManifest::read(
            "campaigns/match/campaign.ini",
            &b"[Stage First]\nMap=stable.map\nMinPlayers=2\nMaxPlayers=2\n[Roles First]\nBob=Shared\nAlice=Shared\n[Grants First]\nBob.Third=FullControl\nAlice.Third=UnitsOnly\nAlice.Fourth=FullControl\n"[..],
        ).unwrap();
        let stage = &manifest.stages[0];
        let mut launch = two_player_launch();
        let room = CampaignRoom::new(
            "match".into(),
            "First".into(),
            manifest.digest.clone(),
            "a".repeat(64),
            "b".repeat(64),
            1,
            2,
            2,
            vec![
                PlayingSource {
                    player: "AGuest".into(),
                    role: "Alice".into(),
                },
                PlayingSource {
                    player: "ZHost".into(),
                    role: "Bob".into(),
                },
            ],
            Default::default(),
        );
        let start = room.compile(launch.humans.iter(), stage, 0).unwrap();
        assert_eq!(room.source("ZHOST"), Some(1));
        assert_eq!(start.roles()[0].name, "Alice");
        assert_eq!(start.roles()[1].name, "Bob");
        assert!(start.roles().iter().all(|role| role.house == "Shared"));
        assert_eq!(start.difficulty(), 2);
        assert!(same_players(&room, ["zhost", "aguest"].into_iter()));
        assert!(!same_players(&room, ["ZHost"].into_iter()));
        assert!(!same_players(&room, ["ZHost", "NewGuest"].into_iter()));
        launch.humans.pop();
        assert!(
            room.compile(launch.humans.iter(), stage, 0).is_err(),
            "minimum playing count"
        );
    }

    #[test]
    fn continuation_checks_minimum_against_the_surviving_roster() {
        use crate::app::match_runtime::session::{CampaignResult, MatchSession, NetworkReturnContext};
        use crate::sim::house_state::HouseOutcomeKind;
        use crate::sim::world::Simulation;

        let manifest = CampaignManifest::read(
            "campaign.ini",
            &b"[Stage First]\nMap=first.map\nMinPlayers=2\n[Roles First]\nA=Alpha\nB=Bravo\n"[..],
        )
        .unwrap();
        let stage = &manifest.stages[0];
        let launch = two_player_launch();
        let room = CampaignRoom::new(
            "match".into(),
            "First".into(),
            manifest.digest.clone(),
            "a".repeat(64),
            "b".repeat(64),
            1,
            2,
            1,
            Vec::new(),
            Default::default(),
        )
        .with_roster(launch.humans.iter(), stage);
        let start = PreparedCampaignStart {
            authored: room.compile(launch.humans.iter(), stage, 0).unwrap(),
            primary_houses: vec!["Alpha".into(), "Bravo".into()],
            map_name: "first.map".into(),
            map_source: LoadedMapSource::LegacyFallback {
                label: "first.map".into(),
            },
            map_effective_digest: room.effective_map_digest().to_owned(),
            local_source: room.source(&launch.local_player().name),
            game_speed: 3,
        };
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(launch, true, None, false)
            .unwrap();
        session.accept_campaign_room(Some(room.clone()), 3).unwrap();
        session.prepare_network_timing(2, || 0).unwrap();
        session.freeze_network_start(19, Some(start)).unwrap();
        assert!(session.disconnect_network_participant(1));
        let result = CampaignResult::capture(
            &manifest,
            &room,
            &Simulation::new(),
            HouseOutcomeKind::Defeat,
            0,
            session.network_connected_source_indices(),
        )
        .unwrap();
        session.open_campaign_result(result).unwrap();

        let retry = room.with_roster(session.campaign_launch_humans(), stage);
        assert_eq!(retry.player_names().collect::<Vec<_>>(), ["ZHost"]);
        assert!(retry.validate_stage_count(stage).is_err());
    }

    /// A voted mission starts once its players, and nobody else, are back in
    /// their seats. One whose start was called off waits for the host.
    #[test]
    fn only_a_voted_mission_with_its_own_players_starts_by_itself() {
        use crate::app::match_runtime::session::NetworkReturnContext;

        let manifest =
            CampaignManifest::read("campaign.ini", &b"[Stage First]\nMap=first.map\n"[..]).unwrap();
        let launch = two_player_launch();
        let room = CampaignRoom::new(
            "match".into(),
            "First".into(),
            manifest.digest.clone(),
            "a".repeat(64),
            "b".repeat(64),
            1,
            2,
            1,
            Vec::new(),
            Default::default(),
        )
        .with_roster(launch.humans.iter(), &manifest.stages[0]);
        let seated = |players: usize| {
            let mut launch = launch.clone();
            launch.humans.truncate(players);
            let mut session = MatchSession::default();
            session.enter_network(NetworkReturnContext::Wol);
            session
                .accept_network_setup(launch, true, None, false)
                .unwrap();
            session
        };
        for (voted, seats, players, starts) in [
            (true, 2, &["zhost", "aguest"][..], true),
            (false, 2, &["zhost", "aguest"], false),
            (true, 1, &["zhost", "aguest"], false),
            (true, 2, &["zhost"], false),
            (true, 2, &["zhost", "newguest"], false),
        ] {
            let resume = CampaignResume {
                room: room.clone(),
                voted,
            };
            assert_eq!(
                starts_itself(&resume, &seated(seats), players.iter().copied()),
                starts,
                "voted {voted}, {seats} seated, {players:?} back"
            );
        }
    }
}
