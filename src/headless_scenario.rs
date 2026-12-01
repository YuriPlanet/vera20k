//! Headless retail-scenario loading for cross-engine parity runs.
//!
//! Loads a real retail map with production rules, art, theater and terrain, then
//! constructs a `Simulation` from an explicit seed — no GPU, no window, no atlases.
//! Depends on `assets`/`rules`/`map`/`sim` only; nothing here may reach into `render`,
//! `ui`, `sidebar`, `audio` or `net`.
//!
//! **Scope.** Construction goes through the same GPU-free funnel the app uses
//! (`sim::runtime::finalize_and_populate_staged_authored_scenario`, on a `Simulation`
//! staged before terrain Fill): map-roster houses are created before objects,
//! terrain objects before map entities, and map-placed units/structures spawn with
//! terrain-attached animations. A Battle launch session ([`battle_session`]) creates
//! the player houses, the local one and any computer opponents, and places them on
//! their starts. What a headless scenario still lacks versus an app launch is
//! atlas-derived voxel animation frame counts (a GPU concern).
//!
//! The seed contract mirrors the original engine: one 32-bit word seeds the scenario and
//! main streams identically, fixed before any setup-phase draw.

#[cfg(any(test, feature = "test-support"))]
pub mod radiation_test_evidence;

use std::path::Path;

use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::map::campaign_manifest::{CampaignStage, ManifestError};
use crate::map::map_file::MapFile;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::theater;
use crate::map::tile_variant_selector::TileVariantSelectorCache;
use crate::map::waypoints;
use crate::rules::rule_policy::BootstrapRuleProfile;
use crate::sim::intern::InternedId;
use crate::sim::scenario_bootstrap::{
    AuthoredCampaignStart, FreshScenarioPrefix, FreshScenarioPrefixError, MatchLaunchDescriptor,
    ScenarioBootstrapRng,
};
use crate::sim::scenario_session::{ScenarioDescriptor, ScenarioGameMode, TiberiumFlags};
use crate::sim::world::Simulation;
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, SkirmishLaunchSession};

/// A Battle session on `selected_map_file`: the local player against one
/// computer house for each of `opponents` (its country and difficulty), every
/// house on a start the launch draws.
pub fn battle_session(
    selected_map_file: &str,
    opponents: &[(LaunchCountry, AiDifficulty)],
) -> SkirmishLaunchSession {
    use crate::skirmish_launch::{
        BATTLE_MODE_ID, LaunchStartPosition, LaunchTeam, SkirmishAiSlot, SkirmishLaunchMode,
        SkirmishLaunchOptions, SkirmishLocalSlot,
    };

    SkirmishLaunchSession::from_rows(
        SkirmishLaunchMode::stock(BATTLE_MODE_ID).expect("stock Battle row"),
        Some(selected_map_file.to_string()),
        vec![crate::skirmish_launch::SkirmishHumanSlot {
            raw_slot_index: Some(0),
            name: "Player".to_string(),
            slot: SkirmishLocalSlot {
                country: LaunchCountry::America,
                country_random: false,
                color_index: 0,
                color_random: false,
                start_position: LaunchStartPosition::Auto,
                team: LaunchTeam::None,
            },
            role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
        }],
        0,
        opponents
            .iter()
            .enumerate()
            .map(|(slot, &(country, difficulty))| SkirmishAiSlot {
                raw_slot_index: (slot + 1) as u8,
                country,
                country_random: false,
                color_index: slot as u8 + 1,
                color_random: false,
                start_position: LaunchStartPosition::Auto,
                team: LaunchTeam::None,
                difficulty,
            })
            .collect(),
        SkirmishLaunchOptions::default(),
    )
}

/// A loaded scenario plus the per-tick inputs `advance_tick` needs.
pub struct HeadlessScenario {
    /// The runtime owner (F09): simulation plus its bound immutable
    /// resources - no independently swappable execution inputs remain.
    pub runtime: crate::sim::runtime::SimRuntime,
    pub map: MapFile,
    /// Identity of the exact map payload consumed by this construction.
    pub source: crate::map::source::LoadedMapSource,
}

impl HeadlessScenario {
    /// Read access for digest/tooling callers.
    pub fn sim(&self) -> &Simulation {
        &self.runtime.simulation
    }

    /// Add a human player's house of `country` after the load, built by the
    /// launch's own house constructor with the session's credits and tech
    /// level. The launch gave it no start, starting force or alliance, so it
    /// is at war with every house.
    pub fn add_human_house(&mut self, owner_name: &str, country: LaunchCountry) -> InternedId {
        let slot = crate::sim::scenario_bootstrap::NormalizedSkirmishSlot {
            owner_name: owner_name.to_string(),
            country,
            color_index: 0,
            start_position: crate::skirmish_launch::LaunchStartPosition::Auto,
            team: crate::skirmish_launch::LaunchTeam::None,
            is_human: true,
            observer: false,
            controllers: Vec::new(),
            handle: None,
            difficulty: crate::sim::house_state::HouseDifficulty::Normal,
            commander: None,
        };
        let runtime = &mut self.runtime;
        crate::sim::scenario_bootstrap::populate_launch_houses(
            &mut runtime.simulation,
            std::slice::from_ref(&slot),
            &runtime.resources.rules,
        );
        // A launch commits its ally graph after building every house
        // (`apply_skirmish_launch_alliances`). Committing the unchanged graph
        // again does the same here: the ally matrix the load already built
        // is rebuilt with this house's id, instead of answering every
        // question about the house by name.
        let alliances = runtime.simulation.house_alliances.as_map().clone();
        runtime.simulation.install_house_alliances(
            crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(alliances),
            &runtime.resources.rules,
        );
        runtime
            .simulation
            .interner
            .get(owner_name)
            .expect("the house constructor interns its name")
    }
}

/// Native logic-frame cadence (66 ms), the step headless tools hand each
/// frame. The client paces its frames at `app::types::SIM_TICK_MS` = 22 ms
/// instead, and a relay paces them at `1000 / FPS`: a frame is one native
/// logic frame either way, so frame counts, state hashes and
/// `scenario_session::ScenarioSession::total_sim_ms` agree across all three.
pub const SIM_TICK_MS: u32 = 1000 / crate::util::fixed_math::RA2_LOGIC_FRAMES_PER_SECOND;

/// Load `map_file_name` from the retail install at `retail_dir` with a pinned seed.
///
/// `map_file_name` uses the game's shared loose/MIX source resolver (e.g.
/// `"Dustbowl.mmx"` or `"XMP03T4.MAP"`).
pub fn load(retail_dir: &Path, map_file_name: &str, seed: u32) -> Result<HeadlessScenario, String> {
    load_session(
        retail_dir,
        map_file_name,
        seed,
        battle_session(map_file_name, &[]),
    )
}

/// Load `map_file_name` as `session` launches it (see [`battle_session`]).
pub fn load_session(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    session: SkirmishLaunchSession,
) -> Result<HeadlessScenario, String> {
    let launch = crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(session)
        .map_err(|error| format!("resolve Battle launch: {error}"))?;
    load_with_launch(retail_dir, map_file_name, seed, launch)
}

/// Run the same construction and bound-resource handoff with an explicit
/// resolved launch. The quickplay regression uses its real app descriptor here
/// so house creation and starting forces cannot drift from the tested session.
pub fn load_with_launch(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
) -> Result<HeadlessScenario, String> {
    load_with_launch_and_ini(
        retail_dir,
        map_file_name,
        seed,
        launch,
        &Default::default(),
        crate::sim::scenario_session::ScenarioGameMode::Skirmish,
        None,
        None,
    )
}

/// Explicit asset policy and launch GameMode; no hidden cwd/config reread.
/// Rules, fixed Art and AI consume the one resolved provider choice. Replays
/// retain the recorded mode before any mode-dependent House construction.
pub fn load_with_launch_and_ini(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
    ini: &crate::util::ini_roots::IniRootConfig,
    game_mode: crate::sim::scenario_session::ScenarioGameMode,
    accepted_native_id_prefix: Option<u32>,
    process_rules: Option<&mut crate::rules::process_owner::NativeRulesProcessOwner>,
) -> Result<HeadlessScenario, String> {
    let mut assets = AssetManager::new(retail_dir, MediaArchiveMode::STOCK_DIGITAL)
        .and_then(|assets| assets.with_ini_roots(ini))
        .map_err(|error| {
            format!(
                "open retail MIX archives in {}: {error}",
                retail_dir.display()
            )
        })?;
    load_with_assets(
        retail_dir,
        map_file_name,
        seed,
        HeadlessLaunch::Slots(&launch),
        &mut assets,
        game_mode,
        accepted_native_id_prefix,
        process_rules,
    )
    .map_err(|error| error.to_string())
}

