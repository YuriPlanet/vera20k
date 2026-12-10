//! Authored campaign room choices, verified against the installed series.
//! The accepted room is shared above the simulation; loading consumes its
//! authored launch and a local proof of the exact bytes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_bootstrap::PreparedCampaignStart;
pub(crate) use crate::app::match_protocol::campaign_room::{
    CampaignRoom, PlayingSource, local_map_verified, stage_player_limit,
};
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::strings::Strings;
use crate::map::campaign_manifest::{CampaignManifest, CampaignStage};
use crate::map::houses::HouseRoster;
use crate::map::source::{LoadedMapIni, LoadedMapSource, is_logical_name};
use crate::sim::campaign_carry_over::StageCarryOver;
use crate::ui::shell::controller::DialogController;
use crate::util::config::GameConfig;
use crate::util::file_system;

const CAMPAIGNS: &str = "campaigns";
const MANIFEST: &str = "campaign.ini";

pub(super) struct CampaignSeries {
    id: String,
    manifest: CampaignManifest,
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

pub(super) fn discover(game_config: Option<&GameConfig>) -> Vec<CampaignSeries> {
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
                Ok(manifest) => series.push(CampaignSeries { id, manifest }),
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
    id: &str,
) -> Result<(PathBuf, CampaignManifest)> {
    ensure!(is_logical_name(id), "invalid campaign series");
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
            return Ok((path, manifest));
        }
    }
    anyhow::bail!("campaign series {id} is unavailable")
}

fn checked_manifest(
    game_config: Option<&GameConfig>,
    room: &CampaignRoom,
) -> Result<(PathBuf, CampaignManifest)> {
    room.validate()?;
    let (path, manifest) = find_manifest(game_config, room.series())?;
    ensure!(
        manifest.digest == room.manifest_sha256(),
        "campaign manifest differs from the host"
    );
    Ok((path, manifest))
}

pub(crate) fn load_manifest(
    game_config: Option<&GameConfig>,
    room: &CampaignRoom,
) -> Result<CampaignManifest> {
    checked_manifest(game_config, room).map(|(_, manifest)| manifest)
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
    manifest_path: &Path,
    stage: &CampaignStage,
) -> Result<CampaignMap> {
    let series = manifest_path
        .parent()
        .context("campaign manifest has no series directory")?;
    let map = file_system::canonicalize(series.join(&stage.map))?;
    ensure!(map.starts_with(series), "campaign map escaped its series");
    let name = Path::new(&stage.map)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| is_logical_name(name))
        .context("campaign map has no logical name")?;
    let config = game_config.context("campaign has no game configuration")?;
    let assets = process_assets
        .manager()
        .context("campaign has no game assets")?;
    let loaded = crate::map::source::load_network_map_ini(
        &config.paths.ra2_dir,
        map.to_str().context("campaign map path is not UTF-8")?,
        assets,
    )?;
    ensure!(
        matches!(&loaded.source, LoadedMapSource::Loose { path, .. } if path == &map),
        "campaign map resolved to another file"
    );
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
    let (path, manifest) = checked_manifest(game_config, room)?;
    let index = manifest
        .stage_index(room.stage())
        .context("unknown campaign stage")?;
    let stage = &manifest.stages[index];
    ensure!(
        room.player_limit() == stage_player_limit(stage),
        "campaign room player limit differs from its stage"
    );
    let map = stage_map(game_config, process_assets, &path, stage)?;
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

pub(crate) fn verify_current(
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    room: &CampaignRoom,
) -> Result<()> {
    verified_map(game_config, process_assets, room).map(|_| ())
}

