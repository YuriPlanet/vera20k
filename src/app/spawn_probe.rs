//! Launch compatibility probe for external launchers (docs/en/spawn.md, "Probe").
//!
//! `vera20k --probe` (desktop) and the browser's `probe()` report what a
//! spawn.ini launch on this installation will be checked against: the build
//! version and multiplayer rules digest the multiplayer agreement compares,
//! the client map's physical SHA-256 and effective digest, and the country
//! and colour indices spawn.ini fields address, and the campaigns a
//! single-player launch may start. Every value comes from the
//! owner the match itself uses: [`agreement::version`], the process
//! [`ProcessAssets`] rules digest for the loaded default Skirmish mode, and
//! [`crate::map::source::load_network_map_ini`] for the map, so two
//! installations whose probes agree pass each other's agreement.
//!
//! It runs headless: no window, audio output, network or profile writes.

use std::path::Path;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::app::frontend::spawn_ini::max_spawn_country_index;
use crate::app::process_assets::ProcessAssets;
use crate::app::rules_parts::RulesParts;
use crate::app::shell_network_setup::agreement;
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::assets::csf_file::CsfFile;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeGameMode {
    pub id: i32,
    /// Network launch without a room. A room supplies its own agreement.
    pub rules_digest: String,
    /// Offline skirmish uses all the player's own rule switches.
    pub offline_rules_digest: String,
    /// `rules_digest` in parts (docs/en/spawn.md, "Rules parts").
    pub rules_parts: RulesParts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeReport {
    /// The multiplayer agreement's version: package version and network
    /// build hash. `ExpectedVersion`.
    pub version: String,
    pub build_identity: BuildIdentity,
    /// Recording format that this game can open. Independent of network compatibility.
    pub replay_version: u32,
    /// The multiplayer rules agreement for the loaded default Skirmish mode:
    /// eligible id 1, else the first eligible row. A campaign-only client
    /// folder reports the base rules with no mode override. `ExpectedRulesDigest`.
    pub rules_digest: String,
    /// `rules_digest` in parts, which say what differs when two games'
    /// digests do (docs/en/spawn.md, "Rules parts"). An older build's report
    /// lacks the field.
    pub rules_parts: RulesParts,
    /// `GameMode=` values and each one's agreement: the digest covers the mode's
    /// INI, so `ExpectedRulesDigest` must come from the row the launch selects.
    pub game_modes: Vec<ProbeGameMode>,
    pub map: Option<ProbeMap>,
    /// `Side=` values: Country array indices this build admits, read from the
    /// loaded rules (a mod's own `[Countries]` when one is chosen).
    pub countries: Vec<ProbeCountry>,
    /// `Color=` values: colour priorities and the `[Colors]` entry each draws.
    pub colors: Vec<IndexedName>,
    /// Start waypoints the map authors (`[SpawnLocations]` 0..N-1); null
    /// without `map`.
    pub max_start_waypoints: Option<i32>,
    /// The campaign catalog (`[Battles]` of the BATTLEMD file the INI roots
    /// name), in list order.
    pub campaigns: Vec<ProbeCampaign>,
    /// Official 2-player Yuri's Revenge maps from `missionsmd.pkt` admitted by
    /// the default Skirmish mode, in catalog order (empty in classic RA2 mode
    /// and on standalone client installs). Guaranteed present on every YR 1.001
    /// installation; matches in-game `official_duel` on stock installs.
    pub quick_match_maps: Vec<ProbeQuickMatchMap>,
    /// This build makes random-map files: `--generate-map` on the desktop,
    /// `generate_map()` in the browser (docs/en/spawn.md, "Random maps"). An
    /// older build's report lacks the field, and that build would start the
    /// game for `--generate-map` instead.
    pub generate_map: bool,
    /// The most houses a launch with one human and no `[Relay]` seats
    /// (`SKIRMISH_MAX_SLOT_COUNT`); every other launch seats at most thirty.
    /// An older build's report lacks the field, and that build seats thirty.
    pub max_offline_houses: u8,
    /// This build reads players who share an explicit `[SpawnLocations]`
    /// start as one House (docs/en/spawn.md, "Shared starts"). An older build's
    /// report lacks the field, and that build refuses a shared start.
    pub shared_starts: bool,
    /// This build reads a shared start in Cooperative too. An older build's
    /// report lacks the field, and that build refuses one there.
    pub cooperative_shared_starts: bool,
    /// This build starts a launch whose every human watches two or more AI,
    /// single-player or with `[Relay]` (docs/en/spawn.md, "Spectators"). An
    /// older build's report lacks the field, and that build refuses a
    /// single-player spectator.
    pub spectators_alone: bool,
    /// This build seats bot modules from `[HouseBots]` (docs/en/spawn.md,
    /// "Bot seats"). An older build's report lacks the field, and that build
    /// refuses the section.
    pub house_bots: bool,
    /// The bots in this installation's Bots folder, with the digests a
    /// launch writes in `[HouseBotDigests]`.
    pub bots: Vec<ProbeBot>,
    /// This build reports what a launch file's match start would certify
    /// (`--probe --start`, the browser's `probe_start`; docs/en/spawn.md,
    /// "Start probe"). An older build's report lacks the field.
    pub start_probe: bool,
    /// This build names the game-folder art files that change what a
    /// match start certifies (`--probe --art-check`, the browser's
    /// `probe_art`; docs/en/spawn.md, "Art check"). An older build's report
    /// lacks the field.
    pub art_check: bool,
    /// `--room`'s agreement (docs/en/spawn.md, "Online rooms"); absent
    /// without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<ProbeRoom>,
}

/// One bot file of the Bots folder (RFC 0001 6j).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ProbeBot {
    pub file: String,
    pub sha256: String,
}

/// What an in-game player of a room reports to the lobby, which a launcher's
/// `ready`, `map_status` and `start` report too: the rules digest under the
/// room's official ruleset and host rules, and that ruleset. A launch that
/// plays the room (`[Relay] Room`) computes the same digest, which its
/// `ExpectedRulesDigest` then compares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeRoom {
    pub rules_digest: String,
    pub official_rules_version: String,
    pub official_rules_digest: String,
}

/// `--room` and `--service-url`: the room the probe reports an agreement
/// for, and the lobby it may fetch the room's official rules from.
pub(crate) struct ProbeRoomInput<'a> {
    pub room: &'a crate::app::spawn_room::SpawnRoom,
    pub service_url: Option<&'a str>,
}

/// One `[Battles]` campaign of the game data, as the campaign startup reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeCampaign {
    pub id: String,
    /// The first mission's file name: spawn.ini `Scenario` with `IsSinglePlayer`.
    pub scenario: String,
    /// That mission's `UIName` in the MISSIONMD file the INI roots name,
    /// through the game's string table; empty when the mission has no name.
    pub name: String,
    /// `Description=` through the string table, or as written when it names
    /// no label; empty when absent.
    pub description: String,
    /// `DebugOnly=yes`: the retail campaign menu does not offer it.
    pub debug_only: bool,
    /// The missions a won campaign passes through, as victory continues it:
    /// `scenario`, then the choice in the MAPSELMD file the INI roots name
    /// after each mission, until a mission is `OneTimeOnly`/`EndOfGame` or
    /// names no next stage.
    pub missions: Vec<ProbeMission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeMission {
    pub scenario: String,
    /// As [`ProbeCampaign::name`].
    pub name: String,
    /// The text the in-game briefing shows: the mission's `Briefing` in the
    /// same MISSIONMD file, through the string table; empty when the mission
    /// has no `Briefing` or its label names no string.
    pub briefing: String,
}

/// More than any campaign chain; bounds a malformed MAPSELMD loop.
const MAX_CAMPAIGN_MISSIONS: usize = 64;