/// Rebuild an authored map from the values recorded at frame zero.
pub(crate) fn load_replay_start(
    retail_dir: &Path,
    map: &str,
    startup: &crate::sim::replay::ReplayStartup,
) -> anyhow::Result<HeadlessScenario> {
    let mode = startup.game_mode();
    let descriptor;
    let launch = if let Some(start) = startup.authored_campaign() {
        HeadlessLaunch::Campaign {
            launch: crate::sim::scenario_bootstrap::AuthoredCampaignLaunch {
                start,
                mode,
                local_source: Some(0),
            },
            manifest: None,
            game_speed: Some(startup.game_speed()),
            logical_map: Some(startup.map_name()),
        }
    } else {
        descriptor = startup.launch_descriptor(map)?;
        HeadlessLaunch::Slots(&descriptor)
    };
    let mut assets = AssetManager::new(retail_dir, MediaArchiveMode::STOCK_DIGITAL)?;
    if matches!(launch, HeadlessLaunch::Slots(_)) {
        assets = assets.with_ini_roots(&Default::default())?;
    }
    load_with_inputs(
        retail_dir,
        map,
        startup.seed(),
        launch,
        &mut assets,
        mode,
        Some(startup.native_id_prefix()?),
        None,
        None,
        Some(startup.tiberium_flags()),
    )
    .map_err(anyhow::Error::from)
}

/// Load a lockstep campaign from the map's own Houses and the accepted role
/// roster. The launch is local tooling data and needs no live transport.
pub fn load_campaign_stage(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: crate::sim::scenario_bootstrap::AuthoredCampaignLaunch<'_>,
    accepted_native_id_prefix: Option<u32>,
    game_speed: Option<i32>,
    logical_map: Option<&str>,
) -> Result<HeadlessScenario, String> {
    let mut assets =
        AssetManager::new(retail_dir, MediaArchiveMode::STOCK_DIGITAL).map_err(|error| {
            format!(
                "open retail MIX archives in {}: {error}",
                retail_dir.display()
            )
        })?;
    load_with_assets(
        retail_dir,
        map_file_name,
        seed,
        HeadlessLaunch::Campaign {
            launch,
            manifest: None,
            game_speed,
            logical_map,
        },
        &mut assets,
        launch.mode,
        accepted_native_id_prefix,
        None,
    )
    .map_err(|error| error.to_string())
}

#[derive(Debug, serde::Serialize)]
pub struct CampaignStageCheck {
    pub stage: String,
    pub manifest_sha256: String,
    pub map_sha256: String,
    pub checked_frames: usize,
    pub final_state_hash: String,
}

/// Author command: exercise both the production bootstrap and a separately
/// reconstructed world loaded from the serialized diagnostic replay.
pub fn check_campaign_stage(
    retail_dir: &Path,
    manifest_path: &Path,
    stage_id: &str,
    frames: u32,
) -> anyhow::Result<CampaignStageCheck> {
    use crate::map::campaign_manifest::CampaignManifest;
    use crate::sim::replay::{ReplayLog, ReplayRunner};
    use anyhow::Context;

    anyhow::ensure!(frames != 0, "campaign-check requires at least one frame");
    let manifest = CampaignManifest::load(manifest_path)?;
    let index = manifest
        .stage_index(stage_id)
        .with_context(|| format!("no stage '{stage_id}' in {}", manifest_path.display()))?;
    let stage = &manifest.stages[index];
    let series = manifest_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .context("resolve campaign series directory")?;
    let map = series.join(&stage.map).canonicalize().map_err(|error| {
        stage.map_error(
            format!("cannot open '{}': {error}", stage.map),
            "Set Map to an existing map inside the series directory",
        )
    })?;
    if !map.starts_with(&series) {
        return Err(stage
            .map_error(
                "campaign map resolves outside the series directory",
                "Set Map to a file contained in the series directory",
            )
            .into());
    }
    let map_path = map.to_str().ok_or_else(|| {
        stage.map_error(
            "campaign map path is not UTF-8",
            "Use a UTF-8 path inside the series directory",
        )
    })?;
    let start = AuthoredCampaignStart::from_stage(stage, index, 1, Default::default())?;
    let mut assets = AssetManager::new(retail_dir, MediaArchiveMode::STOCK_DIGITAL)?;
    let mut scene = load_with_assets(
        retail_dir,
        map_path,
        1,
        HeadlessLaunch::Campaign {
            launch: crate::sim::scenario_bootstrap::AuthoredCampaignLaunch {
                start: &start,
                mode: ScenarioGameMode::Lan,
                local_source: Some(0),
            },
            manifest: Some(stage),
            game_speed: None,
            logical_map: None,
        },
        &mut assets,
        ScenarioGameMode::Lan,
        None,
        None,
    )
    .map_err(|error| match error {
        HeadlessLoadError::Runtime(message) => anyhow::Error::msg(message),
        HeadlessLoadError::Manifest(error) => anyhow::Error::new(error),
    })?;
    let (_, map_sha256) = scene
        .source
        .physical_identity()
        .context("campaign stage does not have an authored map digest")?;
    let map_sha256 = map_sha256.to_owned();
    let log = ReplayRunner::record_authored_match(
        &mut scene,
        crate::sim::replay::ReplayLaunchInput::MapHouses(&start),
        frames,
    )?;
    let mut bytes = Vec::new();
    log.write_json(&mut bytes)?;
    let recorded = ReplayLog::decode_json(&bytes)?;
    let result = ReplayRunner::verify(retail_dir, &recorded, Some(map_path))?;
    anyhow::ensure!(
        result.checked_hashes == frames as usize,
        "campaign replay is missing frame checks"
    );
    Ok(CampaignStageCheck {
        stage: stage.id.clone(),
        manifest_sha256: manifest.digest,
        map_sha256,
        checked_frames: result.checked_hashes,
        final_state_hash: format!("{:016x}", result.final_state_hash),
    })
}

enum HeadlessLaunch<'a> {
    Slots(&'a MatchLaunchDescriptor),
    Campaign {
        launch: crate::sim::scenario_bootstrap::AuthoredCampaignLaunch<'a>,
        manifest: Option<&'a CampaignStage>,
        game_speed: Option<i32>,
        logical_map: Option<&'a str>,
    },
}

#[derive(Debug, thiserror::Error)]
enum HeadlessLoadError {
    #[error("{0}")]
    Runtime(String),
    #[error(transparent)]
    Manifest(#[from] ManifestError),
}

impl From<String> for HeadlessLoadError {
    fn from(message: String) -> Self {
        Self::Runtime(message)
    }
}

/// Reuse the production headless scenario load after retail scenario discovery
/// has already registered loose YRO archives in the caller's AssetManager.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn load_with_registered_scenario_assets(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
    assets: &mut AssetManager,
) -> Result<HeadlessScenario, String> {
    load_with_assets(
        retail_dir,
        map_file_name,
        seed,
        HeadlessLaunch::Slots(&launch),
        assets,
        crate::sim::scenario_session::ScenarioGameMode::Skirmish,
        None,
        None,
    )
    .map_err(|error| error.to_string())
}

/// Test builds: [`load_session`] with `module` as the selected mod's
/// `rules.wasm` (RFC 0001), its `on_rules` run while the rules are processed.
#[cfg(any(test, feature = "test-support"))]
pub fn load_with_mod_module(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    session: SkirmishLaunchSession,
    module: &[u8],
) -> Result<HeadlessScenario, String> {
    let launch = crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(session)
        .map_err(|error| format!("resolve Battle launch: {error}"))?;
    let mut assets = AssetManager::new(retail_dir, MediaArchiveMode::STOCK_DIGITAL)
        .and_then(|assets| assets.with_ini_roots(&Default::default()))
        .map_err(|error| format!("open retail MIX archives: {error}"))?;
    load_with_inputs(
        retail_dir,
        map_file_name,
        seed,
        HeadlessLaunch::Slots(&launch),
        &mut assets,
        crate::sim::scenario_session::ScenarioGameMode::Skirmish,
        None,
        None,
        Some(module),
        None,
    )
    .map_err(|error| error.to_string())
}

/// Test builds: [`load_session`] with the mod folder `mod_dir` selected, its
/// files read as if copied on top of the installation (`docs/modding.md`):
/// its `rulesmd.ini` is the rules root, its `rules.wasm` the mod's module
/// (`on_rules` runs while the rules are processed) and a map file in it is
/// found by name before the installation's.
#[cfg(any(test, feature = "test-support"))]
pub fn load_with_mod_folder(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    session: SkirmishLaunchSession,
    mod_dir: &Path,
) -> Result<HeadlessScenario, String> {
    let launch = crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(session)
        .map_err(|error| format!("resolve Battle launch: {error}"))?;
    let mut assets =
        AssetManager::with_mod(retail_dir, Some(mod_dir), MediaArchiveMode::STOCK_DIGITAL)
            .and_then(|assets| assets.with_ini_roots(&Default::default()))
            .map_err(|error| format!("open retail MIX archives with the mod: {error}"))?;
    load_with_assets(
        retail_dir,
        map_file_name,
        seed,
        HeadlessLaunch::Slots(&launch),
        &mut assets,
        crate::sim::scenario_session::ScenarioGameMode::Skirmish,
        None,
        None,
    )
    .map_err(|error| error.to_string())
}