pub(crate) fn prepare_current(
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &ProcessAssets,
    room: &CampaignRoom,
) -> Result<PreparedCampaignStart> {
    let (manifest, index, map) = verified_map(game_config, process_assets, room)?;
    let map_name = format!(
        "{CAMPAIGNS}/{}/{}",
        room.series(),
        manifest.stages[index].map.replace('\\', "/")
    );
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

pub(crate) fn prepared_start(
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
    let (path, manifest) = find_manifest(game_config, series)?;
    if let Some(previous) = previous {
        ensure!(
            previous.manifest_sha256() == manifest.digest,
            "campaign manifest changed"
        );
    }
    let stage = manifest.stage(id).context("unknown campaign stage")?;
    let map = stage_map(game_config, process_assets, &path, stage)?;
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

pub(crate) fn prepare_stage(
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
pub(crate) fn publication(
    game_config: Option<&GameConfig>,
    session: &MatchSession,
) -> Result<Option<CampaignRoom>> {
    let Some(room) = session.campaign_room() else {
        return Ok(None);
    };
    let manifest = load_manifest(game_config, room)?;
    let stage = manifest
        .stage(room.stage())
        .context("unknown campaign stage")?;
    let room = room
        .clone()
        .with_roster(session.campaign_launch_humans(), stage);
    room.validate()?;
    Ok(Some(room))
}

pub(crate) fn report_local_files(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    verified: bool,
) -> Result<()> {
    let session = &mut match_state.session;
    let local = session
        .network_setup()
        .context("campaign has no network setup")?
        .local_player_index;
    let status = u8::from(verified);
    session.set_network_map_status(local, status)?;
    if let Some(protocol) = &mut frontend.network_setup_protocol {
        protocol.accept_eligible = verified;
        if !session.host() && !protocol.external {
            protocol.report_map_status(status);
        }
    }
    if !verified {
        super::chat_notice(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets,
            strings,
            "VERA:CampaignRoomUnavailable",
            &[],
        );
    }
    Ok(())
}

pub(crate) fn online_map_metadata(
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

pub(super) fn speed_and_options(session: &MatchSession) -> Result<i32> {
    session
        .network_setup()
        .map(|launch| launch.options.game_speed)
        .context("campaign has no setup")
}

fn committed_room(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    room: Option<CampaignRoom>,
) -> Result<()> {
    let speed = speed_and_options(&match_state.session)?;
    let campaign = room.is_some();
    match_state.session.accept_campaign_room(room, speed)?;
    super::invalidate_network_agreement(
        &mut frontend.network_setup_protocol,
        &mut match_state.session,
    )?;
    if campaign {
        report_local_files(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            true,
        )?;
    }
    super::actions::queue(
        &mut frontend.network_setup_protocol,
        super::NetworkSetupRequest::PublishOptions,
    );
    Ok(())
}

pub(super) fn set_difficulty(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    difficulty: i32,
) -> Result<()> {
    let mut room = match_state
        .session
        .campaign_room()
        .context("no selected campaign")?
        .clone();
    if room.set_difficulty(difficulty) {
        committed_room(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            Some(room),
        )?;
    }
    Ok(())
}

pub(crate) fn resume_after_wol_result<'a>(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    room: CampaignRoom,
    reopened_players: impl ExactSizeIterator<Item = &'a str> + Clone,
) -> Result<()> {
    verify_current(game_config, process_assets, &room)?;
    let auto_start = same_players(&room, reopened_players)
        && match_state.session.network_setup().is_some_and(|launch| {
            same_players(&room, launch.humans.iter().map(|human| human.name.as_str()))
        });
    // Keep the selected stage and carry-over in the reopened room even
    // when a missing player means the host must start it again manually.
    committed_room(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        Some(room),
    )?;
    if auto_start {
        super::actions::request_campaign_start(
            game_config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
        )?;
    }
    Ok(())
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

pub(super) fn setup_selectors(
    entries: &[CampaignSeries],
    room: Option<&CampaignRoom>,
    host: bool,
    stock_mode_label: &str,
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
            entry.manifest.title(&locale).to_owned(),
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
    stage_role_choices(visible_stage(protocol, session), assigned)
}

fn stage_role_choices(
    stage: Option<&CampaignStage>,
    assigned: Option<&PlayingSource>,
) -> (
    Vec<crate::ui::multiplayer_setup::SetupChoice>,
    Option<usize>,
) {
    if stage.is_some_and(|stage| stage.roles.is_empty()) {
        return (
            vec![choice(-1, crate::i18n::tr("VERA:CampaignOwnHouse"))],
            Some(0),
        );
    }
    let mut choices = stage.map_or_else(Vec::new, |stage| {
        stage
            .roles
            .iter()
            .enumerate()
            .filter_map(|(index, role)| {
                Some(choice(
                    i32::try_from(index).ok()?,
                    format!("{} ({})", role.name, role.house),
                ))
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

pub(super) fn select(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    control: u16,
    row: u8,
    value: i32,
) -> Result<()> {
    use crate::ui::multiplayer_setup::{CAMPAIGN_SERIES, CAMPAIGN_STAGE};

    ensure!(
        match_state.session.host(),
        "only the host assigns campaign roles"
    );
    if control == CAMPAIGN_SERIES && value == 0 {
        return committed_room(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            None,
        );
    }
    if super::dialog(frontend, shell_layout, match_state).wol()
        && !crate::app::shell_wol::lobby_campaign_rooms(frontend.wol.as_ref())
    {
        super::chat_notice(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets,
            strings,
            "VERA:CampaignRoomOnlineUnsupported",
            &[],
        );
        return Ok(());
    }
    let next = (|| -> Result<Option<CampaignRoom>> {
        let entries = &frontend
            .network_setup_protocol
            .as_ref()
            .context("no setup")?
            .campaign_catalog;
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
                &match_state.session,
                process_assets,
                &entry.id,
                &first.id,
                None,
                Default::default(),
            )
            .map(Some);
        }
        let room = match_state
            .session
            .campaign_room()
            .context("no selected campaign")?;
        let entry = selected_series(entries, room).context("campaign manifest unavailable")?;
        let index = usize::try_from(value)?;
        if control == CAMPAIGN_STAGE {
            let stage = entry.manifest.stages.get(index).context("unknown stage")?;
            return selected_room(
                game_config,
                &match_state.session,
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
        let roster = match_state
            .session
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
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            room,
        ),
        Err(error) => {
            log::warn!("Campaign setup edit refused: {error:#}");
            super::chat_notice(
                renderer,
                frontend,
                dialogs,
                shell_layout,
                maps,
                match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets,
                strings,
                "VERA:CampaignRoomUnavailable",
                &[],
            );
            Ok(())
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::skirmish_launch::SkirmishLaunchSession;

    #[test]
    fn a_stage_without_roles_shows_its_implicit_house_as_read_only() {
        let manifest =
            CampaignManifest::read("campaign.ini", &b"[Stage First]\nMap=stable.map\n"[..])
                .unwrap();
        let assigned = PlayingSource {
            player: "Host".into(),
            role: String::new(),
        };
        let (choices, selected) = stage_role_choices(Some(&manifest.stages[0]), Some(&assigned));
        assert_eq!(selected, Some(0));
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].value, -1);
        assert_eq!(choices[0].text, crate::i18n::tr("VERA:CampaignOwnHouse"));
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
        }];
        let selectors = setup_selectors(&series, None, true, "Kooperativ");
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
        let profile = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        let mut launch: SkirmishLaunchSession =
            serde_json::from_value(profile["launch"].clone()).unwrap();
        launch.humans[0].name = "ZHost".into();
        let mut guest = launch.humans[0].clone();
        guest.name = "AGuest".into();
        guest.raw_slot_index = Some(1);
        launch.humans.push(guest);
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
        let profile = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        let mut launch: SkirmishLaunchSession =
            serde_json::from_value(profile["launch"].clone()).unwrap();
        launch.opponents.clear();
        launch.ai_player_count = 0;
        let mut guest = launch.humans[0].clone();
        guest.name = "Guest".into();
        guest.raw_slot_index = Some(1);
        launch.humans.push(guest);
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
        assert_eq!(retry.player_names().collect::<Vec<_>>(), ["Player"]);
        assert!(retry.validate_stage_count(stage).is_err());
    }
}