/// The parts of [`ProbeReport::version`], for display; clients may play
/// together when `version` and `rules_digest` (and the map) are equal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct BuildIdentity {
    pub package_version: String,
    /// Hash of the multiplayer sources and enabled Cargo features.
    pub network_build: String,
    /// Informational: the extension features this build has, which
    /// `network_build` covers.
    pub phobos: bool,
    pub npatch: bool,
    /// Informational: the build's platform.
    pub target: &'static str,
    /// Informational: the commit this build was made from, as its builder
    /// named it (`VERA20K_COMMIT`); null when none was named.
    pub commit: Option<String>,
}

/// `vera20k --version` and the browser's `version()` (docs/en/spawn.md,
/// "Version"): the probe's `version` and `build_identity`, which need no game
/// folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct VersionReport {
    pub version: String,
    pub build_identity: BuildIdentity,
}

pub(crate) fn version_report() -> VersionReport {
    VersionReport {
        version: crate::app::network_build_version(),
        build_identity: build_identity(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeMap {
    /// Logical name every participant shares (the file name).
    pub file: String,
    pub byte_length: usize,
    /// Legacy INI `[Digest]` `1=` value (or `"No digest here mate. Nope."`),
    /// which `map_metadata.digest` carries for in-game clients.
    pub digest: String,
    /// SHA-256 of the physical map bytes. `ExpectedMapDigest`.
    pub source_sha256: String,
    /// Digest of the expanded map content the network agreement compares.
    pub effective_digest: String,
}

/// One official 2-player retail map eligible for Quick Match in catalog order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeQuickMatchMap {
    /// Bare logical retail map filename (e.g. `XMP29U2.MAP`).
    pub file: String,
    /// Localized display name from the catalog's PKT/CSF entries.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct IndexedName {
    pub index: u32,
    pub name: String,
}

/// One `Side=` value and what the skirmish country menu shows for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeCountry {
    /// The Country array index `Side=` takes.
    pub index: u32,
    /// The Country's ID as `[Countries]` lists it.
    pub name: String,
    /// Its `UIName=` through the game's string table, as the menu draws it
    /// (`country_label`); empty when the table has no such label.
    pub label: String,
    /// Its `[Sides]` index after any `Side=` override; null when unbound.
    pub side: Option<u8>,
    /// Whether the skirmish menu offers it (`country_choices`, 4E3A00):
    /// `Multiplay=yes`, a `UIName=`, and an Ares `ListIndex` of 0 or more.
    pub selectable: bool,
}

/// The physical identity and start capacity of a launcher's map, read
/// exactly as an external network launch loads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpawnMapIdentity {
    pub map: ProbeMap,
    pub start_waypoints: i32,
}

pub(crate) fn spawn_map_identity(
    root: &Path,
    path: &str,
    assets: &AssetManager,
) -> Result<SpawnMapIdentity> {
    let loaded = crate::map::source::load_network_map_ini(root, path, assets)
        .with_context(|| format!("cannot load map {path}"))?;
    let (byte_length, source_sha256) = loaded
        .source
        .physical_identity()
        .context("map has no physical source")?;
    let file = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .context("map has no file name")?
        .to_owned();
    Ok(SpawnMapIdentity {
        map: ProbeMap {
            file,
            byte_length,
            digest: crate::app::scenario_catalog::network_map_digest(&loaded.ini),
            source_sha256: source_sha256.to_owned(),
            effective_digest: crate::map::source::effective_network_map_digest(
                &loaded.ini,
                false,
                false,
            ),
        },
        start_waypoints: crate::map::waypoints::skirmish_player_capacity(&loaded.ini),
    })
}

pub(crate) fn build_identity() -> BuildIdentity {
    BuildIdentity {
        package_version: env!("CARGO_PKG_VERSION").to_owned(),
        network_build: env!("VERA20K_NETWORK_BUILD").to_owned(),
        phobos: crate::rules::PHOBOS_ENABLED,
        // Every build carries NPatch; the game's data decides whether it plays.
        npatch: true,
        target: if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
            "wasm32"
        } else {
            std::env::consts::OS
        },
        commit: Some(env!("VERA20K_BUILD_COMMIT"))
            .filter(|commit| !commit.is_empty())
            .map(str::to_owned),
    }
}

/// Mount the same sources for probes that need just one INI and for probes
/// that also need the processed rules, country list and shell projection.
pub(crate) fn open_probe_assets(
    config: &crate::util::config::GameConfig,
    media_archive_mode: MediaArchiveMode,
    active_mod: Option<&crate::app::mods::ActiveMod>,
    ares_setting: crate::util::ares_launch::AresSetting,
    kratos_setting: crate::util::kratos_launch::KratosSetting,
    phobos_setting: crate::util::phobos_launch::PhobosSetting,
) -> Result<(AssetManager, crate::assets::mod_definition::ResourceConfig)> {
    let (resources, ares_setting, kratos_setting, phobos_setting) = crate::app::mods::resources_for(
        active_mod,
        &config.ini,
        media_archive_mode,
        ares_setting,
        kratos_setting,
        phobos_setting,
    )
    .map_err(anyhow::Error::msg)?;
    // The probe loads what the same start would: VERA.INI's NPatch setting
    // decides the features and fixes in the sources it reports.
    let npatch_setting = existing_profile(config.paths.settings_dir()).npatch();
    let mut assets = AssetManager::with_mod_and_ares(
        &config.paths.ra2_dir,
        resources.mod_folder.as_deref(),
        media_archive_mode,
        ares_setting,
        &resources.archives,
    )
    .and_then(|assets| assets.with_resource_config(&resources))
    .context("could not load the game archives")?;
    assets.set_kratos_setting(kratos_setting);
    assets.set_npatch_setting(npatch_setting);
    assets.set_phobos_setting(phobos_setting);
    Ok((assets, resources))
}

/// The process sources startup loads (config INI roots, personal rules,
/// neutral archives) from the game folder and the selected `active_mod`, with the
/// startup Rules and shell projection their first load returns
/// (`ProcessAssets::initialize_sources_if_needed`). `load_audio_index` reads
/// the audio bag's index too, as startup does; it costs a hash of the bag.
pub(crate) fn load_process_sources(
    config: &crate::util::config::GameConfig,
    personal_rules: crate::rules::personal_rules::PersonalRules,
    media_archive_mode: MediaArchiveMode,
    active_mod: Option<crate::app::mods::ActiveMod>,
    ares_setting: crate::util::ares_launch::AresSetting,
    kratos_setting: crate::util::kratos_launch::KratosSetting,
    phobos_setting: crate::util::phobos_launch::PhobosSetting,
    load_audio_index: bool,
) -> Result<(
    ProcessAssets,
    Option<crate::rules::ruleset::RuleSet>,
    Option<crate::rules::ini_parser::IniFile>,
)> {
    let (mut assets, resources) = open_probe_assets(
        config,
        media_archive_mode,
        active_mod.as_ref(),
        ares_setting,
        kratos_setting,
        phobos_setting,
    )?;
    let mut process = ProcessAssets::new(media_archive_mode, load_audio_index)
        .with_resources(resources)
        .with_mod_name(active_mod.map(|active| active.folder))
        .with_personal_rules(personal_rules)
        .with_ares_setting(assets.ares_setting())
        .with_kratos_setting(assets.kratos_setting())
        .with_npatch_setting(assets.npatch_setting())
        .with_phobos_setting(assets.phobos_setting());
    // Startup reads this game's INIs as its launch does
    // (`rules::ares_switch::ares_way`); a caller that plays the game says so
    // after (`AssetManager::open_for_play`).
    let (startup_rules, projection) = {
        let _ares_way = crate::rules::ares_switch::read_ares_way(assets.ships_ares());
        process.initialize_sources_if_needed(&assets)
    }
    .map_err(anyhow::Error::msg)
    .context("could not load the retail rules")?;
    // Startup registers neutral archives and (in YR mode) loose .yro map packs
    // before any match computes its agreement or resolves official retail maps.
    let _ = assets.register_neutral_archives();
    if !crate::util::ra2_launch::enabled() {
        let _ = crate::map::scenario_sources::register_loose_yro_archives(
            &config.paths.ra2_dir,
            &mut assets,
        );
    }
    process.return_from_loading(assets);
    Ok((process, startup_rules, projection))
}