#[allow(clippy::too_many_arguments)]
fn load_with_assets(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: HeadlessLaunch<'_>,
    assets: &mut AssetManager,
    game_mode: crate::sim::scenario_session::ScenarioGameMode,
    accepted_native_id_prefix: Option<u32>,
    process_rules: Option<&mut crate::rules::process_owner::NativeRulesProcessOwner>,
) -> Result<HeadlessScenario, HeadlessLoadError> {
    load_with_inputs(
        retail_dir,
        map_file_name,
        seed,
        launch,
        assets,
        game_mode,
        accepted_native_id_prefix,
        process_rules,
        None,
        None,
    )
}

/// Fresh map construction. A replay supplies the ore flags admitted before
/// its first frame. Tests can supply the selected mod's rules.wasm bytes.
#[allow(clippy::too_many_arguments)]
fn load_with_inputs(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: HeadlessLaunch<'_>,
    assets: &mut AssetManager,
    game_mode: crate::sim::scenario_session::ScenarioGameMode,
    accepted_native_id_prefix: Option<u32>,
    process_rules: Option<&mut crate::rules::process_owner::NativeRulesProcessOwner>,
    mod_module: Option<&[u8]>,
    recorded_tiberium: Option<TiberiumFlags>,
) -> Result<HeadlessScenario, HeadlessLoadError> {
    let (slot_launch, campaign, manifest, campaign_speed, logical_map) = match launch {
        HeadlessLaunch::Slots(launch) => (Some(launch), None, None, None, None),
        HeadlessLaunch::Campaign {
            launch,
            manifest,
            game_speed,
            logical_map,
        } => (None, Some(launch.start), manifest, game_speed, logical_map),
    };
    let loaded_map =
        crate::map::source::load_map_by_name_or_path_with_assets(retail_dir, map_file_name, assets)
            .map_err(|error| match manifest {
                Some(stage) => HeadlessLoadError::Manifest(stage.map_error(
                    format!("cannot decode '{}': {error}", stage.map),
                    "Set Map to a valid authored scenario",
                )),
                None => HeadlessLoadError::Runtime(format!("load map {map_file_name}: {error}")),
            })?;
    let source = loaded_map.source;
    if let Some(stage) = manifest {
        let (_, digest) = source.physical_identity().ok_or_else(|| {
            stage.map_error(
                "map has no authored payload digest",
                "Set Map to a loose authored scenario",
            )
        })?;
        stage.verify_map_digest(digest)?;
    }
    let mut map = loaded_map.map;
    // Preserve the process-owned cold Rules registry before theater archive
    // priority changes. The same owner then performs the active noncampaign
    // reset/rebuild and transfers its move-only native-ID receipt.
    let audio_definitions = crate::rules::audio_sources::AudioDefinitions::select(&assets);
    let mut cold_rules_owner;
    let native_rules_owner = if let Some(owner) = process_rules {
        owner
    } else {
        let owner = crate::rules::retail_sources::load_startup_rules(
            &assets,
            std::sync::Arc::clone(audio_definitions.sounds()),
            std::sync::Arc::clone(audio_definitions.eva()),
        )
        .ok_or_else(|| "load native startup rules".to_string())?;
        cold_rules_owner = owner;
        &mut cold_rules_owner
    };
    if let Some(launch) = slot_launch {
        if let Some(rules) = launch.personal_rules() {
            native_rules_owner.use_personal_rules(rules.clone());
        } else if game_mode.execution_topology().is_lockstep() {
            native_rules_owner
                .use_personal_rules(launch.session().options.host_rules.personal_rules()?);
        }
    }
    if game_mode.execution_topology().is_lockstep() {
        native_rules_owner
            .reset_for_network_match()
            .map_err(|error| format!("reset network Rules: {error}"))?;
    }
    // ThemeClass::ReadINI720590 is process data even without an output device.
    // Keep the existing headless archive stack: THEMEMD.MIX and the preserved
    // RA2 THEME.MIX extension were mounted at startup; this route has no shell
    // neutral-archive activation. Resolve before scenario Rules/theater changes.
    let themes = crate::rules::theme_ini::ThemeCatalog::select(&assets);
    let scenario_prefix_plan = slot_launch
        .map(|launch| {
            crate::sim::scenario_bootstrap::prepare_stock_offline_scenario_prefix_plan(
                launch,
                &map,
                &map.waypoints,
                seed,
            )
        })
        .transpose()
        .map_err(|error| format!("prepare stock-offline scenario prefix: {error}"))?;
    let mode_override = crate::rules::retail_sources::select_mode_ini(
        &assets,
        slot_launch.map(|launch| launch.session().mode.override_file.as_str()),
    )?;
    let rules_prefix = match campaign {
        Some(_) => crate::rules::process_owner::NativeScenarioRulesPrefix::Campaign(None),
        None => crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(
            mode_override.as_ref(),
        ),
    };
    // This headless entry has no MainMenuTypedCodes owner or THETEAM input.
    // It shares the process Rules owner; this no-mod entry skips LANGRULE
    // and cannot admit Full_Init's mode-5 TMCJ4F route.
    // Wasm extension modules (RFC 0001): the mod's rules.wasm, then the
    // map's. Their `on_rules` runs at their layers of this rules load.
    let mod_file;
    let mod_module = match mod_module {
        Some(bytes) => Some(bytes),
        None => {
            mod_file = crate::sim::ext_modules::PreparedExtModules::read_mod_file(&assets)?;
            mod_file.as_deref()
        }
    };
    let mut ext_modules = crate::sim::ext_modules::PreparedExtModules::load(
        native_rules_owner.selected_rules_root(),
        mod_module,
        &map.ini,
        native_rules_owner.personal_rules().wasm_budget(),
        slot_launch.map_or(0, |launch| launch.session().mod_ai_slots.len()),
    )
    .map_err(|error| format!("Wasm extension module: {error}"))?;
    ext_modules.set_automation_allowed(native_rules_owner.personal_rules().automation_allowed());
    let (scenario_rules, _) = native_rules_owner
        .load_scenario_with_ext_rules(
            rules_prefix,
            &map.ini,
            None::<(
                &crate::rules::ini_parser::IniFile,
                fn(crate::rules::ruleset::RuleSet),
            )>,
            &mut ext_modules,
        )
        .map_err(|error| format!("load native scenario rules: {error}"))?;
    let (mut rules, processed_rules_ini, art_ini, native_rules_receipt) =
        scenario_rules.into_parts();
    // The game's later readers (ARTMD, the asset closures) follow the way its
    // Rules were read (`ares_switch::ares_way`).
    let _ares_way = crate::rules::ares_switch::read_ares_way(rules.reads_ares_way());
    let mode_class = slot_launch.map(|launch| launch.session().mode.class);
    let rule_policy = if let Some(start) = campaign {
        start.rule_policy()
    } else {
        // Slot launches keep their native constructor even with scripted rules.
        let construction = BootstrapRuleProfile::Multiplayer;
        slot_launch
            .and_then(MatchLaunchDescriptor::rule_policy_override)
            .map(|policy| policy.with_bootstrap(construction))
            .unwrap_or_else(|| game_mode.stock_rule_policy_for_bootstrap(construction, mode_class))
    };
    let team_ai_registry =
        crate::rules::team_ai_ini::TeamAiIniRegistry::load_retail(&assets, &map.ini, rule_policy)?;
    let theater = theater::load_scenario_theater(assets, &map.header.theater, &map.ini, false)
        .map_err(|error| format!("{error:#}"))?
        .ok_or_else(|| format!("load theater {}", map.header.theater))?;
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    let house_roster = crate::map::houses::parse_house_roster(
        &map.ini,
        rules.color_schemes.as_slice(),
        Some(&rules),
    );
    if let Some(stage) = manifest {
        stage.validate_house_names(house_roster.houses.iter().map(|house| house.name.as_str()))?;
    }
    let campaign_options = campaign_speed.map(|game_speed| crate::sim::game_options::GameOptions {
        game_speed,
        ..Default::default()
    });
    let prefix = match (launch, scenario_prefix_plan) {
        (HeadlessLaunch::Slots(launch), Some(plan)) => FreshScenarioPrefix::StockOffline(
            plan.bind_native_rules_receipt(native_rules_receipt, launch, &rules)
                .map_err(|error| format!("admit rebuilt launch Countries: {error}"))?,
        ),
        (HeadlessLaunch::Campaign { launch, .. }, None) => FreshScenarioPrefix::Campaign {
            native_rules_receipt,
            rules: &rules,
            map_data: &map,
            house_roster: &house_roster,
            difficulty: launch.start.difficulty(),
            mission_counter: launch.start.mission_counter(),
            game_options: campaign_options.as_ref(),
            campaign_index: 0,
            restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
            network: Some(launch),
        },
        _ => unreachable!("each launch uses its own prepared construction"),
    };
    let lighting_profiles = crate::map::lighting::parse_lighting_profiles(&map.ini);
    let native_start_bounds =
        crate::sim::scenario_bootstrap::NativeStartBounds::from_map_header(&map.header)
            .ok_or_else(|| "map Size does not produce a valid fresh cell array".to_string())?;
    let scenario_cell_extent = native_start_bounds
        .min_rx
        .checked_add(native_start_bounds.width)
        .ok_or_else(|| "fresh cell-array extent overflow".to_string())?;
    let descriptor = ScenarioDescriptor {
        seed,
        map_name: logical_map.unwrap_or(map_file_name).to_string(),
        theater: map.header.theater.clone(),
        rule_policy,
        free_radar: map.basic.free_radar.unwrap_or(false),
        ignore_global_ai_triggers: map.basic.ignore_global_ai_triggers.unwrap_or(false),
        timer_inherit: map.basic.timer_inherit.unwrap_or(false),
        carry_over_money: map.basic.carry_over_money,
        carry_over_cap: map.basic.carry_over_cap,
        train_crate: map.basic.train_crate.unwrap_or(false),
        truck_crate: map.basic.truck_crate.unwrap_or(false),
        ice_growth_enabled: map.basic.ice_growth_enabled,
        vein_growth_enabled: map.basic.vein_growth_enabled,
        map_width: scenario_cell_extent,
        map_height: scenario_cell_extent,
        mp_start_waypoints: match &prefix {
            FreshScenarioPrefix::StockOffline(bound) => waypoints::multiplayer_start_waypoints(
                bound.projection().active_scenario_waypoints(),
            )
            .into_iter()
            .map(|wp| (wp.index, (wp.rx, wp.ry)))
            .collect(),
            FreshScenarioPrefix::Campaign { .. } => Default::default(),
        },
        pixel_conversion_bounds: Default::default(),
        lighting: crate::sim::scenario_session::ScenarioLightingState::from_map(&lighting_profiles),
        ..Default::default()
    }
    .with_authored_special_flags(
        &map.special_flags,
        slot_launch.is_some_and(|launch| launch.session().options.harvester_truce),
        game_mode,
        recorded_tiberium,
    );
    let bootstrap_rng = ScenarioBootstrapRng::new(seed);
    let (mut sim, scenario_prefix_projection) = bootstrap_rng
        .into_fresh_staged_simulation(&descriptor, prefix)
        .map_err(|error| match (manifest, &error) {
            (Some(stage), FreshScenarioPrefixError::DuplicateCampaignHouse(_)) => {
                HeadlessLoadError::Manifest(stage.map_error(
                    error.to_string(),
                    "Give every entry in the map's [Houses] list a distinct name",
                ))
            }
            _ => HeadlessLoadError::Runtime(format!("stage authored Simulation: {error}")),
        })?;
    // CreateHouses687FCE..688092 gives WOL humans their node name; other
    // modes use "<human player>". The House owner hashes that native identity,
    // so restoring GameMode after construction cannot reconstruct a WOL start.
    if let Some(launch) = slot_launch {
        sim.install_session_admission(
            game_mode,
            mode_class,
            launch
                .rule_policy_override()
                .unwrap_or_else(|| game_mode.stock_rule_policy(mode_class)),
        );
        if let Some(start) = launch.network_start() {
            if !game_mode.execution_topology().is_lockstep() {
                return Err("Offline launch has lockstep start settings"
                    .to_owned()
                    .into());
            }
            start.install(&mut sim);
        }
    }
    if let Some(checkpoint) = accepted_native_id_prefix
        && campaign.is_none()
    {
        sim.install_accepted_native_id_prefix(checkpoint)
            .map_err(|error| format!("replay native-ID prefix: {error}"))?;
    }
    let shared_cell_dummy = crate::map::resolved_terrain::SharedCellDummy::fresh();
    shared_cell_dummy.reconstruct_for_map_resize();
    sim.bind_shared_cell_dummy(shared_cell_dummy.clone());
    sim.session.install_waypoints(&map.waypoints);
    sim.initialize_trigger_definitions(
        &map,
        &team_ai_registry,
        Some(audio_definitions.eva()),
        Some(audio_definitions.sounds().as_ref()),
        Some(&themes),
    );
    // The Wasm modules prepared with the rules (RFC 0001).
    sim.install_scenario_ext_modules(&rules, ext_modules, processed_rules_ini)?;
    let (mut scenario_fill_rng, variant_main_rng) = sim.terrain_load_draws();
    let mut scenario_fill_ranged =
        |low, high| scenario_fill_rng.next_range_u32_inclusive(low, high);
    let mut variant_draw = move || variant_main_rng.next_u32();
    let mut variant_selector_cache = TileVariantSelectorCache::default();
    let mut variant_selector = variant_selector_cache.begin_load(&mut variant_draw);
    let terrain_fill =
        ResolvedTerrainGrid::build_pending_authored_with_variant_selector_and_shared_dummy(
            &map,
            Some(&theater),
            Some(&assets),
            Some(&rules.terrain_rules),
            Some(rules.overlay_registry()),
            true,
            rules.general.cliff_back_impassability,
            &mut scenario_fill_ranged,
            &mut variant_selector,
            shared_cell_dummy,
        );
    drop(variant_draw);

    // Pending authored Fill has no eager Tile##Anim list. Bind damage-fire
    // roots now and let the authored host bind each actually reached map Anim
    // synchronously before its native constructor spends an ID.
    let scheduler_roots = crate::map::resolved_terrain::scheduler_anim_roots(&rules, &[]);
    rules.bind_scheduler_anim_assets(
        &scheduler_roots,
        &assets,
        theater.extension,
        &map.header.theater,
    );
    // Every other AnimClass producer and the building animations: tolerant pass,
    // after the strict one, which rewrites the scheduler-owned set wholesale.
    let tolerant_roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&rules);
    let unbound_explosion_roots = rules.bind_anim_class_assets(
        &tolerant_roots,
        &assets,
        theater.extension,
        &map.header.theater,
    );
    crate::rules::effect_asset_catalog::log_unbound_combat_explosion_roots(unbound_explosion_roots);
    let mut authored_anim_roots =
        crate::map::actions::trigger_anim_class_roots(&rules, &map.actions);
    authored_anim_roots.extend(team_ai_registry.script_anim_class_roots(&rules));
    rules.bind_anim_class_assets(
        &authored_anim_roots,
        &assets,
        theater.extension,
        &map.header.theater,
    );
    let (populated_smudge_dims, fallback_smudge_dims) =
        rules.populate_anim_frame_dims(&assets, theater.extension, &map.header.theater);
    log::info!(
        "Anim frame dims: {} populated, {} fallback (defaults to 30x30)",
        populated_smudge_dims,
        fallback_smudge_dims,
    );
    rules.bind_effect_assets(&assets, theater.extension, &map.header.theater);
    rules.bind_building_buildup_assets(&assets, &map.header.theater);
    rules.bind_building_rubble_assets(&assets, theater.extension, &map.header.theater);
    rules.bind_terrain_assets(
        &assets,
        theater.extension,
        crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
    );
    rules.bind_alpha_images(&assets);
    let overlay_shp_ids =
        rules.resolved_overlay_shp_ids(&assets, theater.extension, &map.header.theater);
    sim.construct_native_map_tubes(&map.ini)
        .map_err(|error| format!("construct native [Tubes]: {error}"))?;
    let bridge_mode = if campaign.is_some() {
        crate::map::basic::BridgeDestroyabilityMode::CampaignOrEditor
    } else {
        crate::map::basic::BridgeDestroyabilityMode::SkirmishOrMultiplayer {
            bridge_destruction: true,
        }
    };
    let signed_new_ini_format = map.basic.new_ini_format.unwrap_or(0);
    let cliff_back_impassability = rules.general.cliff_back_impassability;
    let resolved_terrain = crate::sim::runtime::finalize_and_populate_staged_authored_scenario(
        &mut sim,
        &mut map,
        terrain_fill,
        &theater,
        &assets,
        &mut rules,
        native_rules_owner,
        &overlay_shp_ids,
        signed_new_ini_format,
        true,
        cliff_back_impassability,
        theater.extension,
        &descriptor.theater,
        bridge_mode,
        &descriptor,
        |sim, rules| {
            if let Some(launch) = slot_launch {
                crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
                    sim,
                    &house_roster,
                    rules,
                    launch,
                );
            }
        },
    )
    .map_err(|error| format!("finalize authored headless load: {error}"))?;
    // Match the ordinary app's pre-launch binding: production options need
    // identities for unspawned types too, and snapshots carry this interner.
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.install_team_ai_registry(&team_ai_registry, &rules);
    if let (Some(launch), Some(projection)) = (slot_launch, scenario_prefix_projection.as_ref()) {
        crate::sim::scenario_bootstrap::apply_pre_fill_scenario_prefix_launch_session(
            &mut sim,
            &map,
            &house_roster,
            &rules,
            &resolved_terrain,
            launch,
            projection,
        );
    }
    let post_map = crate::sim::runtime::finalize_constructed_scenario(
        &mut sim,
        &map,
        &rules,
        &house_roster,
        descriptor.rule_policy,
        slot_launch,
        campaign.map(AuthoredCampaignStart::carry_over),
    )
    .map_err(|error| error.to_string())?;
    if !post_map.navigation_published {
        return Err("publish headless post-map navigation".to_owned().into());
    }
    if sim.path_grid().is_none() {
        return Err("headless post-map navigation is unavailable"
            .to_owned()
            .into());
    }
    // MapHouses has already spent its House and Super IDs before Resize.
    // Replay must rebuild that prefix from the same rules, then check it at
    // the map-read fence rather than replacing the live cursor afterwards.
    if let Some(checkpoint) = accepted_native_id_prefix
        && campaign.is_some()
        && sim.native_identity_prefix_checkpoint() != Some(checkpoint)
    {
        return Err(
            "replay campaign native-ID prefix differs from the reconstructed House roster"
                .to_owned()
                .into(),
        );
    }
    if campaign.is_some() {
        // The author runner dispatches the canonical source roster every
        // logic frame without waiting for a transport or reserving a lead.
        let sources: Vec<_> = sim
            .session
            .network_sources(sim.houses.len())
            .map(|(source, _)| source)
            .collect();
        sim.install_network_timing(0);
        sim.network_command_queues()
            .install_timing(0, std::num::NonZeroU8::MIN, sources);
    }
    sim.session.publish_started();
    Ok(HeadlessScenario {
        runtime: crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(crate::sim::runtime::SimResources {
                terrain_template: None,
                rules,
            }),
        },
        map,
        source,
    })
}