/// Load the process sources as startup does ([`load_process_sources`]) and
/// report them; `map` is a path to the launcher's map file, `active_mod`
/// the mod the launch would read (`mods::launch_mod`), and `room` an online
/// room whose agreement the report adds.
pub(crate) fn probe(
    config: &crate::util::config::GameConfig,
    personal_rules: crate::rules::personal_rules::PersonalRules,
    media_archive_mode: MediaArchiveMode,
    map: Option<&str>,
    active_mod: Option<crate::app::mods::ActiveMod>,
    ares_setting: crate::util::ares_launch::AresSetting,
    kratos_setting: crate::util::kratos_launch::KratosSetting,
    phobos_setting: crate::util::phobos_launch::PhobosSetting,
    room: Option<ProbeRoomInput<'_>>,
) -> Result<ProbeReport> {
    let root = &config.paths.ra2_dir;
    // The installation's bots, with the digests a launch names them by
    // (RFC 0001 6j).
    crate::bot_files::set_bots_dir(Some(config.paths.bots_dir()));
    let bots = crate::bot_files::list()
        .into_iter()
        .map(|bot| ProbeBot {
            file: bot.file,
            sha256: bot.sha256,
        })
        .collect();
    let (mut process, mut startup_rules, projection) = load_process_sources(
        config,
        personal_rules,
        media_archive_mode,
        active_mod,
        ares_setting,
        kratos_setting,
        phobos_setting,
        true,
    )?;
    let assets = process.manager().context("retail sources missing")?;
    assets.open_for_play();
    let modes = match crate::skirmish_modes::skirmish_modes_from_assets(assets) {
        Ok(modes) => modes,
        Err(error) if assets.client_install().is_some() => {
            log::warn!("No Skirmish modes for this campaign probe: {error}");
            Vec::new()
        }
        Err(error) => return Err(error.into()),
    };
    let default_skirmish_mode = crate::skirmish_modes::default_skirmish_mode(&modes);
    let default_mode = match default_skirmish_mode {
        Some(mode) => mode.override_file.as_str(),
        None if assets.client_install().is_some() => "",
        None => anyhow::bail!("the selected mode catalog has no Skirmish game mode"),
    };
    let (rules_digest, rules_parts, game_modes) =
        probe_mode_rules(&mut process, default_mode, &modes)
            .map_err(anyhow::Error::msg)
            .context("could not digest the launch rules")?;
    // The Session Country array and PrepareSession's Country bodies, as the
    // shell reads them before a multiplayer start; the digested sources do
    // not change.
    process.read_multiplayer_country(&crate::rules::ini_parser::IniFile::empty(), -1);
    process.refresh_multiplayer_country_bodies();
    // The shell projects those bodies into its Rules before it builds the
    // country menu (`prepare_multiplayer_settings`); the probe does the same.
    if let Some(rules) = startup_rules.as_mut() {
        process.project_multiplayer_countries(rules);
    }
    let csf =
        crate::app::loading::init::load_csf(process.manager().context("retail sources missing")?)?;
    let countries = country_catalog(
        process.multiplayer_countries().map(|(id, _)| id),
        startup_rules.as_ref(),
        &csf,
        process.reads_ares_way(),
    );
    let schemes = probe_color_schemes(startup_rules.as_ref(), projection.as_ref());
    let color_mode = startup_rules
        .as_ref()
        .map(crate::rules::ruleset::RuleSet::skirmish_colors)
        .unwrap_or_default();
    let colors = color_names(&schemes, color_mode);
    let map = map
        .map(|path| {
            spawn_map_identity(
                root,
                path,
                process.manager().context("retail sources missing")?,
            )
        })
        .transpose()?;
    process.refresh_campaigns_if_available();
    // MapSelect keys its stages by the player's side; a campaign's side is
    // the one whose stages hold its first mission.
    let sides: Vec<String> = startup_rules
        .as_ref()
        .map(|rules| {
            (0..=u8::MAX)
                .map_while(|index| rules.side_name(crate::rules::ruleset::SideIdx(index)))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let campaigns = campaign_catalog(root, &process, &sides, &csf)?;
    let quick_match_maps = default_skirmish_mode
        .map(|mode| {
            crate::map::scenario_sources::official_duel_pkt_maps(
                process.manager().expect("retail sources present"),
                mode,
                Some(&csf),
            )
            .into_iter()
            .map(|(file, name)| {
                let name = crate::app::scenario_catalog::network_map_title(&name, &file);
                ProbeQuickMatchMap { file, name }
            })
            .collect()
        })
        .unwrap_or_default();
    // Last: the room's official rules replace the sources read above.
    let room = room
        .map(|input| room_agreement(config, &mut process, input))
        .transpose()?;
    Ok(ProbeReport {
        version: crate::app::network_build_version(),
        build_identity: build_identity(),
        replay_version: crate::sim::replay::REPLAY_VERSION,
        rules_digest,
        rules_parts,
        game_modes,
        max_start_waypoints: map.as_ref().map(|map| map.start_waypoints),
        map: map.map(|map| map.map),
        countries,
        colors,
        campaigns,
        quick_match_maps,
        generate_map: true,
        max_offline_houses: crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT as u8,
        shared_starts: true,
        cooperative_shared_starts: true,
        spectators_alone: true,
        house_bots: true,
        bots,
        start_probe: true,
        art_check: true,
        room,
    })
}

/// Start with the same personal rules as an offline launch. As in network
/// startup, switch to shared rules before reporting the network agreement.
fn probe_mode_rules(
    process: &mut ProcessAssets,
    default_mode: &str,
    modes: &[crate::skirmish_modes::SkirmishGameMode],
) -> Result<(String, RulesParts, Vec<ProbeGameMode>), String> {
    let files: Vec<&str> = std::iter::once(default_mode)
        .chain(modes.iter().map(|mode| mode.override_file.as_str()))
        .collect();
    let network =
        super::spawn_launch::unhosted_network_rules(process.personal_rules()).personal_rules()?;
    let offline = (&network != process.personal_rules())
        .then(|| process.multiplayer_rules_digests(&files[1..]))
        .transpose()?;
    process.use_personal_rules(network);
    let digests = process.multiplayer_rules_digests(&files)?;
    let offline = offline.unwrap_or_else(|| digests[1..].to_vec());
    let mut network = digests
        .into_iter()
        .zip(process.multiplayer_rules_parts(&files)?);
    let (rules_digest, rules_parts) = network.next().ok_or("no default mode")?;
    let game_modes = modes
        .iter()
        .zip(network)
        .zip(offline)
        .map(
            |((mode, (rules_digest, rules_parts)), offline_rules_digest)| ProbeGameMode {
                id: mode.id,
                rules_digest,
                offline_rules_digest,
                rules_parts,
            },
        )
        .collect();
    Ok((rules_digest, rules_parts, game_modes))
}

/// The agreement an in-game player of `input`'s room reports, from the
/// room's launch as that player's game installs it: its mode, computer
/// players and host rules, under the official ruleset the lobby pinned.
/// The ruleset comes from this installation or `OfficialRules`, else from
/// `--service-url`, which then keeps it in `OfficialRules` for the launch.
fn room_agreement(
    config: &crate::util::config::GameConfig,
    process: &mut ProcessAssets,
    input: ProbeRoomInput<'_>,
) -> Result<ProbeRoom> {
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
    let room = input.room;
    let mut launch = room.launch.clone();
    if room.map_name().is_none() {
        // A random map plays the file the launcher generated, under that
        // file's own name (`SpawnRoom::map_name`).
        launch.selected_map_file = Some("spawnmap.ini".into());
    }
    let mode = launch.mode.override_file.clone();
    let mut session = MatchSession::default();
    crate::app::shell_network_setup::accept_external_session(
        &mut session,
        launch,
        NetworkReturnContext::Wol,
    )?;
    let pin = &room.official_ruleset;
    let cache = crate::app::spawn_room::official_rules_cache(Some(config));
    if !crate::app::spawn_room::take_official_rules(
        &mut session,
        process,
        cache.as_deref(),
        pin.clone(),
    )? {
        let service_url = input.service_url.with_context(|| {
            format!(
                "this installation lacks official rules {}: --service-url fetches them",
                pin.version
            )
        })?;
        crate::app::spawn_room::download_official_rules(service_url, pin, &mode, cache.as_deref())?;
        // The launched game never downloads: it plays what the cache keeps,
        // so the probe reports those files or nothing.
        anyhow::ensure!(
            crate::app::spawn_room::take_official_rules(
                &mut session,
                process,
                cache.as_deref(),
                pin.clone(),
            )?,
            "could not keep official rules {} for the game in its OfficialRules folder",
            pin.version
        );
    }
    let agreement = agreement::local(
        &crate::app::network_build_version(),
        Some(config),
        &session,
        process,
    )?;
    Ok(ProbeRoom {
        rules_digest: agreement.rules_digest,
        official_rules_version: pin.version.clone(),
        official_rules_digest: pin.source_sha256.clone(),
    })
}

/// Each registered Country up to the largest index `Side=` admits, with the
/// label, side and menu eligibility the skirmish shell's catalog gives it.
/// `countries` is the process registry's order, which is the index `Side=`
/// addresses; `rules` holds that registry's projected Country bodies, and
/// `ares` is whether the game is read the Ares way.
fn country_catalog<'a>(
    countries: impl Iterator<Item = &'a str>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    csf: &CsfFile,
    ares: bool,
) -> Vec<ProbeCountry> {
    use crate::ui::skirmish_shell::{SkirmishComboItem, SkirmishCountryChoice};
    let offered: Vec<u16> = rules
        .map(crate::ui::skirmish_shell::country_choices)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| match item {
            SkirmishComboItem::Country(SkirmishCountryChoice::Country(country)) => {
                Some(country.raw_index())
            }
            _ => None,
        })
        .collect();
    let max_country = max_spawn_country_index(ares);
    countries
        .enumerate()
        .take_while(|(index, _)| *index <= max_country as usize)
        .map(|(index, id)| ProbeCountry {
            index: index as u32,
            name: id.to_owned(),
            label: rules
                .and_then(|rules| rules.country_display_name_sources(id).0)
                .and_then(|key| csf.get(key))
                .unwrap_or_default()
                .to_owned(),
            side: rules
                .and_then(|rules| rules.country_side_index(id))
                .map(|side| side.0),
            selectable: offered.contains(&(index as u16)),
        })
        .collect()
}

/// The process campaign registry with each entry's presentation fields: the
/// same selection of the BATTLEMD/MISSIONMD/MAPSELMD file the INI roots name,
/// and `ra2md.csf`, that the campaign startup and loading screen use.
fn campaign_catalog(
    root: &Path,
    process: &ProcessAssets,
    sides: &[String],
    csf: &CsfFile,
) -> Result<Vec<ProbeCampaign>> {
    let select = |name| {
        let assets = process.manager()?;
        crate::rules::retail_sources::select_ini(assets, name).ok()
    };
    let missions = process
        .manager()
        .and_then(|assets| select(assets.ini_roots().mission()));
    // The restate's own lookup; the probe leaves out its error text.
    let briefing = |scenario: &str| {
        missions
            .as_ref()
            .and_then(|missions| {
                crate::rules::campaign_loading::briefing_key(&missions.ini, scenario)
            })
            .and_then(|key| csf.get(&key).map(str::to_owned))
            .unwrap_or_default()
    };
    // These are individual launcher choices; following an unrelated retail
    // MAPSEL chain would advertise missions the author did not list here.
    if let Some(rows) = process.client_campaigns() {
        return Ok(rows
            .iter()
            .filter(|row| row.enabled)
            .map(|row| {
                let title = csf
                    .get(&row.description)
                    .unwrap_or(&row.description)
                    .to_owned();
                ProbeCampaign {
                    id: row.id.clone(),
                    scenario: row.scenario.clone(),
                    description: title.clone(),
                    name: title.clone(),
                    debug_only: false,
                    missions: vec![ProbeMission {
                        scenario: row.scenario.clone(),
                        name: title,
                        briefing: briefing(&row.scenario),
                    }],
                }
            })
            .collect());
    }
    let Some(registry) = process.campaigns() else {
        return Ok(Vec::new());
    };
    let assets = process.manager().context("retail sources missing")?;
    let roots = assets.ini_roots();
    let battles = select(roots.battle());
    let mapsel = select(roots.mapsel());
    Ok(registry
        .iter()
        .map(|campaign| {
            let section = battles.as_ref().and_then(|b| b.ini.section(campaign.id()));
            let description = section
                .map(|s| s.read_string("Description", "", 128))
                .unwrap_or_default();
            let mission_name = |scenario: &str| {
                missions.as_ref().map_or_else(String::new, |missions| {
                    let mut names =
                        crate::rules::campaign_loading::CampaignScenarioNames::default();
                    names.apply_ini(&missions.ini, scenario, csf);
                    String::from_utf16_lossy(names.name_units())
                })
            };
            let chain = mission_chain(
                root,
                assets,
                mapsel.as_ref().map(|m| &m.ini),
                sides,
                campaign.scenario(),
            )
            .into_iter()
            .map(|scenario| ProbeMission {
                name: mission_name(&scenario),
                briefing: briefing(&scenario),
                scenario,
            })
            .collect();
            ProbeCampaign {
                id: campaign.id().to_owned(),
                scenario: campaign.scenario().to_owned(),
                name: mission_name(campaign.scenario()),
                missions: chain,
                description: csf
                    .get(&description)
                    .map_or(description.clone(), str::to_owned),
                debug_only: section.is_some_and(|s| s.read_bool("DebugOnly", false)),
            }
        })
        .collect())
}

/// Victory's continuation from `first` (`take_campaign_victory`): stop after a
/// `OneTimeOnly` or `EndOfGame` mission, else follow MapSelect's pick. The
/// probe has no running match, so `Global0`'s `AltNextScenario` is not taken.
fn mission_chain(
    root: &Path,
    assets: &AssetManager,
    mapsel: Option<&crate::rules::ini_parser::IniFile>,
    sides: &[String],
    first: &str,
) -> Vec<String> {
    use crate::app::campaign_victory::{MapSelectPick, map_select, map_select_stage_of};
    let side = mapsel.and_then(|mapsel| {
        sides
            .iter()
            .find(|side| map_select_stage_of(mapsel, side, first).is_some())
    });
    let mut stage = side
        .and_then(|side| mapsel.and_then(|mapsel| map_select_stage_of(mapsel, side, first)))
        .unwrap_or(0);
    let mut chain = Vec::new();
    let mut current = first.to_ascii_uppercase();
    // A name campaign startup refuses (`match_bootstrap::prepare_campaign_scenario`)
    // is no mission, and is never handed to the file system here either.
    while chain.len() < MAX_CAMPAIGN_MISSIONS
        && !chain.contains(&current)
        && crate::map::source::is_logical_name(&current)
    {
        chain.push(current.clone());
        let Ok(map) =
            crate::map::source::load_map_ini_by_name_or_path_with_assets(root, &current, assets)
        else {
            break;
        };
        let basic = crate::map::basic::parse_basic_section(&map.ini);
        if basic.one_time_only.unwrap_or(false) || basic.end_of_game.unwrap_or(false) {
            break;
        }
        let skip = basic.skip_map_select.unwrap_or(false);
        let next = basic.next_scenario.unwrap_or_default();
        match map_select(
            mapsel,
            side.map(String::as_str),
            &current,
            skip.then_some((stage, next.as_str())),
        ) {
            MapSelectPick::Next {
                scenario,
                stage: picked,
            } if !scenario.is_empty() => {
                stage = picked;
                current = scenario.to_ascii_uppercase();
            }
            _ => break,
        }
    }
    chain
}