impl HeadlessScenario {
    /// Advance one committed simulation frame with no player commands,
    /// through the same bound-resource runtime transaction the app uses.
    pub fn tick(&mut self) {
        let _ = self
            .runtime
            .advance_frame(
                &[],
                SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("simulation frame failed; prior world mutations remain");
    }
}

#[cfg(all(test, tests_scenario))]
mod retail_construction_tests {
    use super::*;
    use crate::sim::rng::SimRng;

    /// A synthetic map through the load in production order, with production
    /// functions only: stage the one `Simulation`, let terrain Fill draw from
    /// it, then populate it. No theater, assets or rules are needed, which the
    /// retail funnel (`load`) cannot do without.
    ///
    /// Active YR `MapClass::Clear @ 0x00565B00` clears the fixed cell table, then
    /// `MapClass::Resize @ 0x00565C10` allocates the complete Size diamond before
    /// IsoMapPack records overwrite it (allocation loop `0x0056639E..0x00566451`).
    fn stage_fill_populate<F>(
        map: &MapFile,
        theater_name: &str,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        bridge_destroyability_mode: crate::map::basic::BridgeDestroyabilityMode,
        descriptor: ScenarioDescriptor,
        initialize_houses_before_objects: F,
    ) -> (Simulation, ResolvedTerrainGrid)
    where
        F: FnOnce(&mut Simulation),
    {
        // Native Resize constructs a square cell-array extent of SizeW+SizeH;
        // the descriptor carries it before Fill exists, as the app load does.
        let bounds =
            crate::sim::scenario_bootstrap::NativeStartBounds::from_map_header(&map.header)
                .expect("map Size produces a fresh cell array");
        let extent = bounds.min_rx + bounds.width;
        let descriptor = ScenarioDescriptor {
            map_width: extent,
            map_height: extent,
            ..descriptor
        };
        let mut sim = ScenarioBootstrapRng::new(descriptor.seed).into_simulation(&descriptor);
        // This synthetic fixture omits the production native Rules prefix.
        *sim.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
        let resolved = {
            let (mut scenario_fill_rng, variant_main_rng) = sim.terrain_load_draws();
            let mut scenario_fill_ranged =
                |low, high| scenario_fill_rng.next_range_u32_inclusive(low, high);
            let mut variant_draw = move || variant_main_rng.next_u32();
            let mut variant_selector_cache = TileVariantSelectorCache::default();
            let mut variant_selector = variant_selector_cache.begin_load(&mut variant_draw);
            let shared_cell_dummy = crate::map::resolved_terrain::SharedCellDummy::fresh();
            shared_cell_dummy.reconstruct_for_map_resize();
            ResolvedTerrainGrid::build_with_variant_selector_and_shared_dummy(
                map,
                None,
                None,
                None,
                None,
                None,
                false,
                2,
                &mut scenario_fill_ranged,
                &mut variant_selector,
                shared_cell_dummy,
                crate::map::resolved_terrain::OverlayLoadSource::Authored,
                descriptor.pixel_conversion_bounds,
            )
        };
        assert_eq!(
            (resolved.width(), resolved.height()),
            (extent, extent),
            "Fill allocates the extent the descriptor announced"
        );
        crate::sim::runtime::populate_staged_fixture(
            &mut sim,
            map,
            &resolved,
            theater_name,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            None,
            None,
            bridge_destroyability_mode,
            &descriptor,
            None,
            initialize_houses_before_objects,
        )
        .expect("fixed-map Techno constructor projection cannot fail");
        (sim, resolved)
    }