/// The `[Colors]` entries the colours are named from: the startup rules'
/// list, which holds the built-in extra lobby colours the section leaves out
/// (`SkirmishColorMode::from_ini`), or the projection's own section without
/// rules.
fn probe_color_schemes(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    projection: Option<&crate::rules::ini_parser::IniFile>,
) -> Vec<crate::rules::color_scheme::ColorSchemeEntry> {
    match rules {
        Some(rules) => rules.color_schemes.clone(),
        None => projection
            .map(crate::rules::color_scheme::parse_color_schemes)
            .unwrap_or_default(),
    }
}

/// Each `Color=` priority this build admits and the `[Colors]` entry it
/// selects (`Game_GetLinkedColor`): YR's eight, then VERA's extra colours the
/// rules list.
fn color_names(
    schemes: &[crate::rules::color_scheme::ColorSchemeEntry],
    mode: crate::rules::skirmish_colors::SkirmishColorMode,
) -> Vec<IndexedName> {
    mode.lobby_priorities()
        .map(i32::from)
        .filter_map(|priority| {
            let entry = mode.entry_for_priority(priority);
            schemes.get(entry).map(|scheme| IndexedName {
                index: priority as u32,
                name: scheme.name.clone(),
            })
        })
        .collect()
}

/// Desktop `--probe [--ra2-dir DIR] [--map PATH]`: the game folder comes from
/// VERA.INI as for play unless `--ra2-dir` names one, the mod from
/// VERA.INI unless `--mod` or `--no-mod` chooses, the Ares and Phobos settings
/// from VERA.INI unless `--ares` or `--phobos` names the one spawn.ini will,
/// and the interface language from VERA.INI or the system locale unless
/// `--lang` names one.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn run_desktop(
    ra2_dir: Option<&Path>,
    map: Option<&Path>,
    mod_switch: Option<&crate::app::mods::ModSwitch>,
    ares: Option<crate::util::ares_launch::AresSetting>,
    phobos: Option<crate::util::phobos_launch::PhobosSetting>,
    room: Option<&Path>,
    service_url: Option<&str>,
    lang: Option<&str>,
) -> Result<ProbeReport> {
    let room = room
        .map(crate::app::spawn_room::SpawnRoom::read)
        .transpose()?;
    let service_url = service_url
        .map(crate::app::frontend::spawn_ini::service_origin)
        .transpose()?;
    let (config, profile) = desktop_config(
        ra2_dir,
        lang,
        room.as_ref().map(|room| room.official_ruleset.is_ra2()),
    )?;
    let ares = ares.unwrap_or(profile.ares());
    let phobos = phobos.unwrap_or(profile.phobos());
    let map = map.map(resolve_probe_map_arg).transpose()?;
    probe(
        &config,
        profile.personal_rules(),
        crate::app::frontend::startup_options::RetailStartupOptions::default().media_archive_mode,
        map.as_deref(),
        crate::app::mods::launch_mod(&config.paths, mod_switch).map_err(anyhow::Error::msg)?,
        ares,
        profile.kratos(),
        phobos,
        room.as_ref().map(|room| ProbeRoomInput {
            room,
            service_url: service_url.as_deref(),
        }),
    )
}

/// `vera20k --probe --start <spawn.ini>` (docs/en/spawn.md, "Start probe"):
/// what the launch file's match start would certify on this installation.
/// The launch file is read as its launch reads it, before the game opens, so
/// its `[Settings] Ares=` and `Phobos=` win over `ares` and `phobos` as they
/// do at start.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn run_desktop_start(
    ra2_dir: Option<&Path>,
    spawn: &Path,
    mod_switch: Option<&crate::app::mods::ModSwitch>,
    ares: Option<crate::util::ares_launch::AresSetting>,
    phobos: Option<crate::util::phobos_launch::PhobosSetting>,
) -> Result<crate::app::start_probe::StartReport> {
    let request = crate::app::frontend::spawn_ini::SpawnRequest::read_preview(spawn)?;
    let (config, profile) = desktop_config(ra2_dir, None, request.room_ra2_mode())?;
    let active_mod =
        crate::app::mods::launch_mod(&config.paths, mod_switch).map_err(anyhow::Error::msg)?;
    start_probe(&config, &profile, active_mod, ares, phobos, request)
}

/// `vera20k --probe --art-check` (docs/en/spawn.md, "Art check").
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn run_desktop_art_check(
    ra2_dir: Option<&Path>,
    mod_switch: Option<&crate::app::mods::ModSwitch>,
    ares: Option<crate::util::ares_launch::AresSetting>,
    phobos: Option<crate::util::phobos_launch::PhobosSetting>,
) -> Result<crate::app::start_probe::ArtReport> {
    let (config, profile) = desktop_config(ra2_dir, None, None)?;
    let active_mod =
        crate::app::mods::launch_mod(&config.paths, mod_switch).map_err(anyhow::Error::msg)?;
    art_probe(&config, &profile, active_mod, ares, phobos)
}

/// The configuration a desktop probe reads: VERA.INI's, or with `ra2_dir`
/// as its game folder, with RA2 mode and the interface language as startup takes them
/// (`initialize.rs`), before mod checks and CSF loading so `load_csf` layers
/// the chosen language file over retail strings. `room_ra2` is an online
/// room's pin, which overrides the profile's RA2 mode.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn desktop_config(
    ra2_dir: Option<&Path>,
    lang: Option<&str>,
    room_ra2: Option<bool>,
) -> Result<(
    crate::util::config::GameConfig,
    crate::app::persistence::options_profile::RetailOptionsProfile,
)> {
    let ra2_dir = ra2_dir
        .map(|directory| {
            directory
                .canonicalize()
                .with_context(|| format!("retail directory {}", directory.display()))
        })
        .transpose()?;
    let mut config = crate::util::config::GameConfig::load_with_game(ra2_dir.as_deref())?;
    let profile = existing_profile(config.paths.settings_dir());
    init_probe_language(config.paths.settings_dir(), &profile, lang);
    match room_ra2 {
        Some(ra2) => config.force_ra2_mode(ra2),
        None => config.use_ra2_mode(profile.ra2_mode()),
    }
    Ok((config, profile))
}

/// The process a start probe or an art check reads: the sources startup
/// loads ([`load_process_sources`]) for `active_mod`, `ares` and `phobos`,
/// opened for play as [`probe`] opens them.
fn play_process(
    config: &crate::util::config::GameConfig,
    profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    active_mod: Option<crate::app::mods::ActiveMod>,
    ares: crate::util::ares_launch::AresSetting,
    phobos: crate::util::phobos_launch::PhobosSetting,
) -> Result<ProcessAssets> {
    crate::bot_files::set_bots_dir(Some(config.paths.bots_dir()));
    let (process, _, _) = load_process_sources(
        config,
        profile.personal_rules(),
        crate::app::frontend::startup_options::RetailStartupOptions::default().media_archive_mode,
        active_mod,
        ares,
        profile.kratos(),
        phobos,
        true,
    )?;
    process
        .manager()
        .context("retail sources missing")?
        .open_for_play();
    Ok(process)
}

/// The start probe of `request` on the desktop and in the browser
/// (`app::start_probe::start_report`): the launch's `[Settings] Ares=` and
/// `Phobos=`, else `ares` and `phobos`, else the profile's.
pub(crate) fn start_probe(
    config: &crate::util::config::GameConfig,
    profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    active_mod: Option<crate::app::mods::ActiveMod>,
    ares: Option<crate::util::ares_launch::AresSetting>,
    phobos: Option<crate::util::phobos_launch::PhobosSetting>,
    request: crate::app::frontend::spawn_ini::SpawnRequest,
) -> Result<crate::app::start_probe::StartReport> {
    let ares = request.ares_setting.or(ares).unwrap_or(profile.ares());
    let phobos = request
        .phobos_setting
        .or(phobos)
        .unwrap_or(profile.phobos());
    let mut process = play_process(config, profile, active_mod, ares, phobos)?;
    crate::app::start_probe::start_report(config, &mut process, request)
}

/// The art check on the desktop and in the browser
/// (`app::start_probe::art_check`).
pub(crate) fn art_probe(
    config: &crate::util::config::GameConfig,
    profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    active_mod: Option<crate::app::mods::ActiveMod>,
    ares: Option<crate::util::ares_launch::AresSetting>,
    phobos: Option<crate::util::phobos_launch::PhobosSetting>,
) -> Result<crate::app::start_probe::ArtReport> {
    let mut process = play_process(
        config,
        profile,
        active_mod,
        ares.unwrap_or(profile.ares()),
        phobos.unwrap_or(profile.phobos()),
    )?;
    crate::app::start_probe::art_check(&mut process)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn resolve_probe_map_arg(path: &Path) -> Result<String> {
    if crate::util::file_system::is_file(path) {
        return std::path::absolute(path)?
            .to_str()
            .map(str::to_owned)
            .context("map path is not UTF-8");
    }
    // A bare logical map name (e.g. a retail MIX map such as `XMP03T4.MAP`)
    // resolves from the retail folder and MIX archives once assets open. Never
    // fall back for `spawnmap.ini`, which is always a client-staged file.
    if let Some(name) = path.to_str()
        && !name.contains(['/', '\\'])
        && !name.eq_ignore_ascii_case("spawnmap.ini")
        && crate::map::source::is_logical_name(name)
    {
        return Ok(name.to_owned());
    }
    anyhow::bail!("map not found: {}", path.display());
}

/// Initialize the i18n catalog for a probe using an explicit `--lang` tag
/// first, then VERA.INI's `[VERA] Language=`, then the system locale.
///
/// An explicit `--lang` matches exact installed tags first (including
/// `qps-ploc`), then resolves BCP-47 script/region/POSIX tags against
/// available languages via [`crate::i18n::best_match`], falling back to `"en"`
/// (base retail strings) rather than an unrelated OS locale when unknown.
pub(crate) fn init_probe_language(
    settings_dir: &Path,
    profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    override_lang: Option<&str>,
) -> String {
    // A reused Wasm instance could still have developer string-key display
    // enabled from an earlier session; a probe always reports display text.
    crate::i18n::set_show_string_keys(false);
    let Some(raw) = override_lang.map(str::trim).filter(|tag| !tag.is_empty()) else {
        return crate::i18n::init(Some(settings_dir), profile.language());
    };
    let active = crate::i18n::init(Some(settings_dir), Some(raw));
    if active.eq_ignore_ascii_case(raw) {
        return active;
    }
    let choices = crate::i18n::choices();
    let tags: Vec<&str> = choices.iter().map(|choice| choice.tag.as_str()).collect();
    let target = crate::i18n::best_match(&tags, std::iter::once(raw))
        .map(|index| tags[index])
        .unwrap_or("en");
    if !active.eq_ignore_ascii_case(target) {
        crate::i18n::select(target);
    }
    crate::i18n::selected_language()
}

/// The options the normal startup and the launcher's probes play.
pub(crate) fn existing_profile(
    settings_dir: &Path,
) -> crate::app::persistence::options_profile::RetailOptionsProfile {
    crate::app::persistence::options_profile::RetailOptionsLoad::from_settings(
        settings_dir,
        &Default::default(),
    )
    .retained_profile
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::rules::color_scheme::ColorSchemeEntry;
    use crate::rules::skirmish_colors::SkirmishColorMode;

    fn schemes(count: usize) -> Vec<ColorSchemeEntry> {
        (0..count)
            .map(|index| ColorSchemeEntry {
                name: format!("C{index}"),
                hsv: [0; 3],
            })
            .collect()
    }

    fn agreed_ini_of(directory: &Path) -> crate::app::rules_parts::AgreedIni {
        let profile = existing_profile(directory);
        crate::app::rules_parts::agreed_ini(
            profile.ares(),
            profile.kratos(),
            profile.npatch(),
            profile.phobos(),
            profile.ra2_mode(),
            &profile.personal_rules(),
        )
    }

    /// The rules parts' `ini` values are what a launcher writes into its
    /// player's VERA.INI to play a host's game: written back, they read as
    /// the same settings, and the probe's rules play them.
    #[test]
    fn agreed_ini_values_read_back_as_the_settings_they_name() {
        use crate::map::source::test_support::TestDirectory;

        let host = TestDirectory::new("agreed-ini-host");
        let guest = TestDirectory::new("agreed-ini-guest");
        host.write(
            "VERA.INI",
            b"[VERA]\nAres=yes\nKratos=on\nNPatch=On\nTerrainDeformation=true\nSuperweaponLimit=7\nFixOriginalBugs=yes\nUnitRebalance=yes\nWasmBudget=5000\n",
        );
        let ini = agreed_ini_of(host.path());
        assert_eq!(
            serde_json::to_string(&ini).unwrap(),
            r#"{"VERA":{"Ares":"On","FixOriginalBugs":"yes","Kratos":"On","NPatch":"On","Phobos":"Auto","RA2Mode":"no","SuperweaponLimit":"7","TerrainDeformation":"yes","UnitRebalance":"yes","WasmBudget":"5000"}}"#
        );
        let written: String = ini["VERA"]
            .iter()
            .map(|(key, value)| format!("{key}={value}\n"))
            .collect();
        guest.write(
            "VERA.INI",
            format!("[VERA]\nFullScreen=yes\n{written}").as_bytes(),
        );
        assert_eq!(agreed_ini_of(guest.path()), ini);
        let played = existing_profile(guest.path()).personal_rules();
        assert_eq!(played.wasm_budget(), 5000);
        assert!(played.fix_original_bugs());
        assert!(played.unit_rebalance());
    }

    #[test]
    fn skirmish_probe_matches_each_offline_mode_without_changing_network_rules() {
        let dir = crate::assets::asset_manager::test_support::audio_test_install("offline-probe");
        for (name, text) in [
            ("rulesmd.ini", "[General]\nBuildSpeed=.7\n"),
            ("artmd.ini", "[UNIT]\nVoxel=yes\n"),
            ("aimd.ini", "[AI]\nValue=1\n"),
            ("MPBattleMD.ini", "[General]\nMaximumCheerRate=12\n"),
            ("MPFreeForAllMD.ini", "[General]\nMaximumCheerRate=10\n"),
        ] {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let modes = &crate::skirmish_modes::stock_skirmish_modes()[..2];
        let read = |settings: &str| {
            std::fs::write(
                dir.path().join("VERA.INI"),
                format!("[VERA]\nWasmBudget=5000\n{settings}"),
            )
            .unwrap();
            let own = existing_profile(dir.path()).personal_rules();
            let assets = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
            let mut process =
                ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false).with_personal_rules(own);
            process.initialize_sources_if_needed(&assets).unwrap();
            process.return_from_loading(assets);
            let (default, _, rows) =
                probe_mode_rules(&mut process, &modes[0].override_file, modes).unwrap();
            assert_eq!(default, rows[0].rules_digest);
            assert_eq!(
                process
                    .native_rules()
                    .unwrap()
                    .personal_rules()
                    .wasm_budget(),
                5000
            );
            process.use_own_personal_rules();
            for (mode, row) in modes.iter().zip(&rows) {
                assert_eq!(
                    row.offline_rules_digest,
                    process
                        .multiplayer_rules_digest(&mode.override_file)
                        .unwrap()
                );
            }
            rows
        };
        let baseline = read("");
        assert_ne!(baseline[0].rules_digest, baseline[1].rules_digest);
        assert!(
            baseline
                .iter()
                .all(|row| row.offline_rules_digest == row.rules_digest)
        );
        assert_eq!(read("PerFactoryQueues=yes\n"), baseline);
        assert_eq!(read("OriginalAI=yes\n"), baseline);
        for settings in [
            "ExperimentalMaster=yes\nPerFactoryQueues=yes\n",
            "BuildingProductionQueue=yes\n",
            "RetailPathfinding=yes\n",
            "SuperweaponLimits=Test=2\n",
            "AutomationAllowed=yes\n",
            "DropshipLoadout=yes\n",
        ] {
            let rows = read(settings);
            for (row, base) in rows.iter().zip(&baseline) {
                assert_eq!(row.rules_digest, base.rules_digest, "{settings}");
                assert_eq!(row.rules_parts, base.rules_parts, "{settings}");
                assert_ne!(row.offline_rules_digest, base.rules_digest, "{settings}");
            }
        }
    }

    #[test]
    fn a_campaign_name_that_is_no_map_name_is_no_mission() {
        let root = crate::map::source::test_support::TestDirectory::new("probe-mission-name");
        let assets = AssetManager::from_loose_root_for_test(root.path());
        for name in [r"\\host\share\A.MAP", "../A.MAP"] {
            let chain = mission_chain(root.path(), &assets, None, &[], name);
            assert!(chain.is_empty(), "{name}");
        }
    }

    #[test]
    fn vanilla_colors_are_the_eight_priorities_through_the_linked_color_table() {
        let colors = color_names(&schemes(20), SkirmishColorMode::VANILLA);
        let names: Vec<_> = colors.iter().map(|c| (c.index, c.name.as_str())).collect();
        // PRIORITY_TO_SCHEME_INDEX [3,11,21,29,13,25,17,15] halved.
        assert_eq!(
            names,
            [
                (0, "C1"),
                (1, "C5"),
                (2, "C10"),
                (3, "C14"),
                (4, "C6"),
                (5, "C12"),
                (6, "C8"),
                (7, "C7")
            ]
        );
    }

    #[test]
    fn vanilla_colors_go_on_with_the_extra_lobby_colours_past_the_observers() {
        let colors = color_names(
            &schemes(40),
            SkirmishColorMode::with_extra_entries(&[30, 31]),
        );
        let extras: Vec<_> = colors
            .iter()
            .skip(8)
            .map(|c| (c.index, c.name.as_str()))
            .collect();
        assert_eq!(extras, [(9, "C30"), (10, "C31")]);
    }

    #[test]
    fn report_serializes_the_documented_shape() {
        let report = ProbeReport {
            version: "v".into(),
            build_identity: build_identity(),
            replay_version: crate::sim::replay::REPLAY_VERSION,
            rules_digest: "r".into(),
            rules_parts: RulesParts::for_test(),
            game_modes: vec![ProbeGameMode {
                id: 1,
                rules_digest: "r".into(),
                offline_rules_digest: "local".into(),
                rules_parts: RulesParts::for_test(),
            }],
            map: Some(ProbeMap {
                file: "spawnmap.ini".into(),
                byte_length: 3,
                digest: "d".into(),
                source_sha256: "s".into(),
                effective_digest: "e".into(),
            }),
            countries: vec![ProbeCountry {
                index: 0,
                name: "Americans".into(),
                label: "America".into(),
                side: Some(0),
                selectable: true,
            }],
            colors: Vec::new(),
            max_start_waypoints: Some(4),
            campaigns: vec![ProbeCampaign {
                id: "ALL1".into(),
                scenario: "ALL01UMD.MAP".into(),
                name: "Allied 01".into(),
                description: "Allied campaign".into(),
                debug_only: false,
                missions: vec![ProbeMission {
                    scenario: "ALL01UMD.MAP".into(),
                    name: "Allied 01".into(),
                    briefing: "Commander, ...".into(),
                }],
            }],
            quick_match_maps: vec![ProbeQuickMatchMap {
                file: "XMP29U2.MAP".into(),
                name: "Urban Rush (2)".into(),
            }],
            generate_map: true,
            max_offline_houses: 120,
            shared_starts: true,
            cooperative_shared_starts: true,
            spectators_alone: true,
            house_bots: true,
            bots: vec![ProbeBot {
                file: "alpha.wasm".into(),
                sha256: "0".repeat(64),
            }],
            start_probe: true,
            art_check: true,
            room: None,
        };
        let value = serde_json::to_value(&report).unwrap();
        let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "art_check",
                "bots",
                "build_identity",
                "campaigns",
                "colors",
                "cooperative_shared_starts",
                "countries",
                "game_modes",
                "generate_map",
                "house_bots",
                "map",
                "max_offline_houses",
                "max_start_waypoints",
                "quick_match_maps",
                "replay_version",
                "rules_digest",
                "rules_parts",
                "shared_starts",
                "spectators_alone",
                "start_probe",
                "version"
            ]
        );
        assert_eq!(value["replay_version"], crate::sim::replay::REPLAY_VERSION);
        assert_eq!(value["rules_parts"]["v"], 2);
        assert_eq!(value["game_modes"][0]["offline_rules_digest"], "local");
        assert_eq!(value["game_modes"][0]["rules_parts"], value["rules_parts"]);
        let map: Vec<_> = value["map"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            map,
            ["byte_length", "digest", "effective_digest", "file", "source_sha256"]
        );
        assert_eq!(
            value["quick_match_maps"][0],
            serde_json::json!({"file":"XMP29U2.MAP","name":"Urban Rush (2)"})
        );
        assert_eq!(
            value["countries"][0],
            serde_json::json!({"index":0,"name":"Americans","label":"America","side":0,
                "selectable":true})
        );
        assert_eq!(
            value["campaigns"][0],
            serde_json::json!({"id":"ALL1","scenario":"ALL01UMD.MAP","name":"Allied 01",
                "description":"Allied campaign","debug_only":false,
                "missions":[{"scenario":"ALL01UMD.MAP","name":"Allied 01",
                    "briefing":"Commander, ..."}]})
        );
        assert_eq!(
            value["build_identity"]["package_version"],
            env!("CARGO_PKG_VERSION")
        );
        assert!(value["version"].is_string());
        assert_eq!(value["generate_map"], true);
        assert_eq!(value["shared_starts"], true);
        assert_eq!(value["cooperative_shared_starts"], true);
        assert_eq!(value["spectators_alone"], true);
        assert_eq!(value["house_bots"], true);
        assert_eq!(
            value["bots"][0],
            serde_json::json!({"file":"alpha.wasm","sha256":"0".repeat(64)})
        );
        // docs/en/spawn.md "Online rooms": a probe given `--room` adds what
        // its game reports to that room.
        let room = ProbeReport {
            room: Some(ProbeRoom {
                rules_digest: "w".into(),
                official_rules_version: "yr-1".into(),
                official_rules_digest: "o".into(),
            }),
            ..report.clone()
        };
        assert_eq!(
            serde_json::to_value(&room).unwrap()["room"],
            serde_json::json!({"rules_digest":"w","official_rules_version":"yr-1",
                "official_rules_digest":"o"})
        );
        let none = ProbeReport {
            map: None,
            max_start_waypoints: None,
            ..report
        };
        let value = serde_json::to_value(&none).unwrap();
        assert!(value["map"].is_null() && value["max_start_waypoints"].is_null());
    }

    /// `version` is `build_identity`'s package version and network build alone.
    #[test]
    fn version_report_is_the_probe_version_and_build_identity() {
        let value = serde_json::to_value(version_report()).unwrap();
        let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["build_identity", "version"]);
        assert_eq!(value["version"], crate::app::network_build_version());
        assert_eq!(
            value["build_identity"],
            serde_json::to_value(build_identity()).unwrap()
        );
        let mut identity: Vec<_> = value["build_identity"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        identity.sort();
        assert_eq!(
            identity,
            [
                "commit",
                "network_build",
                "npatch",
                "package_version",
                "phobos",
                "target"
            ]
        );
    }

    #[test]
    fn version_is_the_package_version_and_network_build() {
        let identity = build_identity();
        assert_eq!(
            crate::app::network_build_version(),
            format!("{}:{}", identity.package_version, identity.network_build)
        );
    }

    /// `init_probe_language` changes the process-global `i18n` catalog, so it
    /// runs in a child process of its own to avoid racing with parallel tests.
    #[test]
    fn probe_language_override_overlays_campaign_and_country_csf_entries() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "app::spawn_probe::tests::probe_language_override_child",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("VERA20K_PROBE_LANG_CHILD", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("VERA20K_PROBE_LANG_CHILD=done"),
            "{output:?}"
        );
    }

    /// [`probe_language_override_overlays_campaign_and_country_csf_entries`]'s
    /// isolated process.
    #[test]
    fn probe_language_override_child() {
        if std::env::var_os("VERA20K_PROBE_LANG_CHILD").is_none() {
            return;
        }
        use crate::map::source::test_support::TestDirectory;

        let dir = TestDirectory::new("probe-lang-override");
        dir.write("VERA.INI", b"[VERA]\nLanguage=vi\n");

        let profile = existing_profile(dir.path());
        // Without an explicit `--lang`, the probe honors VERA.INI's language.
        assert_eq!(init_probe_language(dir.path(), &profile, None), "vi");

        // Developer show-string-keys state from an earlier Wasm run is cleared.
        crate::i18n::set_show_string_keys(true);

        // An explicit `--lang` overrides VERA.INI and layers VERA's shipped
        // language file over the retail CSF for campaigns and countries.
        assert_eq!(
            init_probe_language(dir.path(), &profile, Some("zh-CN")),
            "zh-CN"
        );
        let mut csf = crate::assets::csf_file::test_csf(&[
            ("Name:All01md", "Operation: Time Lapse"),
            ("BRIEF:ALL01MD", "English briefing"),
            ("Name:Americans", "America"),
        ]);
        crate::i18n::apply(&mut csf);
        assert_eq!(csf.get("Name:All01md"), Some("行动：时间流逝"));
        assert!(
            csf.get("BRIEF:ALL01MD")
                .is_some_and(|text| text.contains("时间机器") && text.contains("目标 1"))
        );
        assert_eq!(csf.get("Name:Americans"), Some("美国"));

        // BCP-47 regional/script/POSIX tags resolve to the closest shipped tag.
        assert_eq!(
            init_probe_language(dir.path(), &profile, Some("zh-Hans-CN")),
            "zh-CN"
        );
        assert_eq!(
            init_probe_language(dir.path(), &profile, Some("zh_CN.UTF-8")),
            "zh-CN"
        );
        assert_eq!(
            init_probe_language(dir.path(), &profile, Some("de-DE")),
            "de"
        );
        assert_eq!(
            init_probe_language(dir.path(), &profile, Some("en-US")),
            "en"
        );

        // An explicit unknown `--lang` falls back to `"en"` (base retail CSF),
        // not VERA.INI or an unrelated system locale.
        assert_eq!(init_probe_language(dir.path(), &profile, Some("fr")), "en");
        crate::i18n::apply(&mut csf);
        assert_eq!(csf.get("Name:All01md"), Some("Operation: Time Lapse"));
        assert_eq!(csf.get("BRIEF:ALL01MD"), Some("English briefing"));
        assert_eq!(csf.get("Name:Americans"), Some("America"));

        println!("VERA20K_PROBE_LANG_CHILD=done");
    }

    #[test]
    fn resolve_probe_map_arg_keeps_loose_files_and_bare_retail_names() {
        use crate::map::source::test_support::TestDirectory;

        let dir = TestDirectory::new("probe-map-arg");
        let file = dir.path().join("custom.map");
        dir.write("custom.map", b"[Basic]\nName=Custom\n");
        let resolved = resolve_probe_map_arg(&file).unwrap();
        assert!(resolved.ends_with("custom.map"), "{resolved}");

        assert_eq!(
            resolve_probe_map_arg(Path::new("HECK.MAP")).unwrap(),
            "HECK.MAP"
        );
        assert_eq!(
            resolve_probe_map_arg(Path::new("TN02T2.MAP")).unwrap(),
            "TN02T2.MAP"
        );

        let missing_dir_path = dir.path().join("missing.map");
        let err = resolve_probe_map_arg(&missing_dir_path)
            .unwrap_err()
            .to_string();
        assert!(err.contains("map not found"), "{err}");

        for bad in [
            "../escape.map",
            "sub/HECK.MAP",
            "C:HECK.MAP",
            "spawnmap.ini",
            "SPAWNMAP.INI",
            "",
        ] {
            assert!(
                resolve_probe_map_arg(Path::new(bad)).is_err(),
                "expected refusal for {bad:?}"
            );
        }
    }

    #[test]
    fn spawn_map_identity_reports_legacy_digest_for_maps_with_and_without_digest_section() {
        use crate::map::source::test_support::TestDirectory;

        let dir = TestDirectory::new("probe-map-digest");
        dir.write(
            "with_digest.map",
            b"[Basic]\nName=With Digest\n[Waypoints]\n0=100\n1=200\n[Digest]\n1=oq62Q/p53TRlELkqP5Vwc/W87kk=\n",
        );
        dir.write(
            "no_digest.map",
            b"[Basic]\nName=No Digest\n[Waypoints]\n0=100\n1=200\n",
        );
        let assets = AssetManager::from_loose_root_for_test(dir.path());

        let with_digest = spawn_map_identity(dir.path(), "with_digest.map", &assets).unwrap();
        assert_eq!(with_digest.map.digest, "oq62Q/p53TRlELkqP5Vwc/W87kk=");
        assert_eq!(with_digest.start_waypoints, 2);

        let without_digest = spawn_map_identity(dir.path(), "no_digest.map", &assets).unwrap();
        assert_eq!(without_digest.map.digest, "No digest here mate. Nope.");
        assert_eq!(without_digest.start_waypoints, 2);
    }

    #[test]
    fn spawn_map_identity_resolves_registered_loose_yro_map() {
        use crate::map::source::test_support::TestDirectory;

        let dir = TestDirectory::new("probe-yro-map");
        let yro_map = b"[Basic]\nName=River Rampage\n[Waypoints]\n0=100\n1=200\n[Digest]\n1=yroDigest12345=\n";
        let mix_bytes = crate::map::source::test_support::make_new_format_mix_bytes(&[(
            "RiverRam.MAP",
            yro_map.as_slice(),
        )]);
        dir.write("RiverRam.yro", &mix_bytes);

        let mut assets = AssetManager::from_loose_root_for_test(dir.path());
        crate::map::scenario_sources::register_loose_yro_archives(dir.path(), &mut assets)
            .unwrap();

        let resolved = spawn_map_identity(dir.path(), "RiverRam.MAP", &assets).unwrap();
        assert_eq!(resolved.map.file, "RiverRam.MAP");
        assert_eq!(resolved.map.digest, "yroDigest12345=");
        assert_eq!(resolved.start_waypoints, 2);
        assert_eq!(resolved.map.byte_length, yro_map.len());
    }
}