    /// One valid LZO chunk whose decompressed bytes are the `(0, 0)`
    /// IsoMapPack terminator, so the parsed map has no explicit cell records.
    const EMPTY_ISO_MAP_PACK: &str = "CAAEABUAAAAAEQAA";

    #[test]
    fn free_radar_map_reload_and_recording_callback_rebuild_scenario_authority() {
        use crate::sim::replay::{NativeReplayHeader, NativeReplayStream};
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n",
            ))
            .unwrap();
        // A native recording supplies identity/seed to a normal-load callback.
        // This exercises that API with the actual GPU-free construction funnel;
        // the app's native recording UI/loader is not yet connected to it.
        for (key, expected) in [
            ("FreeRadar=yes\n", true),
            ("", false),
            ("FreeRadar=no\n", false),
            ("FreeRadar=invalid\n", false),
        ] {
            let map_bytes = format!(
                "[Basic]\n{key}[Map]\nTheater=TEMPERATE\nSize=0,0,2,2\nLocalSize=0,0,2,2\nFill=Water\n[IsoMapPack5]\n1={EMPTY_ISO_MAP_PACK}\n"
            );
            let map = MapFile::from_bytes(map_bytes.as_bytes()).unwrap();
            let header = NativeReplayHeader::new(0x12345678, "radar.map");
            let recording = header.encode();
            let playback = NativeReplayStream::initialize(
                &recording,
                NativeReplayHeader::default(),
                |loaded| {
                    let descriptor = ScenarioDescriptor {
                        free_radar: map.basic.free_radar.unwrap_or(false),
                        ..ScenarioDescriptor::from_native_replay_header(loaded)
                    };
                    let (sim, _terrain) = stage_fill_populate(
                        &map,
                        "TEMPERATE",
                        Some(&rules),
                        crate::map::basic::BridgeDestroyabilityMode::CampaignOrEditor,
                        descriptor,
                        |sim| {
                            let americans = sim.interner.intern("Americans");
                            sim.houses
                                .register(crate::sim::house_state::HouseState::new(
                                    americans, 0, None, true, 0, 10,
                                ));
                        },
                    );
                    Ok::<_, ()>(sim)
                },
            )
            .unwrap();
            assert_eq!(playback.state.session.free_radar(), expected);
            // House 0x00508DF0 reads Scenario FreeRadar when the House's
            // first update rechecks radar.
            let mut sim = playback.state;
            sim.advance_tick(&[], Some(&rules), None, None, 0);
            assert_eq!(
                crate::sim::radar::has_radar_for_owner(&sim, &rules, "Americans"),
                expected
            );
            assert_eq!(sim.session.map_name(), "radar.map");
        }
    }

    #[test]
    fn headless_battle_launch_is_the_exact_single_local_stock_session() {
        let launch = crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(
            battle_session("TEST.MAP", &[]),
        )
        .expect("one-player Battle launch");
        let session = launch.session();

        assert_eq!(session.mode.id, 1);
        assert_eq!(session.mode.override_file, "MPBattleMD.ini");
        assert_eq!(session.selected_map_file.as_deref(), Some("TEST.MAP"));
        assert!(session.opponents.is_empty());
        assert_eq!(session.local_slot().color_index, 0);
    }

    #[test]
    fn gsi_04_01_headless_sparse_water_load_materializes_and_draws_on_the_staged_owner() {
        let seed = 0x0401_5EED;
        let map_bytes = format!(
            "[Map]\n\
             Theater=TEMPERATE\n\
             Size=0,0,2,1\n\
             LocalSize=0,0,2,1\n\
             Fill=Water\n\
             [IsoMapPack5]\n\
             1={EMPTY_ISO_MAP_PACK}\n"
        );
        let map = MapFile::from_bytes(map_bytes.as_bytes()).expect("parse sparse INI map");
        assert!(
            map.cells.is_empty(),
            "fixture has no explicit terrain cells"
        );

        let descriptor = ScenarioDescriptor {
            seed,
            ..ScenarioDescriptor::default()
        };
        let (sim, resolved) = stage_fill_populate(
            &map,
            &map.header.theater,
            None,
            crate::map::basic::BridgeDestroyabilityMode::SkirmishOrMultiplayer {
                bridge_destruction: true,
            },
            descriptor,
            |_| {},
        );
        assert_eq!(
            (resolved.width(), resolved.height()),
            (3, 3),
            "the canonical cell array spans the Size diamond's highest coordinate"
        );
        let mut allocated: Vec<_> = resolved.iter().map(|cell| (cell.rx, cell.ry)).collect();
        allocated.sort_unstable();
        assert_eq!(allocated, vec![(1, 2), (2, 1), (2, 2)]);

        let mut expected_scenario = SimRng::new(u64::from(seed));
        for _ in 0..3 {
            let _ = expected_scenario.next_range_u32_inclusive(0, 3);
        }
        let state = sim.rng_state();
        assert_eq!(state.scenario, expected_scenario.logical_state());
        assert_eq!(
            state.main,
            SimRng::new(u64::from(seed)).logical_state(),
            "no theater TMP selection means the Main cursor stays at its seed"
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_signed_terrain_alias_uses_the_real_cell_chain_through_restore_and_pickup() {
        use crate::map::source::test_support::TestDirectory;
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::world::UninitContext;
        use crate::util::ini_writer::{replace_ini_section, set_ini_values};

        let Some((ra2, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let bytes = assets.resolve_ref("XXmas.MAP").unwrap().bytes;
        let bytes = set_ini_values(bytes, "Basic", &[("NewINIFormat", "4")]);
        let directory = TestDirectory::new("signed-terrain-alias");
        let bytes = replace_ini_section(
            &bytes,
            "Structures",
            &[(
                "0",
                "Neutral,GAPOWR,256,26,60,0,None,1,0,1,0,0,None,None,None,0,0",
            )],
        );
        directory.write(
            "alias.map",
            &replace_ini_section(
                &bytes,
                "Terrain",
                &[
                    ("-65474999", "TREE01"),
                    ("60026", "TREE01"),
                    ("-65433999", "TREE01"),
                ],
            ),
        );
        let scene = load(
            &ra2,
            directory.path().join("alias.map").to_str().unwrap(),
            31,
        )
        .unwrap();
        let sim = scene.sim();
        let alias = sim.terrain_objects().objects().values().next().unwrap();
        let alias_id = alias.stable_id();
        // ReadMap71CB10 narrows quotient-65474 to word62; signed center
        // (-999*256+128,62*256+128) derives(-998,62). Map5657A0's fixed
        // index62*512-998 is the ordinary allocated slot(26,60).
        let coord = alias.world_coord();
        assert_eq!((coord.x, coord.y), (-255616, 16000));
        assert_eq!(alias.cell(), ((-998i16) as u16, 62));
        let ordinary_id = sim.terrain_objects().id_at((26, 60)).unwrap();
        let hole_id = sim
            .terrain_objects()
            .objects()
            .values()
            .last()
            .unwrap()
            .stable_id();
        assert_ne!(ordinary_id, alias_id);
        assert_eq!(
            coord.z,
            sim.terrain_objects()
                .get(ordinary_id)
                .unwrap()
                .world_coord()
                .z,
            "both locations query the same native ground receiver"
        );
        assert_eq!(
            sim.terrain_objects()
                .members_at((26, 60))
                .collect::<Vec<_>>(),
            [ordinary_id, alias_id]
        );
        assert_eq!(sim.terrain_objects().cell_index().len(), 1);
        use crate::sim::occupancy::CellObjectMember;
        let building = sim
            .occupancy()
            .first_building_on_layer(
                26,
                60,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            )
            .unwrap();
        assert_eq!(
            sim.next_cell_object(CellObjectMember::Terrain(ordinary_id)),
            Some(CellObjectMember::Terrain(alias_id))
        );
        assert_eq!(
            sim.next_cell_object(CellObjectMember::Terrain(alias_id)),
            Some(CellObjectMember::Entity(building)),
            "canonical Cell+E4 list continues into its appended Building"
        );
        let rules = &scene.runtime.resources.rules;
        let bytes = GameSnapshot::save_validated(
            sim,
            0,
            rules.simulation_config_hash(),
            "signed Terrain alias",
            0,
        );
        let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
        loaded.restore_after_snapshot_load().unwrap();
        loaded.rebuild_caches_after_load(
            sim.resolved_terrain().unwrap().clone(),
            Default::default(),
            rules,
        );
        loaded
            .restore_map_authority_after_snapshot_load(rules, rules.overlay_registry(), None)
            .unwrap();
        loaded.resolve_type_handles(rules);
        assert_eq!(
            loaded
                .terrain_objects()
                .members_at((26, 60))
                .collect::<Vec<_>>(),
            [ordinary_id, alias_id]
        );
        let warhead_ref = loaded.interner.intern("HE");
        loaded.commit_direct_terrain_damage_receiver(
            rules,
            Some(rules.overlay_registry()),
            crate::sim::combat::TerrainDamageEvent {
                damage_writeback: None,
                stable_id: alias_id,
                rx: 26,
                ry: 60,
                damage: 1,
                distance_leptons: 0,
                warhead_ref,
                near_center_ic_isolation_eligible: false,
            },
            true,
            &mut Default::default(),
        );
        assert_eq!(
            loaded.terrain_objects().get(alias_id).unwrap().health(),
            alias.health() - 1
        );
        loaded.dirty_cells.clear_radar_for_test();
        loaded.uninit_with_context(alias_id, UninitContext::new(rules));
        assert_eq!(
            loaded
                .terrain_objects()
                .members_at((26, 60))
                .collect::<Vec<_>>(),
            [ordinary_id]
        );
        assert_eq!(loaded.dirty_cells.radar(), [alias.cell()]);
        loaded.process_pending_delete_with(rules, &mut Default::default(), 1, true);
        assert!(loaded.terrain_objects().get(alias_id).is_none());
        assert!(loaded.terrain_objects().get(ordinary_id).unwrap().is_live());
        assert_eq!(
            loaded.next_cell_object(CellObjectMember::Terrain(ordinary_id)),
            Some(CellObjectMember::Entity(building))
        );

        // Native71CA42/51 is independent of Map allocation. This second
        // source derives(-998,103): Map fixed512 selects the hole(26,101),
        // but the retained157-stride zone record selects allocated(101,96).
        let terrain = loaded.resolved_terrain().unwrap();
        assert!(terrain.native_fixed_cell_index(26, 101).is_none());
        assert!(terrain.native_fixed_cell_index(101, 96).is_some());
        let zones = loaded.map.zone_grid.as_mut().unwrap();
        let width = usize::from(zones.width());
        let target = 96 * width + 101;
        let base = zones.base_topology_mut_for_test();
        let cluster = base.zone_ids().iter().copied().find(|&id| id > 1).unwrap();
        base.movement_classes_mut_for_test()[target] =
            crate::map::resolved_terrain::zone_class::GROUND;
        base.zone_ids_mut_for_test()[target] = 0;
        for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
            let index = ((96 + dy) as usize) * width + (101 + dx) as usize;
            base.movement_classes_mut_for_test()[index] =
                crate::map::resolved_terrain::zone_class::GROUND;
            base.zone_ids_mut_for_test()[index] = cluster;
        }
        loaded.uninit_with_context(hole_id, UninitContext::new(rules));
        assert_eq!(
            loaded
                .map
                .zone_grid
                .as_mut()
                .unwrap()
                .base_topology_mut_for_test()
                .zone_ids()[target],
            cluster,
            "AssignOrphaned must repair its retained zone receiver after Dummy Recalc"
        );
    }

    /// F09 certification: the shared GPU-free funnel produces a deterministic,
    /// fully populated headless scenario on a retail map. Two loads of the same
    /// map and seed must yield identical parity digests at construction and on
    /// every tick, and the construction gains the funnel promises — stock launch
    /// houses, overlay/smudge/bridge authority, published navigation — must all
    /// be present. App-vs-headless assembly drift is prevented structurally:
    /// both call `finalize_and_populate_staged_authored_scenario` followed by
    /// `finalize_constructed_scenario`.
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_headless_funnel_construction_is_deterministic_and_populated() {
        let ra2 = std::path::PathBuf::from(
            std::env::var("RA2_DIR").expect("set RA2_DIR to the retail RA2/YR install directory"),
        );
        let seed = 0x00C0_FFEE;
        let mut a = load(&ra2, "Dustbowl.mmx", seed).expect("first headless load");
        let mut b = load(&ra2, "Dustbowl.mmx", seed).expect("second headless load");

        let rules = &a.runtime.resources.rules;
        for name in rules
            .infantry_ids
            .iter()
            .chain(&rules.vehicle_ids)
            .chain(&rules.aircraft_ids)
            .chain(&rules.building_ids)
        {
            let id = a
                .sim()
                .interner
                .get(name)
                .expect("bound unspawned type identity");
            assert!(a.sim().interner.resolve(id).eq_ignore_ascii_case(name));
            assert_eq!(
                a.sim().object_type(id, rules).map(|object| &object.id),
                rules.object(name).map(|object| &object.id)
            );
        }
        assert!(
            a.sim().resolved_rule_handles().is_some(),
            "headless combat rule bindings"
        );
        assert_eq!(rules.general.metallic_debris.len(), 15);
        assert_eq!(
            rules.general.metallic_debris.last().map(String::as_str),
            Some("D")
        );
        let d = rules
            .art()
            .anim_runtime_config("D")
            .expect("native unread type receipt");
        assert!(!d.art_body_read);
        assert!(!d.bouncer);
        assert_eq!(d.raw_shp_frame_count, None);
        assert!(rules.art().scheduler_anim_types().contains("D"));
        assert_eq!(
            rules.simulation_config_hash(),
            b.runtime.resources.rules.simulation_config_hash(),
            "each fresh load publishes the same final bound ART owner"
        );

        assert_eq!(
            a.sim().parity_digest(),
            b.sim().parity_digest(),
            "same map+seed must produce an identical construction fingerprint"
        );
        assert!(
            !a.sim().houses.is_empty(),
            "map-roster houses must be constructed before objects"
        );
        assert!(
            a.sim().map.overlay_grid.is_some(),
            "overlay authority must be installed by the shared finalization"
        );
        assert!(
            a.sim().map.smudge_grid.is_some(),
            "smudge authority must be installed by the shared finalization"
        );
        assert!(
            a.sim().map.bridge_state.is_some(),
            "bridge runtime state must be constructed by the funnel"
        );
        assert!(
            a.sim().authored_tiberium_value_total().is_some(),
            "authored Full_Init stores the value-only InitCellAttributes(0) total"
        );

        for tick in 0..30u32 {
            a.tick();
            b.tick();
            assert_eq!(
                a.sim().parity_digest(),
                b.sim().parity_digest(),
                "runtime-backed headless execution diverged at tick {tick}"
            );
        }

        // The same pair as a LAN session, whose GameMode takes the multiplayer
        // Queue_AI route: both instances store an identical retail sync
        // checksum every frame.
        for scenario in [&mut a, &mut b] {
            let session = &mut scenario.runtime.simulation.session;
            session.set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
            session.install_network_timing(10);
        }
        for tick in 0..60u32 {
            let [checksum_a, checksum_b] = [&mut a, &mut b].map(|scenario| {
                tick_with_due_commands(scenario)
                    .multiplayer_checksum
                    .expect("multiplayer route checksums every frame")
            });
            assert!(
                checksum_a.checksum.is_ok(),
                "retail registries cover every display/Logic entry: {checksum_a:?}"
            );
            assert_eq!(
                checksum_a, checksum_b,
                "multiplayer sync checksum diverged at tick {tick}"
            );
        }
    }

    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_authored_terrain_anims_consume_the_final_bound_art_owner() {
        let ra2 = std::path::PathBuf::from(
            std::env::var("RA2_DIR").expect("set RA2_DIR to the retail RA2/YR install directory"),
        );
        // Stock Anytown supplies waterfall tiles. Exercise the full authored
        // finalizer, whose pending Fill has no eagerly constructed tile Anims.
        let scenario = load(&ra2, "XMP03T4.MAP", 0x00C0_FFEE).expect("Anytown headless load");
        let rules = &scenario.runtime.resources.rules;
        let mut terrain_anims = 0;
        for (id, anim) in scenario
            .sim()
            .anims()
            .filter(|(_, anim)| anim.terrain_attached())
        {
            terrain_anims += 1;
            let name = scenario.sim().interner.resolve(anim.type_id());
            let config = rules
                .art()
                .anim_runtime_config(name)
                .expect("bound terrain type");
            assert!(rules.art().scheduler_anim_types().contains(name));
            assert!(config.art_body_read && config.raw_shp_frame_count.is_some());
            assert_eq!(anim.effective_end(), config.end, "{name} final bound End");
            assert_eq!(
                anim.effective_loop_end(),
                config.loop_end,
                "{name} final bound LoopEnd"
            );
            assert!(anim.use_cell_drawer());
            assert!(scenario.sim().anim_display_layer(*id, rules).is_some());
        }
        assert!(
            terrain_anims > 0,
            "retail finalizer coverage must not be vacuous"
        );
        eprintln!("Anytown final bound ART owner: {terrain_anims} live terrain Anims");
    }

    /// XMP03T4 with the local house idle, as `configure` adjusts the battle
    /// session, against the computer `opponents`. Returns the computer houses.
    fn retail_battle(
        configure: impl FnOnce(&mut crate::skirmish_launch::SkirmishLaunchSession),
        opponents: &[(
            crate::skirmish_launch::LaunchCountry,
            crate::skirmish_launch::AiDifficulty,
        )],
    ) -> (HeadlessScenario, Vec<crate::sim::intern::InternedId>) {
        use crate::sim::intern::InternedId;

        let ra2 = std::path::PathBuf::from(
            std::env::var("RA2_DIR").expect("set RA2_DIR to the retail RA2/YR install directory"),
        );
        // A four-start map: fewer start waypoints than houses would seed the
        // extra starts at random, which the lobby never allows.
        let map = "XMP03T4.MAP";
        let mut session = battle_session(map, opponents);
        configure(&mut session);
        let scenario = load_session(&ra2, map, 0x00C0_FFEE, session).unwrap();
        let computers: Vec<InternedId> = scenario
            .sim()
            .houses
            .iter()
            .filter(|(_, house)| !house.is_human() && !house.multiplay_passive())
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(computers.len(), opponents.len());
        (scenario, computers)
    }

    /// The first house of `country`.
    fn house_of(sim: &Simulation, country: &str) -> crate::sim::intern::InternedId {
        let country_id = sim.interner.get(country).expect("retail country interned");
        sim.houses
            .iter()
            .find(|(_, house)| house.country() == Some(country_id))
            .map(|(&id, _)| id)
            .expect("a house of the country")
    }

    /// The "Soviet MCV" team (`043F83EC-G`) of a Hard Soviet AI on XMP03T4,
    /// with an SMCV spawned beside the standing base for it and the house's
    /// `AutoBaseBuilding` latch cleared, so neither UnitClass::AI's Hunt
    /// queue nor Mission_Guard's Unload arm deploys the MCV. Put on line 1,
    /// action 9 asks the yard to stand at the MCV's own cell and orders it
    /// to Unload; Mission_Unload deploys it, it leaves the team as a yard, and
    /// the team, empty, is done.
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_soviet_mcv_team_deploys_its_mcv_by_action_9() {
        use crate::sim::mission::{MissionId, MissionType};
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

        let (mut scenario, _) =
            retail_battle(|_| {}, &[(LaunchCountry::Russia, AiDifficulty::Hard)]);
        for _ in 0..1500 {
            scenario.tick();
        }
        let yards = |sim: &Simulation, owner| -> usize {
            sim.entities()
                .values()
                .filter(|entity| {
                    !entity.death.is_dying()
                        && entity.owner() == owner
                        && sim.interner.resolve(entity.type_ref()) == "NACNST"
                })
                .count()
        };
        let runtime = &mut scenario.runtime;
        let (sim, resources) = (&mut runtime.simulation, &runtime.resources);
        let soviet = house_of(sim, "Russians");
        let standing = yards(sim, soviet);
        let house = sim.houses.get_mut(&soviet).expect("the Soviet house");
        house.set_ai_activation_for_test(crate::sim::house_state::HouseAiActivationLatches {
            auto_base_building: false,
            ..house.ai_activation()
        });
        // The first cell near the base where a yard can stand from every
        // origin within a cell of it: the MCV's own cell (action 9's test),
        // Deploy's (-1, -1), and a cell of drift.
        let yard = resources.rules.object("NACNST").expect("retail NACNST");
        let (bx, by) = sim.houses[&soviet]
            .base_center()
            .expect("the base has a centre");
        let mut around: Vec<(i32, i32)> = (0..1681).map(|n| (n % 41 - 20, n / 41 - 20)).collect();
        around.sort_by_key(|&(dx, dy)| (dx * dx + dy * dy, dy, dx));
        let (rx, ry) = around
            .into_iter()
            .map(|(dx, dy)| (i32::from(bx) + dx, i32::from(by) + dy))
            .find(|&(rx, ry)| {
                (-1..=1).all(|dy| {
                    (-1..=1).all(|dx| {
                        let (Ok(x), Ok(y)) = (i16::try_from(rx + dx), i16::try_from(ry + dy))
                        else {
                            return false;
                        };
                        sim.can_place_building_at_for_test(&resources.rules, yard, (x, y))
                    })
                })
            })
            .and_then(|(rx, ry)| Some((u16::try_from(rx).ok()?, u16::try_from(ry).ok()?)))
            .expect("room for a yard near the base");
        let z = sim.terrain_cell_level(rx, ry).unwrap_or(0);
        let owner = sim.interner.resolve(soviet).to_string();
        let mcv = sim
            .spawn_object_at_height("SMCV", &owner, rx, ry, 0, z, &resources.rules)
            .expect("the MCV spawns");
        let team_type = sim
            .interner
            .get("043F83EC-G")
            .expect("retail TeamType interned");
        let team = sim
            .create_team(team_type, Some(soviet), &resources.rules)
            .or_else(|| {
                sim.team_script_vm
                    .teams_in_order()
                    .find(|team| team.team_type_id() == Some(team_type) && team.owner() == soviet)
                    .map(|team| team.id())
            })
            .expect("a team of the TeamType");
        // A full team forms and starts its script over (`0x006E91AD..
        // 0x006E91F5`), so it is put on line 1 once formed.
        let mut joined = None;
        for frame in 1..=60u32 {
            scenario.tick();
            if scenario
                .sim()
                .team_script_vm
                .team(team)
                .is_some_and(|line| line.formed() && line.members().any(|id| id == mcv))
            {
                joined = Some(frame);
                break;
            }
        }
        assert!(joined.is_some(), "the MCV never joined the team");
        scenario
            .runtime
            .simulation
            .team_script_vm
            .seek_line_for_test(team, 1);
        let (mut ordered, mut deployed, mut done) = (None, None, None);
        for frame in 1..=1_500u32 {
            scenario.tick();
            let sim = scenario.sim();
            let line = sim.team_script_vm.team(team);
            if ordered.is_none()
                && line.is_some_and(|line| line.cursor() == 1)
                && sim.entities().get(mcv).is_some_and(|entity| {
                    entity.mission.effective() == MissionId::from_known(MissionType::Unload)
                })
            {
                ordered = Some(frame);
            }
            if deployed.is_none() && yards(sim, soviet) > standing {
                deployed = Some(frame);
            }
            if done.is_none() && line.is_none_or(|line| line.cursor() >= 2) {
                done = Some(frame);
            }
            if deployed.is_some() && done.is_some() {
                break;
            }
        }
        eprintln!(
            "MCV team, house routes off, MCV at ({rx},{ry}): joined at {joined:?}, Unload on \
             action 9 at {ordered:?}, deployed at {deployed:?}, done at {done:?}"
        );
        assert!(
            ordered.is_some(),
            "action 9 never ordered the MCV to Unload"
        );
        assert!(deployed.is_some(), "the MCV did not deploy");
        assert!(done.is_some(), "the team stayed on its script");
    }

    /// Advances one frame with the commands now due, as `tick` does with none.
    fn tick_with_due_commands(
        scenario: &mut HeadlessScenario,
    ) -> crate::sim::world::SimFrameOutput {
        let commands = scenario.runtime.simulation.take_due_commands();
        scenario
            .runtime
            .advance_frame(
                &commands,
                SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("simulation frame failed")
    }
}

#[cfg(all(test, tests_scenario))]
mod launch_special_flags_tests {
    use super::*;

    #[test]
    #[ignore = "slow; CI runs it"]
    fn fresh_offline_battle_uses_the_unaccelerated_retail_ore_timers() {
        let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let map = "XMP03T4.MAP";
        let launch = battle_session(
            map,
            &[(
                crate::skirmish_launch::LaunchCountry::Russia,
                crate::skirmish_launch::AiDifficulty::Easy,
            )],
        );
        let mut battle = load_session(&retail, map, 1, launch).expect("stock Anytown Battle");
        battle.tick();

        let types = &battle.runtime.resources.rules.tiberium_types;
        let state = battle.sim().ore_growth_state.native_tiberium_state();
        let durations = ["Riparius", "Cruentus"].map(|name| {
            let id = types.id_by_name(name).expect("stock resource type");
            state.classes[id.0 as usize].growth_timer.duration()
        });
        assert_eq!(durations, [2200, 10000]);
        assert!(battle.sim().session().tiberium_spreads_flag());
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn replay_restores_the_ore_cadence_of_an_accelerated_solo_start() {
        use crate::sim::replay::{ReplayLaunchInput, ReplayLog, ReplayRunner};

        let Some((retail, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let map = "XMP03T4.MAP";
        let launch = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
        let slots = MatchLaunchDescriptor::from_resolved(launch.clone()).unwrap();
        // A solo Battle following a network game has the same flags as a v6
        // solo recording made before fresh offline staging was distinguished.
        let mut battle = load_with_inputs(
            &retail,
            map,
            1,
            HeadlessLaunch::Slots(&slots),
            &mut assets,
            ScenarioGameMode::Skirmish,
            None,
            None,
            None,
            Some(TiberiumFlags::NETWORK_PREGAME),
        )
        .unwrap();
        let log =
            ReplayRunner::record_authored_match(&mut battle, ReplayLaunchInput::Slots(&launch), 1)
                .unwrap();
        let mut bytes = Vec::new();
        log.write_json(&mut bytes).unwrap();
        let recorded = ReplayLog::decode_json(&bytes).unwrap();
        assert_eq!(
            ReplayRunner::verify(&retail, &recorded, None)
                .unwrap()
                .checked_hashes,
            1
        );
    }

    /// The nonzero game mode's session-flags replacement (`0x00687C16..
    /// 0x00687C29`) for Scenario bit `0x800`: `PregameSetup` stores the
    /// session's Harvester Truce byte (`0x00A8B31D`) in the staging word
    /// (`0x005E7495..0x005E74D4`), and the launch copies it over the map's
    /// flags. A launched session with the truce on carries the bit; the
    /// default skirmish session — whose dialog clears the byte
    /// (`0x006AD89D`) — leaves it clear.
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn headless_launch_harvester_truce_sets_the_scenario_bit() {
        let root = std::path::PathBuf::from(
            std::env::var("RA2_DIR").expect("set RA2_DIR to the retail RA2/YR install directory"),
        );
        let mut truce = battle_session(
            "XMP03T4.MAP",
            &[(
                crate::skirmish_launch::LaunchCountry::America,
                crate::skirmish_launch::AiDifficulty::Easy,
            )],
        );
        truce.options.harvester_truce = true;
        let scene = load_session(&root, "XMP03T4.MAP", 0x1234_5678, truce)
            .expect("launch with Harvester Truce on");
        assert!(
            scene.sim().session.harvester_immune(),
            "the session's truce byte replaces the map's bit"
        );

        let plain = load_session(
            &root,
            "XMP03T4.MAP",
            0x1234_5678,
            battle_session(
                "XMP03T4.MAP",
                &[(
                    crate::skirmish_launch::LaunchCountry::America,
                    crate::skirmish_launch::AiDifficulty::Easy,
                )],
            ),
        )
        .expect("launch with the default options");
        assert!(
            !plain.sim().session.harvester_immune(),
            "the default skirmish session leaves the bit clear"
        );
    }
}

#[cfg(all(test, tests_scenario))]
mod launch_alliance_tests {
    use super::{battle_session, load_session};

    /// A skirmish launch never reads a map House's `Allies=`: gamemd reads it
    /// in `HouseClass::Read_Scenario_INI @ 0x00500B40`, which an authored map
    /// reaches only through `HouseClass::Read_INI @ 0x005009B0`, called in
    /// campaigns alone (`0x0068776E..0x006877B9`). XMP29U2's `[Neutral]`
    /// names Americans, here the human's House. A pair with Special cannot
    /// probe this: Post_Map_Init allies Special with every House
    /// (`0x00686A9E..0x00686AC1`).
    #[test]
    fn a_skirmish_launch_leaves_neutral_without_the_maps_allies() {
        let Some((root, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut session = battle_session(
            "XMP29U2.MAP",
            &[(
                crate::skirmish_launch::LaunchCountry::America,
                crate::skirmish_launch::AiDifficulty::Easy,
            )],
        );
        session.humans[0].name = "Americans".to_string();
        let scene = load_session(&root, "XMP29U2.MAP", 0x1234_5678, session).unwrap();
        let sim = scene.sim();
        let neutral = sim.interner().get("Neutral").unwrap();
        let human = sim.interner().get("Americans").unwrap();
        assert!(
            sim.houses()
                .get(&human)
                .is_some_and(|house| house.is_human())
        );
        assert!(
            !sim.house_alliances()
                .is_allied(sim.interner(), neutral, human)
        );
    }
}
