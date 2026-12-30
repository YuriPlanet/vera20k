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
//!
//! **Modules and drivers.** Every load takes the [`ScenarioPlugins`] of the crates above
//! `vera20k-sim`: the simulation modules prepared with the rules and the drivers the
//! world runs with. `vera20k-headless` passes both; this crate's own tests load with
//! neither ([`driverless`]).

#[cfg(any(test, feature = "test-support"))]
pub mod bridge_test_evidence;
pub mod recording;

use std::path::Path;

use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::map::campaign_manifest::{CampaignStage, ManifestError};
use crate::map::map_file::MapFile;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::theater;
use crate::map::tile_variant_selector::TileVariantSelectorCache;
use crate::map::waypoints;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::ExtRulesHook;
use crate::rules::rule_policy::BootstrapRuleProfile;
use crate::rules::ruleset::RuleSet;
use crate::sim::drivers::SimDrivers;
use crate::sim::intern::InternedId;
use crate::sim::scenario_bootstrap::{
    AuthoredCampaignStart, FreshScenarioPrefix, MatchLaunchDescriptor, ScenarioBootstrapRng,
};
use crate::sim::scenario_session::{ScenarioDescriptor, ScenarioGameMode, TiberiumFlags};
use crate::sim::world::Simulation;
pub use crate::skirmish_launch::battle_session;
use crate::skirmish_launch::{LaunchCountry, SkirmishLaunchSession};

/// A loaded scenario plus the per-tick inputs `advance_tick` needs.
pub struct HeadlessScenario {
    /// The runtime owner (F09): simulation plus its bound immutable
    /// resources - no independently swappable execution inputs remain.
    pub runtime: crate::sim::runtime::SimRuntime,
    pub map: MapFile,
    /// Identity of the exact map payload consumed by this construction.
    pub source: crate::map::source::LoadedMapSource,
    /// Phobos setting active when this scenario's rules were loaded.
    pub phobos_setting: crate::util::phobos_launch::PhobosSetting,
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
            ai_profile: crate::rules::vera_ai::AiProfile::Vera,
            previous_vera: false,
            bot_seat: false,
            starting_credits: self
                .runtime
                .simulation
                .session()
                .game_options()
                .starting_credits,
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
        let alliances = runtime.simulation.house_alliances().as_map().clone();
        runtime.simulation.install_house_alliances(
            crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(alliances),
            &runtime.resources.rules,
        );
        runtime
            .simulation
            .interner()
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
pub fn load(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
) -> Result<HeadlessScenario, String> {
    load_session(
        plugins,
        retail_dir,
        map_file_name,
        seed,
        battle_session(map_file_name, &[]),
    )
}

/// Load `map_file_name` as `session` launches it (see [`battle_session`]).
pub fn load_session(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    session: SkirmishLaunchSession,
) -> Result<HeadlessScenario, String> {
    let launch = crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(session)
        .map_err(|error| format!("resolve Battle launch: {error}"))?;
    load_with_launch(plugins, retail_dir, map_file_name, seed, launch)
}

/// Run the same construction and bound-resource handoff with an explicit
/// resolved launch. The quickplay regression uses its real app descriptor here
/// so house creation and starting forces cannot drift from the tested session.
pub fn load_with_launch(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
) -> Result<HeadlessScenario, String> {
    load_with_launch_and_ini(
        plugins,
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
    plugins: &dyn ScenarioPlugins,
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
        plugins,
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
pub fn load_replay_start(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    map: &str,
    startup: &crate::sim::replay::ReplayStartup,
) -> anyhow::Result<HeadlessScenario> {
    let mode = startup.recorded_game_mode();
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
        descriptor = startup.launch_descriptor()?;
        HeadlessLaunch::Slots(&descriptor)
    };
    let mut assets = AssetManager::new(retail_dir, MediaArchiveMode::STOCK_DIGITAL)?;
    if matches!(launch, HeadlessLaunch::Slots(_)) {
        assets = assets.with_ini_roots(&Default::default())?;
    }
    if let Some(setting) = startup.phobos_setting() {
        assets.set_phobos_setting(setting);
    }
    if let Some(recorded) = &startup.room_inis {
        assets.room_inis = Some(std::sync::Arc::new(recorded.bind(&assets)?));
    }
    let audio_definitions = crate::rules::audio_sources::AudioDefinitions::select(&assets);
    let mut rules_owner = crate::rules::retail_sources::load_startup_rules(
        &assets,
        std::sync::Arc::clone(audio_definitions.sounds()),
        std::sync::Arc::clone(audio_definitions.eva()),
    )
    .ok_or_else(|| anyhow::anyhow!("load native startup rules"))?;
    rules_owner.use_legacy_weather_control(startup.legacy_weather_control());
    let mut scene = load_with_inputs(
        plugins,
        retail_dir,
        map,
        startup.seed(),
        launch,
        &mut assets,
        mode,
        Some(startup.native_id_prefix()?),
        Some(&mut rules_owner),
        None,
        Some(startup.tiberium_flags()),
        startup.smudge_placement(),
    )
    .map_err(anyhow::Error::from)?;
    if startup.saved_loads() > 0 {
        let runtime = &mut scene.runtime;
        let rules = crate::sim::snapshot::player_restore::rules_after_loads(
            &rules_owner,
            &runtime.resources.rules,
            startup.saved_loads(),
            &assets,
            runtime.simulation.session().theater(),
        )?;
        std::sync::Arc::get_mut(&mut runtime.resources)
            .ok_or_else(|| anyhow::anyhow!("the replay's rules are already in use"))?
            .rules = rules;
    }
    Ok(scene)
}

/// Load a lockstep campaign from the map's own Houses and the accepted role
/// roster. The launch is local tooling data and needs no live transport.
pub fn load_campaign_stage(
    plugins: &dyn ScenarioPlugins,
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
        plugins,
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
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    manifest_path: &Path,
    stage_id: &str,
    frames: u32,
) -> anyhow::Result<CampaignStageCheck> {
    use crate::map::campaign_manifest::CampaignManifest;
    use crate::sim::replay::ReplayLog;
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
        plugins,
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
    let log = record_authored_match(
        &mut scene,
        crate::sim::replay::ReplayLaunchInput::MapHouses(&start),
        frames,
    )?;
    let mut bytes = Vec::new();
    log.write_json(&mut bytes)?;
    let recorded = ReplayLog::decode_json(&bytes)?;
    let result = verify_replay(plugins, retail_dir, &recorded, Some(map_path))?;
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

/// The selected mod's map can be a solo campaign or a resolved slot launch.
pub enum SelectedScenario<'a> {
    Mission { difficulty: i32 },
    Battle(&'a MatchLaunchDescriptor),
}

impl<'a> SelectedScenario<'a> {
    fn resolve(self) -> Result<(HeadlessLaunch<'a>, ScenarioGameMode), String> {
        Ok(match self {
            SelectedScenario::Mission { difficulty } => {
                if !(0..=2).contains(&difficulty) {
                    return Err(format!("invalid human campaign difficulty {difficulty}"));
                }
                (
                    HeadlessLaunch::Mission { difficulty },
                    ScenarioGameMode::Campaign,
                )
            }
            SelectedScenario::Battle(descriptor) => (
                HeadlessLaunch::Slots(descriptor),
                ScenarioGameMode::Skirmish,
            ),
        })
    }
}

#[cfg(all(test, tests_scenario))]
mod selected_scenario_tests {
    use super::*;

    #[test]
    fn standalone_missions_preserve_the_human_row_and_reject_invalid_rows() {
        for difficulty in 0..=2 {
            let mission = SelectedScenario::Mission { difficulty };
            assert!(
                matches!(mission.resolve(), Ok((HeadlessLaunch::Mission { difficulty: row }, ScenarioGameMode::Campaign)) if row == difficulty)
            );
        }
        for difficulty in [-1, 3] {
            assert!(SelectedScenario::Mission { difficulty }.resolve().is_err());
        }
    }
}

/// Use an already opened game provider. In particular, never reopen a mod's
/// campaign with the stock file names or a different extension policy.
pub fn load_selected(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    map: &str,
    seed: u32,
    assets: &mut AssetManager,
    scenario: SelectedScenario<'_>,
) -> Result<HeadlessScenario, String> {
    let (launch, mode) = scenario.resolve()?;
    load_with_assets(
        plugins, retail_dir, map, seed, launch, assets, mode, None, None,
    )
    .map_err(|error| error.to_string())
}

#[derive(Clone, Copy)]
enum HeadlessLaunch<'a> {
    Mission {
        difficulty: i32,
    },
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

/// Reconstruct an authored replay with the same headless loader and playback cursor as the client.
pub fn verify_replay(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    replay: &crate::sim::replay::ReplayLog,
    map_beside: Option<&str>,
) -> anyhow::Result<crate::sim::replay::ReplayVerification> {
    let startup = replay.standalone_startup()?;
    let map_file = map_beside.unwrap_or(&replay.header.map_name);
    let mut loaded = load_replay_start(plugins, retail_dir, map_file, startup)?;
    // The ordinary App handoff enables the path-search and target-scan
    // batches before recording frame zero. They change movement and
    // acquisition timing and are hashed. Presentation anims change the
    // unique ids later objects take.
    crate::sim::replay::prepare_authored_replay_world(&mut loaded.runtime.simulation);
    let mut playback = crate::sim::replay::ReplayPlayback::prepare(
        &mut loaded.runtime,
        std::sync::Arc::new(replay.clone()),
        &loaded.source,
        loaded.map.ini.content_hash(),
    )?;
    while playback.can_advance() {
        playback.advance(
            &mut loaded.runtime,
            &mut crate::sim::world::FrameEffects::empty(),
        )?;
    }
    playback.verification(&loaded.runtime)
}

/// Write `replay` as one new file that holds its map, its players' and
/// computers' actions, and a restorable world a minute. An older recording is
/// first played with its original controllers to learn what they did. Every
/// recorded hash and the final score must match in both passes, or nothing is
/// written.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn pack_replay(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    replay: crate::sim::replay::ReplayLog,
    map_beside: Option<&str>,
    output: &Path,
) -> anyhow::Result<crate::sim::replay::ReplayVerification> {
    use crate::sim::replay::{ReplayLog, ReplayPlayback};
    use anyhow::Context;

    anyhow::ensure!(
        replay.embedded_map().is_none() || !replay.carries_actions(),
        "this recording already plays without its bots"
    );
    let map = replay
        .embedded_map()
        .or(map_beside)
        .unwrap_or(&replay.header.map_name)
        .to_owned();
    let fresh = |log: &ReplayLog| {
        let startup = log.standalone_startup()?;
        let mut scene = load_replay_start(plugins, retail_dir, &map, startup)?;
        crate::sim::replay::prepare_authored_replay_world(&mut scene.runtime.simulation);
        anyhow::Ok(scene)
    };
    let log = if replay.carries_actions() {
        replay
    } else {
        replay.convertible_startup()?;
        let mut scene = fresh(&replay)?;
        let converted = replay
            .with_actions(
                &mut scene.runtime,
                &scene.source,
                scene.map.ini.content_hash(),
            )
            .context("this version of the game cannot reproduce the recording")?;
        // Check what a reader will decode, not the values still in memory.
        let mut json = Vec::new();
        converted.write_json(&mut json)?;
        ReplayLog::decode_json(&json)?
    };
    let mut scene = fresh(&log)?;
    let assets = AssetManager::new(retail_dir, MediaArchiveMode::STOCK_DIGITAL)?;
    let bytes = crate::map::source::map_bytes(&scene.source, &assets)?;
    let mut playback = ReplayPlayback::prepare(
        &mut scene.runtime,
        std::sync::Arc::new(log),
        &scene.source,
        scene.map.ini.content_hash(),
    )?;
    playback
        .write_indexed_replay(&mut scene.runtime, &bytes, output)
        .context("the recording does not play back from its actions alone")?;
    playback.verification(&scene.runtime)
}

/// Record an authored match from frame zero for the standalone verifier.
pub fn record_authored_match(
    scene: &mut HeadlessScenario,
    launch: crate::sim::replay::ReplayLaunchInput<'_>,
    frames: u32,
) -> anyhow::Result<crate::sim::replay::ReplayLog> {
    let log = begin_authored_match(scene, launch)?;
    record_frames(&mut scene.runtime, log, frames, &[])
}

/// Capture the start before calling `record_match` with a live minute index.
pub fn begin_authored_match(
    scene: &mut HeadlessScenario,
    launch: crate::sim::replay::ReplayLaunchInput<'_>,
) -> anyhow::Result<crate::sim::replay::ReplayLog> {
    let sim = &mut scene.runtime.simulation;
    crate::sim::replay::prepare_authored_replay_world(sim);
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    let tick_hz = crate::util::fixed_math::RA2_LOGIC_FRAMES_PER_SECOND;
    let tick_ms = SIM_TICK_MS;
    let mut log = crate::sim::replay::ReplayLog::new(crate::sim::replay::ReplayHeader {
        version: crate::sim::replay::REPLAY_VERSION,
        tick_hz,
        seed: sim.session().seed(),
        map_name: sim.session().map_name().to_owned(),
        rules_hash: scene.runtime.resources.rules.simulation_config_hash(),
        pixel_conversion_bounds: sim.session().pixel_conversion_bounds(),
    });
    log.metadata = Some(crate::sim::replay::ReplayMetadata::current());
    log.startup = Some(Box::new(crate::sim::replay::ReplayStartup::capture(
        &scene.runtime,
        launch,
        &scene.source,
        scene.map.ini.content_hash(),
        tick_ms,
        crate::sim::replay::ReplayStartOptions {
            every_frame_network: true,
            phobos_setting: Some(scene.phobos_setting),
            ..Default::default()
        },
    )?));
    Ok(log)
}

/// Record a continuation without rebuilding the map or launching the match again.
pub fn record_checkpoint(
    checkpoint: &crate::sim::replay::SkirmishCheckpoint,
    frames: u32,
) -> anyhow::Result<(
    crate::sim::runtime::SimRuntime,
    crate::sim::replay::ReplayLog,
)> {
    let mut runtime = checkpoint.restore()?;
    let log = record_frames(&mut runtime, checkpoint.begin_recording(), frames, &[])?;
    Ok((runtime, log))
}

/// Continue `log` for `frames` frames, or up to the final score.
pub fn record_frames(
    runtime: &mut crate::sim::runtime::SimRuntime,
    log: crate::sim::replay::ReplayLog,
    frames: u32,
    opening: &[crate::sim::command::CommandEnvelope],
) -> anyhow::Result<crate::sim::replay::ReplayLog> {
    record_match(runtime, log, frames, opening, |_, _, _| {})
}

/// [`record_frames`], calling `before_frame` with the world about to run each
/// frame, as the client does to keep the minutes a viewer can jump to.
pub fn record_match(
    runtime: &mut crate::sim::runtime::SimRuntime,
    mut log: crate::sim::replay::ReplayLog,
    frames: u32,
    opening: &[crate::sim::command::CommandEnvelope],
    mut before_frame: impl FnMut(
        &crate::sim::replay::ReplayLog,
        &mut crate::sim::world::Simulation,
        &crate::sim::command_queue::FrameChecksumState,
    ),
) -> anyhow::Result<crate::sim::replay::ReplayLog> {
    let tick_ms = SIM_TICK_MS;
    let mut network = crate::sim::replay::ReplayNetworkBoundary {
        checksum: Default::default(),
        every_frame_network: true,
    };
    for index in 0..frames {
        before_frame(&log, &mut runtime.simulation, &network.checksum);
        let mut frame = runtime.advance_frame(
            if index == 0 { opening } else { &[] },
            tick_ms,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::empty().with_network_commands(&mut network),
        )?;
        if log.record_completed_frame(&mut frame)? {
            break;
        }
    }
    log.finish(&runtime.simulation);
    Ok(log)
}

/// Physical retail Harrier/airfield dock scene: loads a real stock map, spawns
/// two stock ORCAs and an enemy Rhino through the production placement/spawn
/// owners. Callers issue their own commands and advance the bound runtime.
#[cfg(any(test, feature = "test-support"))]
pub struct RetailHarrierDockScene {
    pub runtime: crate::sim::runtime::SimRuntime,
    pub player: crate::sim::intern::InternedId,
    pub airfield: u64,
    pub harriers: [u64; 2],
    pub target: u64,
}

#[cfg(any(test, feature = "test-support"))]
pub fn retail_harrier_dock_scene(
    plugins: &dyn ScenarioPlugins,
    retail: &Path,
) -> Result<RetailHarrierDockScene, String> {
    retail_harrier_dock_scene_on_map(plugins, retail, "Death.mmx")
}

/// The same admitted scene on an explicitly selected physical retail map.
#[cfg(any(test, feature = "test-support"))]
pub fn retail_harrier_dock_scene_on_map(
    plugins: &dyn ScenarioPlugins,
    retail: &Path,
    map: &str,
) -> Result<RetailHarrierDockScene, String> {
    use crate::sim::house_state::HouseState;
    use crate::sim::runtime::SimRuntime;
    let mut scenario = load(plugins, retail, map, 0x5EED_0001)?;
    let SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let rules = &resources.rules;
    // The normal Battle loader already registers Player. Reuse that house
    // rather than replacing its bootstrap state; both scene houses are human,
    // so no house AI moves the Rhino.
    let mut owners = Vec::new();
    for (index, name) in ["Player", "Enemy"].into_iter().enumerate() {
        let id = sim.interner_mut_for_test().intern(name);
        let house = sim.houses_mut_for_test().get_or_register_for_test(id, || {
            let mut house = HouseState::new(id, index as i32, None, true, 0, 10);
            // An extra house in an admitted scenario needs its native name
            // for snapshot restore. Existing bootstrap names stay intact.
            house.initialize_scenario_name(name);
            house
        });
        assert!(house.is_human(), "retail dock scene's {name} is human");
        house.set_multiplay_passive_for_test(true);
        owners.push(id);
    }
    let mut cells: Vec<(u16, u16)> = sim
        .resolved_terrain()
        .iter()
        .flat_map(|terrain| terrain.iter().map(|cell| (cell.rx, cell.ry)))
        .collect();
    let (sum_x, sum_y) = cells.iter().fold((0_i64, 0_i64), |(x, y), &(rx, ry)| {
        (x + i64::from(rx), y + i64::from(ry))
    });
    let centre = (sum_x / cells.len() as i64, sum_y / cells.len() as i64);
    let reach = |(rx, ry): (u16, u16)| {
        (i64::from(rx) - centre.0).pow(2) + (i64::from(ry) - centre.1).pow(2)
    };
    cells.sort_by_key(|&cell| (reach(cell), cell));
    // Each object takes the cell nearest the map centre at least `cells_out`
    // cells out that admits it; the airfield a site its owner could build on
    // (`BuildingTypeClass::CanPlaceAt @ 0x00464AC0`).
    let airfield_type = rules.object("GAAIRC").expect("GAAIRC");
    let mut spawn = |name: &str, owner: usize, cells_out: i64| {
        let house = sim.interner().resolve(owners[owner]).to_owned();
        for &(rx, ry) in cells
            .iter()
            .filter(|&&cell| reach(cell) >= cells_out * cells_out)
        {
            let site = (rx as i16, ry as i16);
            if name == "GAAIRC"
                && !sim.can_place_building_at_for_house_for_test(
                    rules,
                    airfield_type,
                    site,
                    Some(owners[owner]),
                )
            {
                continue;
            }
            if let Some(id) = sim.spawn_object(name, &house, rx, ry, 0, rules) {
                return id;
            }
        }
        panic!("no room for {name}")
    };
    let airfield = spawn("GAAIRC", 0, 0);
    let harriers = [spawn("ORCA", 0, 4), spawn("ORCA", 0, 5)];
    let rhino = spawn("HTNK", 1, 18);
    sim.resolve_type_handles(rules);
    Ok(RetailHarrierDockScene {
        runtime: scenario.runtime,
        player: owners[0],
        airfield,
        harriers,
        target: rhino,
    })
}

/// Reuse the production headless scenario load after retail scenario discovery
/// has already registered loose YRO archives in the caller's AssetManager.
#[cfg(any(test, feature = "test-support"))]
pub fn load_with_registered_scenario_assets(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
    assets: &mut AssetManager,
) -> Result<HeadlessScenario, String> {
    load_with_assets(
        plugins,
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
    plugins: &dyn ScenarioPlugins,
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
        plugins,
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
        crate::sim::smudge_grid::MapSmudgePlacement::Authored,
    )
    .map_err(|error| error.to_string())
}

/// Test builds: [`load_session`] with the mod folder `mod_dir` selected, its
/// files read as if copied on top of the installation (`docs/en/modding.md`):
/// its `rulesmd.ini` is the rules root, its `rules.wasm` the mod's module
/// (`on_rules` runs while the rules are processed) and a map file in it is
/// found by name before the installation's.
#[cfg(any(test, feature = "test-support"))]
pub fn load_with_mod_folder(
    plugins: &dyn ScenarioPlugins,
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
        plugins,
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

fn load_with_assets(
    plugins: &dyn ScenarioPlugins,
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
        plugins,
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
        crate::sim::smudge_grid::MapSmudgePlacement::Authored,
    )
}

/// Fresh map construction. A replay supplies the ore flags admitted before
/// its first frame. Tests can supply the selected mod's rules.wasm bytes.
fn load_with_inputs(
    plugins: &dyn ScenarioPlugins,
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
    smudge_placement: crate::sim::smudge_grid::MapSmudgePlacement,
) -> Result<HeadlessScenario, HeadlessLoadError> {
    let manifest = match launch {
        HeadlessLaunch::Campaign { manifest, .. } => manifest,
        _ => None,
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
    load_map_with_inputs(
        plugins,
        loaded_map,
        map_file_name,
        seed,
        launch,
        assets,
        game_mode,
        accepted_native_id_prefix,
        process_rules,
        mod_module,
        recorded_tiberium,
        smudge_placement,
    )
}

/// [`load_with_inputs`] on a map already read, as a recording holds it.
fn load_map_with_inputs(
    plugins: &dyn ScenarioPlugins,
    loaded_map: crate::map::source::LoadedMap,
    map_file_name: &str,
    seed: u32,
    launch: HeadlessLaunch<'_>,
    assets: &mut AssetManager,
    game_mode: crate::sim::scenario_session::ScenarioGameMode,
    accepted_native_id_prefix: Option<u32>,
    process_rules: Option<&mut crate::rules::process_owner::NativeRulesProcessOwner>,
    mod_module: Option<&[u8]>,
    recorded_tiberium: Option<TiberiumFlags>,
    smudge_placement: crate::sim::smudge_grid::MapSmudgePlacement,
) -> Result<HeadlessScenario, HeadlessLoadError> {
    let (slot_launch, campaign, manifest, campaign_speed, logical_map) = match launch {
        HeadlessLaunch::Mission { .. } => (None, None, None, None, None),
        HeadlessLaunch::Slots(launch) => (
            Some(launch),
            None,
            None,
            None,
            launch.session().selected_map_file.as_deref(),
        ),
        HeadlessLaunch::Campaign {
            launch,
            manifest,
            game_speed,
            logical_map,
        } => (None, Some(launch.start), manifest, game_speed, logical_map),
    };
    let source = loaded_map.source;
    // A loose mission may be given as a relative or absolute path. Its
    // optional INI is a game filename in the selected provider either way.
    let logical_map = match (launch, &source) {
        (
            HeadlessLaunch::Mission { .. },
            crate::map::source::LoadedMapSource::Loose { path, .. },
        ) => path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(map_file_name),
        _ => logical_map.unwrap_or(map_file_name),
    };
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
        launch.validate_match_cheat(game_mode == ScenarioGameMode::Skirmish)?;
        if let Some(rules) = launch.personal_rules() {
            native_rules_owner.use_personal_rules(rules.clone());
        } else if game_mode.execution_topology().is_lockstep() {
            native_rules_owner
                .use_personal_rules(launch.session().options.host_rules.personal_rules()?);
        } else if native_rules_owner.personal_rules().match_cheat().is_some() {
            let ordinary=native_rules_owner.personal_rules().clone().without_match_cheat();
            native_rules_owner.use_personal_rules(ordinary);
        }
    } else if native_rules_owner.personal_rules().match_cheat().is_some() {
        let ordinary=native_rules_owner.personal_rules().clone().without_match_cheat();
        native_rules_owner.use_personal_rules(ordinary);
    }
    if game_mode.execution_topology().is_lockstep() {
        native_rules_owner
            .reset_for_network_match()
            .map_err(|error| format!("reset network Rules: {error}"))?;
    }
    // ThemeClass::ReadINI720590 is process data even without an output device.
    // Keep the existing headless archive stack: THEMEMD.MIX and the preserved
    // RA2 THEME.MIX (Mix Edition Playlists) were mounted at startup; this route has no shell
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
    // Solo missions run the optional scenario INI through the campaign
    // prepass. Lockstep starts use only their agreed inputs, never a local
    // file that happens to share the map's name.
    let named_ini = if matches!(launch, HeadlessLaunch::Mission { .. }) {
        let name = Path::new(logical_map).with_extension("INI");
        let name = name.to_string_lossy();
        assets
            .resolve_ref(&name)
            .map(|_| crate::rules::retail_sources::select_ini(assets, &name))
            .transpose()?
            .map(|selected| selected.ini)
    } else {
        None
    };
    let rules_prefix = match slot_launch {
        None => crate::rules::process_owner::NativeScenarioRulesPrefix::Campaign(named_ini.as_ref()),
        Some(_) => crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(
            mode_override.as_ref(),
        ),
    };
    // Wasm extension modules (RFC 0001): the mod's rules.wasm, then the
    // map's. Their `on_rules` runs at their layers of this rules load.
    let mut ext_modules = plugins.prepare_modules(
        assets,
        mod_module,
        native_rules_owner.selected_rules_root(),
        &map.ini,
        native_rules_owner.personal_rules().wasm_budget(),
        slot_launch.map_or(0, |launch| launch.session().mod_ai_slots.len()),
        native_rules_owner.personal_rules().automation_allowed(),
    )?;
    // VERA: a dropship loadout brings the engine's own dropship along.
    let with_dropship = crate::map::default_dropship::added_to(
        &map.ini,
        std::iter::once(&*native_rules_owner.scenario_root()).chain(rules_prefix.named_rules()),
    );
    let map_ini = with_dropship.as_ref().unwrap_or(&map.ini);
    let (scenario_rules, _) = native_rules_owner
        .load_scenario_with_ext_rules(
            rules_prefix,
            map_ini,
            None::<(
                &crate::rules::ini_parser::IniFile,
                fn(crate::rules::ruleset::RuleSet),
            )>,
            &mut *ext_modules,
        )
        .map_err(|error| format!("load native scenario rules: {error}"))?;
    let (mut rules, processed_rules_ini, art_ini, native_rules_receipt) =
        scenario_rules.into_parts();
    // The game's later readers (ARTMD, the asset closures) follow the way its
    // Rules were read (`ares_switch::ares_way`).
    let _ares_way = crate::rules::ares_switch::read_ares_way(rules.reads_ares_way());
    let mode_class = slot_launch.map(|launch| launch.session().mode.class);
    let rule_policy = if matches!(launch, HeadlessLaunch::Mission { .. }) {
        crate::rules::rule_policy::RulePolicy::stock_campaign()
    } else if let Some(start) = campaign {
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
        crate::rules::team_ai_ini::TeamAiIniRegistry::load_retail(&assets, map_ini, rule_policy)?;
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
        (HeadlessLaunch::Campaign { .. } | HeadlessLaunch::Mission { .. }, None) => {
            FreshScenarioPrefix::Campaign {
                native_rules_receipt,
                rules: &rules,
                map_data: &map,
                house_roster: &house_roster,
                difficulty: match launch {
                    HeadlessLaunch::Mission { difficulty } => difficulty,
                    HeadlessLaunch::Campaign { launch, .. } => launch.start.difficulty(),
                    HeadlessLaunch::Slots(..) => unreachable!(),
                },
                mission_counter: campaign.map_or(1, AuthoredCampaignStart::mission_counter),
                game_options: campaign_options.as_ref(),
                campaign_index: 0,
                restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                network: match launch {
                    HeadlessLaunch::Campaign { launch, .. } => Some(launch),
                    _ => None,
                },
            }
        }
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
        map_name: logical_map.to_string(),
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
            FreshScenarioPrefix::StockOffline(bound) => {
                waypoints::multiplayer_start_waypoints_for_capacity(
                    bound.projection().active_scenario_waypoints(),
                    waypoints::skirmish_player_capacity(&map.ini),
                )
                .into_iter()
                .map(|wp| (wp.index, (wp.rx, wp.ry)))
                .collect()
            }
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
        .map_err(|error| {
            HeadlessLoadError::Runtime(format!("stage authored Simulation: {error}"))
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
    sim.install_waypoints(&map.waypoints);
    if let Some(locals) = slot_launch.and_then(|launch| launch.continuation_locals()) {
        sim.inherit_local_variables_for_fresh_load(locals);
    }
    sim.initialize_trigger_definitions(
        &map,
        &team_ai_registry,
        Some(audio_definitions.eva()),
        Some(audio_definitions.sounds().as_ref()),
        Some(&themes),
    );
    // The Wasm modules prepared with the rules (RFC 0001), and the launch's
    // bots (RFC 0001 6j), which never run at the rules stage.
    let mut ext_modules = ext_modules;
    if let Some(launch) = slot_launch {
        ext_modules
            .add_launch_bots(launch.session())
            .map_err(|error| format!("Wasm bot module: {error}"))?;
    }
    ext_modules.install(&mut sim, &rules, processed_rules_ini)?;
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
    let bridge_mode = if slot_launch.is_none() {
        crate::map::basic::BridgeDestroyabilityMode::CampaignOrEditor
    } else {
        crate::map::basic::BridgeDestroyabilityMode::SkirmishOrMultiplayer {
            bridge_destruction: true,
        }
    };
    let signed_new_ini_format = map.basic.new_ini_format.unwrap_or(0);
    let cliff_back_impassability = rules.general.cliff_back_impassability;
    crate::sim::runtime::finalize_and_populate_staged_authored_scenario(
        crate::sim::runtime::ScenarioPurpose::Play,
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
        smudge_placement,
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
            None,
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
            .session()
            .network_sources(sim.houses().len())
            .map(|(source, _)| source)
            .collect();
        sim.install_network_timing(0);
        sim.network_command_queues()
            .install_timing(0, std::num::NonZeroU8::MIN, sources);
    }
    sim.publish_scenario_started();
    sim.attach_drivers(plugins.drivers());
    #[cfg(any(test, feature = "test-support"))]
    if plugins.driverless_for_test() {
        sim.run_teams_without_scripts_for_test();
    }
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
        phobos_setting: assets.phobos_setting(),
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

/// What the crates above `vera20k-sim` add to a scenario load: the
/// simulation modules (RFC 0001), run with the rules and installed in the
/// world, and the drivers the world runs with. `vera20k-headless` passes
/// both (`HeadlessPlugins`); `vera20k-sim`'s own tests load with neither.
pub trait ScenarioPlugins {
    /// The modules of this load: `mod_module`, else the selected mod's
    /// `rules.wasm` in `assets`, then the map's. `mod_rules` is the rules
    /// root the load selected.
    fn prepare_modules(
        &self,
        assets: &AssetManager,
        mod_module: Option<&[u8]>,
        mod_rules: &IniFile,
        map: &IniFile,
        player_budget: u32,
        mod_ai_seats: usize,
        automation_allowed: bool,
    ) -> Result<Box<dyn ScenarioModules>, String>;

    /// The drivers the loaded world runs with.
    fn drivers(&self) -> SimDrivers;

    /// Whether this load is a driverless test scene: its teams run without
    /// the scripts on purpose, reported and logged instead of stopping a
    /// debug build.
    #[cfg(any(test, feature = "test-support"))]
    fn driverless_for_test(&self) -> bool {
        false
    }
}

/// A load's prepared modules: their `on_rules` runs at their rules layers,
/// then they are installed in the world with the launch's bots.
pub trait ScenarioModules: ExtRulesHook {
    /// Adds the launch's bot seats (RFC 0001 6j), which never run at the
    /// rules stage.
    fn add_launch_bots(&mut self, launch: &SkirmishLaunchSession) -> Result<(), String>;

    /// Installs the modules in `sim`, the rules they ran with and the
    /// processed rules text.
    fn install(
        self: Box<Self>,
        sim: &mut Simulation,
        rules: &RuleSet,
        rules_ini: IniFile,
    ) -> Result<(), String>;
}

/// No module and no driver: `vera20k-sim`'s own tests and test scenes, which
/// cannot link the crates above, and the tests above it that build a world
/// the same way. Their scenes have no module, their computer houses form no
/// team and their VERA AI commanders stay idle. A test of the team scripts
/// attaches them after the load (`vera20k_sim_teams::attach`), which is what
/// loading with them does; one whose map seats a VERA AI commander runs it
/// idle on purpose (`Simulation::run_commanders_idle_for_test`).
#[cfg(any(test, feature = "test-support"))]
pub(crate) struct NoPlugins;

#[cfg(any(test, feature = "test-support"))]
impl ScenarioPlugins for NoPlugins {
    fn prepare_modules(
        &self,
        _assets: &AssetManager,
        mod_module: Option<&[u8]>,
        _mod_rules: &IniFile,
        _map: &IniFile,
        _player_budget: u32,
        _mod_ai_seats: usize,
        _automation_allowed: bool,
    ) -> Result<Box<dyn ScenarioModules>, String> {
        if mod_module.is_some() {
            return Err("this load runs no module; load it through vera20k-headless".into());
        }
        Ok(Box::new(NoModules))
    }

    fn drivers(&self) -> SimDrivers {
        SimDrivers {
            commander: None,
            ext: None,
            teams: None,
        }
    }

    fn driverless_for_test(&self) -> bool {
        true
    }
}

#[cfg(any(test, feature = "test-support"))]
struct NoModules;

#[cfg(any(test, feature = "test-support"))]
impl ExtRulesHook for NoModules {
    fn runs_at(&self, _layer: crate::rules::native_processing::ExtRulesLayer) -> bool {
        false
    }

    fn on_rules(
        &mut self,
        _layer: crate::rules::native_processing::ExtRulesLayer,
        _merged: &IniFile,
        _rules: &RuleSet,
    ) -> Result<Option<IniFile>, String> {
        Ok(None)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ScenarioModules for NoModules {
    fn add_launch_bots(&mut self, launch: &SkirmishLaunchSession) -> Result<(), String> {
        if launch.bot_houses().is_empty() {
            Ok(())
        } else {
            Err("this load runs no bot module; load it through vera20k-headless".into())
        }
    }

    fn install(
        self: Box<Self>,
        _sim: &mut Simulation,
        _rules: &RuleSet,
        _rules_ini: IniFile,
    ) -> Result<(), String> {
        Ok(())
    }
}

/// The loads of `vera20k-sim`'s own tests and test scenes, with
/// [`NoPlugins`]. Its tests reach it as `crate::headless_scenario`; the
/// team scripts' tests load through it and attach the scripts afterwards.
#[cfg(any(test, feature = "test-support"))]
pub mod driverless {
    use std::path::Path;

    use super::NoPlugins;
    pub use super::{
        CampaignStageCheck, HeadlessScenario, RetailHarrierDockScene, SIM_TICK_MS, battle_session,
        bridge_test_evidence,
    };
    use crate::skirmish_launch::SkirmishLaunchSession;

    pub fn load(
        retail_dir: &Path,
        map_file_name: &str,
        seed: u32,
    ) -> Result<HeadlessScenario, String> {
        super::load(&NoPlugins, retail_dir, map_file_name, seed)
    }

    pub fn load_session(
        retail_dir: &Path,
        map_file_name: &str,
        seed: u32,
        session: SkirmishLaunchSession,
    ) -> Result<HeadlessScenario, String> {
        super::load_session(&NoPlugins, retail_dir, map_file_name, seed, session)
    }

    pub fn load_with_launch(
        retail_dir: &Path,
        map_file_name: &str,
        seed: u32,
        launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
    ) -> Result<HeadlessScenario, String> {
        super::load_with_launch(&NoPlugins, retail_dir, map_file_name, seed, launch)
    }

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
        super::load_with_launch_and_ini(
            &NoPlugins,
            retail_dir,
            map_file_name,
            seed,
            launch,
            ini,
            game_mode,
            accepted_native_id_prefix,
            process_rules,
        )
    }

    pub fn load_replay_start(
        retail_dir: &Path,
        map: &str,
        startup: &crate::sim::replay::ReplayStartup,
    ) -> anyhow::Result<HeadlessScenario> {
        super::load_replay_start(&NoPlugins, retail_dir, map, startup)
    }

    pub fn load_campaign_stage(
        retail_dir: &Path,
        map_file_name: &str,
        seed: u32,
        launch: crate::sim::scenario_bootstrap::AuthoredCampaignLaunch<'_>,
        accepted_native_id_prefix: Option<u32>,
        game_speed: Option<i32>,
        logical_map: Option<&str>,
    ) -> Result<HeadlessScenario, String> {
        super::load_campaign_stage(
            &NoPlugins,
            retail_dir,
            map_file_name,
            seed,
            launch,
            accepted_native_id_prefix,
            game_speed,
            logical_map,
        )
    }

    pub fn check_campaign_stage(
        retail_dir: &Path,
        manifest_path: &Path,
        stage_id: &str,
        frames: u32,
    ) -> anyhow::Result<CampaignStageCheck> {
        super::check_campaign_stage(&NoPlugins, retail_dir, manifest_path, stage_id, frames)
    }

    pub fn verify_replay(
        retail_dir: &Path,
        replay: &crate::sim::replay::ReplayLog,
        map_beside: Option<&str>,
    ) -> anyhow::Result<crate::sim::replay::ReplayVerification> {
        super::verify_replay(&NoPlugins, retail_dir, replay, map_beside)
    }

    pub fn retail_harrier_dock_scene_on_map(
        retail: &Path,
        map: &str,
    ) -> Result<RetailHarrierDockScene, String> {
        super::retail_harrier_dock_scene_on_map(&NoPlugins, retail, map)
    }

    pub fn load_with_registered_scenario_assets(
        retail_dir: &Path,
        map_file_name: &str,
        seed: u32,
        launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
        assets: &mut crate::assets::asset_manager::AssetManager,
    ) -> Result<HeadlessScenario, String> {
        super::load_with_registered_scenario_assets(
            &NoPlugins,
            retail_dir,
            map_file_name,
            seed,
            launch,
            assets,
        )
    }
}

#[cfg(all(test, tests_scenario))]
mod retail_construction_tests {
    use super::driverless::{load, load_session};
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
        *sim.native_unique_ids_mut_for_test() =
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
                            let americans = sim.intern("Americans");
                            sim.houses_mut_for_test()
                                .register(crate::sim::house_state::HouseState::new(
                                    americans, 0, None, true, 0, 10,
                                ));
                        },
                    );
                    Ok::<_, ()>(sim)
                },
            )
            .unwrap();
            assert_eq!(playback.state.session().free_radar(), expected);
            // House 0x00508DF0 reads Scenario FreeRadar when the House's
            // first update rechecks radar.
            let mut sim = playback.state;
            sim.advance_tick(&[], Some(&rules), None, None, 0);
            assert_eq!(
                crate::sim::radar::has_radar_for_owner(&sim, &rules, "Americans"),
                expected
            );
            assert_eq!(sim.session().map_name(), "radar.map");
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
        let warhead_ref = loaded.intern("HE");
        loaded.commit_direct_damage_receiver(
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
                ignore_defenses: true,
            },
            &mut Default::default(),
        );
        assert_eq!(
            loaded.terrain_objects().get(alias_id).unwrap().health(),
            alias.health() - 1
        );
        loaded.dirty_cells_mut_for_test().clear_radar_for_test();
        loaded.uninit_with_context(alias_id, UninitContext::new(rules));
        assert_eq!(
            loaded
                .terrain_objects()
                .members_at((26, 60))
                .collect::<Vec<_>>(),
            [ordinary_id]
        );
        assert_eq!(loaded.dirty_cells_for_test().radar(), [alias.cell()]);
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
        let zones = loaded.zone_grid_mut_for_test().as_mut().unwrap();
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
                .zone_grid_mut_for_test()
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
                .interner()
                .get(name)
                .expect("bound unspawned type identity");
            assert!(a.sim().interner().resolve(id).eq_ignore_ascii_case(name));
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
            !a.sim().houses().is_empty(),
            "map-roster houses must be constructed before objects"
        );
        assert!(
            a.sim().overlay_grid().is_some(),
            "overlay authority must be installed by the shared finalization"
        );
        assert!(
            a.sim().smudge_grid().is_some(),
            "smudge authority must be installed by the shared finalization"
        );
        assert!(
            a.sim().bridge_state().is_some(),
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
            let session = scenario.runtime.simulation.session_mut_for_test();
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
            let name = scenario.sim().interner().resolve(anim.type_id());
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
            .houses()
            .iter()
            .filter(|(_, house)| !house.is_human() && !house.multiplay_passive())
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(computers.len(), opponents.len());
        (scenario, computers)
    }

    /// A computer House's yard deploy, in its MCV's movement turn, queues a
    /// Move for its whole starting force (`HouseClass::MoveGroundForcesToBase
    /// @ 0x0050C920`, from `UnitClass::Deploy` at `0x00739926`). An
    /// infantryman whose Phase 1 visit that frame was counted asleep still
    /// takes his post-movement turn and commences the Move there
    /// (`0x0051BF03`), as he does awake
    /// (`parallel_ai::counted_infantry_candidate`): every frame matches with
    /// sleep on and off.
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn a_computer_yard_regroup_plays_the_same_frames_with_idle_sleep_off() {
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition};

        let ra2 = std::path::PathBuf::from(
            std::env::var("RA2_DIR").expect("set RA2_DIR to the retail RA2/YR install directory"),
        );
        let drive = |sleep: bool| {
            let map = "XMP03T4.MAP";
            let mut launch = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
            launch.local_slot_mut().start_position = LaunchStartPosition::Position(1);
            launch.opponents[0].start_position = LaunchStartPosition::Position(2);
            launch.options.unit_count = 10;
            launch.options.bases = true;
            launch.options.crates = false;
            launch.options.shroud = false;
            let mut scenario =
                load_session(&ra2, map, 0x1234_5678, launch).expect("a stock battle loads");
            let sim = &mut scenario.runtime.simulation;
            sim.batch_path_searches();
            sim.batch_target_scans();
            sim.separate_turn_streams(true);
            sim.sleep_idle_objects(sleep);
            let sim = scenario.sim();
            let owner = sim.interner().get("Computer1").expect("the computer house");
            let mcv = sim
                .entities()
                .iter_sorted()
                .find(|(_, entity)| {
                    entity.owner() == owner && sim.interner().resolve(entity.type_ref()) == "SMCV"
                })
                .expect("the computer's MCV")
                .0;
            let mut hashes = Vec::new();
            // The deploy's frame and how many of the House's infantry slept
            // as it began.
            let mut deploy = None;
            for _ in 0..150 {
                let sim = scenario.sim();
                let asleep = sim
                    .entities()
                    .iter_sorted()
                    .filter(|&(id, entity)| {
                        entity.owner() == owner
                            && entity.category().is_infantry()
                            && sim.entities().sleeps_until(id).is_some()
                    })
                    .count();
                let waiting = sim.entities().contains(mcv);
                scenario.tick();
                let sim = scenario.sim();
                hashes.push(sim.state_hash());
                if waiting && !sim.entities().contains(mcv) {
                    deploy = Some((sim.session().binary_frame(), asleep));
                }
            }
            (hashes, deploy)
        };
        let (asleep, deploy) = drive(true);
        assert!(
            deploy.is_some_and(|(_, sleepers)| sleepers > 0),
            "infantry sleep as the yard comes up: {deploy:?}"
        );
        let (awake, _) = drive(false);
        let first_apart = asleep.iter().zip(&awake).position(|(a, b)| a != b);
        assert_eq!(
            first_apart, None,
            "the first frame that differs; deploy {deploy:?}"
        );
    }

    /// The first house of `country`.
    fn house_of(sim: &Simulation, country: &str) -> crate::sim::intern::InternedId {
        let country_id = sim.interner().get(country).expect("retail country interned");
        sim.houses()
            .iter()
            .find(|(_, house)| house.country() == Some(country_id))
            .map(|(&id, _)| id)
            .expect("a house of the country")
    }

    /// Spawns `types` for `house`, in order, each on the next of `cells`
    /// that is a free infantry cell.
    fn spawn_on_free_cells(
        sim: &mut Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        house: crate::sim::intern::InternedId,
        cells: impl IntoIterator<Item = (i32, i32)>,
        types: &[&str],
    ) -> Vec<u64> {
        use crate::sim::movement::locomotor::MovementLayer;

        let owner = sim.interner().resolve(house).to_string();
        let free: Vec<(u16, u16)> = cells
            .into_iter()
            .filter_map(|(rx, ry)| {
                let (rx, ry) = (u16::try_from(rx).ok()?, u16::try_from(ry).ok()?);
                let walkable = sim
                    .path_grid()
                    .is_some_and(|grid| grid.is_walkable_for_infantry(rx, ry));
                let empty = sim
                    .occupancy()
                    .get(rx, ry)
                    .is_none_or(|cell| cell.is_empty_on(MovementLayer::Ground));
                (walkable && empty).then_some((rx, ry))
            })
            .collect();
        let mut free = free.into_iter();
        types
            .iter()
            .map(|type_name| {
                free.by_ref()
                    .find_map(|(rx, ry)| {
                        let z = sim.terrain_cell_level(rx, ry).unwrap_or(0);
                        sim.spawn_object_at_height(type_name, &owner, rx, ry, 0, z, rules)
                    })
                    .expect("a free cell")
            })
            .collect()
    }

    /// The cells within 10 of `centre` on both axes, nearest first.
    fn cells_nearest(centre: (i32, i32)) -> Vec<(i32, i32)> {
        let mut offsets: Vec<(i32, i32)> = (0..441).map(|n| (n % 21 - 10, n / 21 - 10)).collect();
        offsets.sort_by_key(|&(dx, dy)| (dx * dx + dy * dy, dy, dx));
        offsets
            .into_iter()
            .map(|(dx, dy)| (centre.0 + dx, centre.1 + dy))
            .collect()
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

    /// The local Allied player's Spy sent into a Normal Soviet house's Tesla
    /// Reactor walks in and leaves the game; the Soviet power blacks out for
    /// `SpyPowerBlackout=` frames, and the sim announces it for the local
    /// player's EVA (`sim::spy_infiltration`).
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_player_spy_blacks_out_a_computer_power_plant() {
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::spy_infiltration::InfiltrationEffect;
        use crate::sim::world::SimSoundEvent;
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

        let (mut scenario, _) =
            retail_battle(|_| {}, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
        let soviet = house_of(scenario.sim(), "Russians");
        let mut reactor = None;
        for _ in 0..6000 {
            scenario.tick();
            let sim = scenario.sim();
            reactor = sim
                .entities()
                .values_with_status()
                .find(|(entity, status)| {
                    entity.owner() == soviet
                        && !status.is_dying()
                        && !status.in_limbo()
                        && sim.interner().resolve(entity.type_ref()) == "NAPOWR"
                })
                .map(|(entity, _)| entity.stable_id());
            if reactor.is_some() {
                break;
            }
        }
        let reactor = reactor.expect("a Tesla Reactor");
        // Past its build-up.
        for _ in 0..300 {
            scenario.tick();
        }
        let runtime = &mut scenario.runtime;
        let (sim, rules) = (&mut runtime.simulation, &runtime.resources.rules);
        let at = {
            let entity = sim.entities().get(reactor).expect("the reactor stands");
            (
                i32::from(entity.position.rx()),
                i32::from(entity.position.ry()),
            )
        };
        let america = house_of(sim, "Americans");
        let cells = cells_nearest(at)
            .into_iter()
            .filter(|&(rx, ry)| (rx - at.0).abs().max((ry - at.1).abs()) >= 3);
        let spy = spawn_on_free_cells(sim, rules, america, cells, &["SPY"])[0];
        let tick = sim.session().tick();
        sim.queue_command(CommandEnvelope::new(
            america,
            tick + 1,
            Command::CaptureBuilding {
                engineer_id: spy,
                target_building_id: reactor,
            },
        ));
        let mut announced = None;
        for _ in 0..600 {
            let output = tick_with_due_commands(&mut scenario);
            announced = announced.or(output.sound_events.iter().find_map(|event| match event {
                SimSoundEvent::BuildingInfiltrated {
                    owner,
                    infiltrator,
                    effect,
                    ..
                } => Some((*owner, *infiltrator, *effect)),
                _ => None,
            }));
            if scenario.sim().entities().get(spy).is_none() {
                break;
            }
        }
        let sim = scenario.sim();
        assert_eq!(
            announced,
            Some((soviet, america, InfiltrationEffect::Power)),
            "the spy never went in"
        );
        assert!(sim.entities().get(spy).is_none(), "the spy stayed");
        let frame = sim.session().binary_frame();
        assert!(sim.power_states()[&soviet].blackout_remaining(frame) > 0);
    }

    /// A Normal American house's Tanya (retail `[TANY]`: `C4=yes`,
    /// `Secondary=Sapper`) handed a Soviet Tesla Reactor eight cells away
    /// with Attack, as a team's action 46 does. Mission_Attack's C4 arm heads
    /// her in on Sabotage, she plants on the first reactor cell she reaches,
    /// and retail `C4Delay=.03` sets the charge off 26 frames later. The
    /// reactor dies; she lives.
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_computer_tanya_plants_c4_on_a_tesla_reactor() {
        use crate::sim::combat::TargetKind;
        use crate::sim::mission::{MissionId, MissionType};
        use crate::sim::world::FrameEffects;
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

        let (mut scenario, _) = retail_battle(
            |session| {
                session.local_slot_mut().country = LaunchCountry::Russia;
                session.options.unit_count = 0;
            },
            &[(LaunchCountry::America, AiDifficulty::Normal)],
        );
        // As the spy team's test waits: the American yard's deploy sends
        // every ground Techno of the house to the new base
        // (`HouseClass::MoveGroundForcesToBase @ 0x0050C920`) and would call
        // Tanya off the reactor.
        let america = house_of(scenario.sim(), "Americans");
        for _ in 0..300 {
            scenario.tick();
            if scenario.sim().entities().values().any(|entity| {
                entity.owner() == america
                    && entity.category().is_structure()
            }) {
                break;
            }
        }
        let runtime = &mut scenario.runtime;
        let (sim, rules) = (&mut runtime.simulation, &runtime.resources.rules);
        let soviet = house_of(sim, "Russians");
        let at = |sim: &Simulation, id| {
            let entity = sim.entities().get(id).expect("spawned");
            (
                i32::from(entity.position.rx()),
                i32::from(entity.position.ry()),
            )
        };
        let mcv_of = |sim: &Simulation, house| {
            sim.entities()
                .iter_sorted()
                .find(|(_, entity)| entity.owner() == house)
                .map(|(id, _)| id)
                .expect("the house's MCV")
        };
        let (mx, my) = at(sim, mcv_of(sim, soviet));
        let reactor = spawn_on_free_cells(
            sim,
            rules,
            soviet,
            cells_nearest((mx + 5, my + 5)),
            &["NAPOWR"],
        )[0];
        let (rx, ry) = at(sim, reactor);
        // Out towards the American MCV: some nearer cells the other way lie
        // in no zone (see the spy team's test).
        let (ax, ay) = at(sim, mcv_of(sim, america));
        let reach = (ax - rx).abs().max((ay - ry).abs()).max(1);
        let toward = (rx + (ax - rx) * 8 / reach, ry + (ay - ry) * 8 / reach);
        let cells = cells_nearest(toward)
            .into_iter()
            .filter(|&(x, y)| (x - rx).abs().max((y - ry).abs()) >= 6);
        let tanya = spawn_on_free_cells(sim, rules, america, cells, &["TANY"])[0];
        let now = sim.session().binary_frame();
        sim.substrate_mut_for_test()
            .mission_assign_exact(tanya, MissionId::from_known(MissionType::Attack), now)
            .unwrap();
        sim.assign_target_represented(
            tanya,
            Some(TargetKind::Entity(reactor)),
            rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
        let (mut sabotage, mut planted, mut died) = (None, None, None);
        for frame in 1..=1_500u32 {
            tick_with_due_commands(&mut scenario);
            let sim = scenario.sim();
            if sabotage.is_none()
                && sim.entities().current_mission(tanya) == Some(MissionType::Sabotage)
            {
                sabotage = Some(frame);
            }
            if planted.is_none()
                && let Some(pending) = sim
                    .entities()
                    .get(reactor)
                    .and_then(|reactor| reactor.building.pending_c4_detonation_for_test().pending())
            {
                planted = Some((frame, pending));
            }
            if sim
                .entities()
                .status(reactor)
                .is_none_or(crate::sim::entity_store::HotStatus::is_dying)
            {
                died = Some(frame);
                break;
            }
        }
        eprintln!("TANY: Sabotage at {sabotage:?}, planted {planted:?}, reactor died {died:?}");
        assert!(sabotage.is_some(), "Tanya never took Sabotage");
        let (plant_frame, pending) = planted.expect("Tanya planted no charge");
        assert_eq!(pending.source_entity_id(), Some(tanya));
        assert_eq!(pending.timer().duration(), 26);
        assert_eq!(died, Some(plant_frame + 26));
        assert!(
            scenario
                .sim()
                .entities()
                .core_of(tanya)
                .is_some_and(|core| !core.status().is_dying() && core.is_alive()),
            "Tanya died"
        );
    }

    /// A Normal Soviet house's War Miner out on the ore with a load, brought
    /// to half strength and shot by a Grizzly: its refinery answers its HELLO
    /// and it queues Enter (`combat::unit_damage_response`), then docks.
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_damaged_computer_miner_heads_for_its_refinery() {
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::mission::{MissionId, MissionType};
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

        let (mut scenario, _) =
            retail_battle(|_| {}, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
        let soviet = house_of(scenario.sim(), "Russians");
        let harvest = MissionId::from_known(MissionType::Harvest);
        let mut miner = None;
        for _ in 0..6000 {
            scenario.tick();
            let sim = scenario.sim();
            miner = sim
                .entities()
                .iter_with_hot()
                .find(|&(id, entity, hot)| {
                    entity.owner() == soviet
                        && !hot.status().is_dying()
                        && sim.interner().resolve(entity.type_ref()) == "HARV"
                        && entity.seldom.radio_contacts.is_empty()
                        && hot.mission().current() == harvest
                        && sim
                            .miner(id)
                            .is_some_and(|miner| miner.cargo().len() >= 5)
                })
                .map(|(id, _, _)| id);
            if miner.is_some() {
                break;
            }
        }
        let miner = miner.expect("a loaded War Miner on the ore");
        let runtime = &mut scenario.runtime;
        let (sim, rules) = (&mut runtime.simulation, &runtime.resources.rules);
        let strength = rules.object("HARV").expect("retail HARV").strength;
        let at = {
            sim.entities_mut_for_test()
                .health_mut_for_test(miner)
                .unwrap()
                .set_for_test(strength / 2);
            let entity = sim.entities().get(miner).unwrap();
            (
                i32::from(entity.position.rx()),
                i32::from(entity.position.ry()),
            )
        };
        let america = house_of(sim, "Americans");
        let cells = cells_nearest(at)
            .into_iter()
            .filter(|&(rx, ry)| (rx - at.0).abs().max((ry - at.1).abs()) >= 2);
        let tank = spawn_on_free_cells(sim, rules, america, cells, &["MTNK"])[0];
        let tick = sim.session().tick();
        sim.queue_command(CommandEnvelope::new(
            america,
            tick + 1,
            Command::Attack {
                attacker_id: tank,
                target_id: miner,
            },
        ));
        let enter = MissionId::from_known(MissionType::Enter);
        let (mut entered, mut docked) = (None, None);
        for frame in 1..=900u32 {
            tick_with_due_commands(&mut scenario);
            let sim = scenario.sim();
            let (entity, hot) = sim.entities().get_with_hot(miner).expect("the miner lives");
            let refinery = entity.seldom.radio_contacts.slot(0).filter(|&dock| {
                sim.entities().get(dock).is_some_and(|dock| {
                    dock.owner() == soviet && sim.interner().resolve(dock.type_ref()) == "NAREFN"
                })
            });
            if entered.is_none()
                && refinery.is_some()
                && (hot.mission().queued() == enter || hot.mission().current() == enter)
            {
                entered = Some(frame);
            }
            if entered.is_some() && entity.seldom.tether.partner().is_some() {
                docked = Some(frame);
                break;
            }
        }
        eprintln!("entered {entered:?}, docked {docked:?}");
        assert!(entered.is_some(), "the miner never headed for its refinery");
        assert!(docked.is_some(), "the miner never docked");
    }

    /// A Normal Soviet house on XMP03T4 whose refineries and War Miners are
    /// gone needs no rebuild a credit above a refinery's price, and does a
    /// credit below it (`sim::ai_build_need`). There, the strategy tick's
    /// Manage_Build_Queue sells the last sellable building of its base plan,
    /// which pays, and chooses a refinery. The yard stands, nothing is sent
    /// to hunt, and the yard builds the refinery, which brings a War Miner
    /// back.
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_broke_computer_house_sells_to_rebuild_its_refinery() {
        use crate::sim::ai_build_need::MANAGE_CALLS;
        use crate::sim::mission::{MissionId, MissionType};
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

        let (mut scenario, _) =
            retail_battle(|_| {}, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
        let soviet = house_of(scenario.sim(), "Russians");
        // The house's live objects of type `name`, on the map or, with
        // `limbo`, in limbo too (a factory's product).
        let of_type = |sim: &Simulation, name: &str, limbo: bool| -> Vec<u64> {
            sim.entities()
                .values_with_status()
                .filter(|(entity, status)| {
                    !status.is_dying()
                        && (limbo || !status.in_limbo())
                        && entity.owner() == soviet
                        && sim.interner().resolve(entity.type_ref()) == name
                })
                .map(|(entity, _)| entity.stable_id())
                .collect()
        };
        let mut standing = None;
        for frame in 1..=9000u32 {
            scenario.tick();
            let sim = scenario.sim();
            let economy = ["NAREFN", "HARV"]
                .iter()
                .all(|name| of_type(sim, name, true).len() == of_type(sim, name, false).len());
            if economy
                && ["NAREFN", "NAWEAP", "HARV"]
                    .iter()
                    .all(|name| !of_type(sim, name, false).is_empty())
            {
                standing = Some(frame);
                break;
            }
        }
        assert!(
            standing.is_some(),
            "the base never stood with a refinery, a war factory and a miner"
        );
        let runtime = &mut scenario.runtime;
        let (sim, rules) = (&mut runtime.simulation, &runtime.resources.rules);
        let lost: Vec<u64> = ["NAREFN", "HARV"]
            .iter()
            .flat_map(|name| of_type(&*sim, name, false))
            .collect();
        for id in lost {
            sim.uninit_with_rules(id, rules);
        }
        let price = sim.cost_of(
            soviet,
            rules.object("NAREFN").expect("retail NAREFN"),
            rules,
        );
        // A yard's house can make money above the refinery's price, and must
        // rebuild below it.
        for (credits, need) in [(price + 1, false), (price - 1, true)] {
            sim.houses_mut_for_test()
                .get_mut(&soviet)
                .unwrap()
                .economy_mut()
                .set_credits_for_test(credits);
            assert_eq!(
                crate::sim::ai_build_need::check_build_need(
                    sim.entities(),
                    sim.interner(),
                    sim.production(),
                    sim.session(),
                    sim.houses(),
                    rules,
                    soviet
                ),
                need,
                "{credits} credits"
            );
        }
        let refinery = rules.building_type_index("NAREFN").expect("retail NAREFN");
        let (selling, construction) = (
            MissionId::from_known(MissionType::Selling),
            MissionId::from_known(MissionType::Construction),
        );
        MANAGE_CALLS.set(Some(0));
        let (mut managed, mut chosen, mut rebuilt, mut mined) = (None, None, None, None);
        let mut sold = std::collections::BTreeMap::new();
        for frame in 1..=9000u32 {
            scenario.tick();
            let sim = scenario.sim();
            if managed.is_none() && MANAGE_CALLS.get().is_some_and(|calls| calls > 0) {
                managed = Some(frame);
            }
            for (id, entity, hot) in sim.entities().iter_with_hot() {
                if entity.owner() == soviet
                    && entity.category().is_structure()
                    && hot.mission().current() == selling
                {
                    sold.entry(id).or_insert_with(|| {
                        (frame, sim.interner().resolve(entity.type_ref()).to_string())
                    });
                }
            }
            if chosen.is_none()
                && managed.is_some()
                && sim.houses()[&soviet].ai_production().building_choice() == refinery
            {
                chosen = Some(frame);
            }
            if rebuilt.is_none()
                && of_type(sim, "NAREFN", false).iter().any(|&id| {
                    sim.entities()
                        .mission(id)
                        .is_some_and(|mission| mission.current() != construction)
                })
            {
                rebuilt = Some(frame);
            }
            if mined.is_none() && !of_type(sim, "HARV", false).is_empty() {
                mined = Some(frame);
            }
            if rebuilt.is_some() && mined.is_some() {
                break;
            }
        }
        let calls = MANAGE_CALLS.take().unwrap_or(0);
        let sim = scenario.sim();
        let hunting = sim.houses()[&soviet].strategy_emergency().all_to_hunt_bias();
        let yards = of_type(sim, "NACNST", false).len();
        eprintln!(
            "base standing at {standing:?}; Manage_Build_Queue first at {managed:?} ({calls} \
             calls), refinery chosen at {chosen:?}, standing at {rebuilt:?}, miner back at \
             {mined:?}; {yards} yards, hunting {hunting}; sold (frame, type) {:?}",
            sold.values().collect::<Vec<_>>()
        );
        assert!(managed.is_some(), "Manage_Build_Queue never ran");
        assert!(!sold.is_empty(), "the house sold nothing");
        assert!(
            sold.values().all(|(_, name)| name != "NACNST") && yards > 0,
            "the house sold its yard"
        );
        assert!(!hunting, "the house sent everything to hunt");
        assert!(chosen.is_some(), "the house never chose a refinery");
        assert!(rebuilt.is_some(), "no refinery was rebuilt");
        assert!(mined.is_some(), "no War Miner came back");
    }
}

#[cfg(all(test, tests_scenario))]
mod launch_special_flags_tests {
    use super::driverless::{load_session, verify_replay};
    use super::*;

    #[test]
    #[ignore = "requires installed retail assets"]
    fn skirmish_checkpoint_records_the_uncommitted_score_frame() {
        use crate::sim::house_state::HouseOutcomeKind;
        use crate::sim::replay::ReplayLaunchInput;
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
        let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
        let map = "XMP03T4.MAP";
        let launch = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
        let mut scene = load_session(&retail, map, 1, launch.clone()).unwrap();
        let mut origin =
            record_authored_match(&mut scene, ReplayLaunchInput::Slots(&launch), 4).unwrap();
        let rt = &mut scene.runtime;
        assert!(rt.simulation.flag_player_outcome(
            HouseOutcomeKind::Defeat,
            true,
            &rt.resources.rules,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        origin.finish(&rt.simulation);
        let start = origin.checkpoint(&mut rt.simulation).unwrap();
        let mut recorded = record_frames(rt, start, 300, &[]).unwrap();
        let score = rt.simulation.terminal_score_snapshot().unwrap();
        let report = verify_replay(&retail, &recorded, None).unwrap();
        assert_eq!(report.terminal_score_snapshot.as_ref(), Some(score));
        assert_eq!(report.final_tick + 1, 4 + report.checked_hashes as u64);
        assert!(recorded.checkpoint(&mut rt.simulation).is_err());
        let mut missing = serde_json::to_value(&recorded).unwrap();
        missing["ending"]["terminal_score_snapshot"] = serde_json::Value::Null;
        let invalid: crate::sim::replay::ReplayLog = serde_json::from_value(missing).unwrap();
        assert!(invalid.standalone_startup().is_err());
        recorded.ticks.last_mut().unwrap().tick += 1;
        assert!(recorded.standalone_startup().is_err());
    }

    #[test]
    #[ignore = "requires installed retail assets"]
    fn skirmish_checkpoint_matches_uninterrupted_frames_twice() {
        use crate::sim::replay::{ReplayLaunchInput, ReplayLog};
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
        let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
        let map = "XMP03T4.MAP";
        let launch = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
        let mut original = load_session(&retail, map, 1, launch.clone()).unwrap();
        let log =
            record_authored_match(&mut original, ReplayLaunchInput::Slots(&launch), 12).unwrap();
        let checkpoint = log.checkpoint(&mut original.runtime.simulation).unwrap();
        let mut bytes = Vec::new();
        checkpoint.write_json(&mut bytes).unwrap();
        use crate::sim::command::{Command, CommandEnvelope};
        let commands = [CommandEnvelope::new(
            original.sim().session().current_house().unwrap(),
            13,
            Command::SetGameSpeed { speed: 4 },
        )];
        let expected = record_frames(&mut original.runtime, checkpoint, 16, &commands).unwrap();
        assert!(!expected.ticks[0].commands.is_empty());
        let mut damaged = expected.clone();
        damaged.ticks[0].state_hash = None;
        assert!(damaged.standalone_startup().is_err());
        damaged.ticks[0].state_hash = Some(0);
        damaged.ticks[0].tick = 1;
        assert!(damaged.standalone_startup().is_err());
        let mut invalid = serde_json::to_value(&expected).unwrap();
        invalid["startup"]["checkpoint"]["layout"] = 0.into();
        assert!(ReplayLog::decode_json(&serde_json::to_vec(&invalid).unwrap()).is_err());
        invalid["startup"]["checkpoint"] = serde_json::Value::Null;
        assert!(ReplayLog::decode_json(&serde_json::to_vec(&invalid).unwrap()).is_err());
        let input = ReplayLog::decode_json(&bytes).unwrap();
        let startup = input.standalone_startup().unwrap();
        let started = std::time::Instant::now();
        let scene = driverless::load_replay_start(&retail, map, startup).unwrap();
        eprintln!("load {:?}", started.elapsed());
        let bound = crate::sim::replay::SkirmishCheckpoint::bind(
            scene.runtime,
            input,
            &scene.source,
            scene.map.ini.content_hash(),
        )
        .unwrap();
        for _ in 0..2 {
            let started = std::time::Instant::now();
            let mut runtime = bound.restore().unwrap();
            eprintln!("restore {:?}", started.elapsed());
            let log = record_frames(&mut runtime, bound.begin_recording(), 16, &commands).unwrap();
            assert_eq!(
                serde_json::to_vec(&log.ticks).unwrap(),
                serde_json::to_vec(&expected.ticks).unwrap()
            );
            assert_eq!(runtime.simulation.state_hash(), original.sim().state_hash());
            assert_eq!(
                runtime.simulation.scenario_rng().logical_state(),
                original.sim().scenario_rng().logical_state()
            );
            assert_eq!(
                runtime.simulation.main_rng().logical_state(),
                original.sim().main_rng().logical_state()
            );
            assert_eq!(
                runtime.simulation.mapgen_rng().logical_state(),
                original.sim().mapgen_rng().logical_state()
            );
        }
        assert_eq!(
            verify_replay(&retail, &expected, None).unwrap().final_tick,
            28
        );
    }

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
        let state = battle.sim().ore_growth_state_for_test().native_tiberium_state();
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
        use crate::sim::replay::{ReplayLaunchInput, ReplayLog};

        let Some((retail, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let map = "XMP03T4.MAP";
        use crate::skirmish_launch::AiDifficulty;
        let launch = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
        let slots = MatchLaunchDescriptor::from_resolved(launch.clone()).unwrap();
        // A solo Battle following a network game has the same flags as a v6
        // solo recording made before fresh offline staging was distinguished.
        let mut battle = load_with_inputs(
            &NoPlugins,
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
            crate::sim::smudge_grid::MapSmudgePlacement::Authored,
        )
        .unwrap();
        let log =
            record_authored_match(&mut battle, ReplayLaunchInput::Slots(&launch), 1)
                .unwrap();
        let mut bytes = Vec::new();
        log.write_json(&mut bytes).unwrap();
        let recorded = ReplayLog::decode_json(&bytes).unwrap();
        assert_eq!(
            verify_replay(&retail, &recorded, None)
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
            scene.sim().session().harvester_immune(),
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
            !plain.sim().session().harvester_immune(),
            "the default skirmish session leaves the bit clear"
        );
    }
}

#[cfg(all(test, tests_scenario))]
mod launch_alliance_tests {
    use super::driverless::{battle_session, load_session};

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

#[cfg(all(test, tests_scenario))]
mod special_house_type_tests {
    use super::driverless::{battle_session, load_session};
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchTeam};

    /// `map` (Latin-1 text) as a survival map writes it: its `[Neutral]`
    /// names `Country=Russians` and `MultiplayPassive=no`, the first
    /// `[Structures]` building is Neutral's, and its type is made
    /// significant, so it keeps Neutral alive. Returns the type.
    fn as_survival_map(map: &str) -> (String, String) {
        let mut section = String::new();
        let mut building = None;
        for line in map.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                section = line.to_ascii_lowercase();
            } else if section == "[structures]" && building.is_none() {
                building = line
                    .split_once('=')
                    .and_then(|(_, value)| value.split(',').nth(1))
                    .map(str::to_owned);
            }
        }
        let building = building.expect("the map places a building");
        let building_header = format!("[{}]", building.to_ascii_lowercase());
        let (mut out, mut section) = (String::new(), String::new());
        let (mut neutral_seen, mut building_seen, mut moved) = (false, false, false);
        for line in map.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                section = trimmed.to_ascii_lowercase();
                out.push_str(trimmed);
                out.push('\n');
                if section == "[neutral]" {
                    neutral_seen = true;
                    out.push_str("Country=Russians\nMultiplayPassive=no\n");
                }
                if section == building_header {
                    building_seen = true;
                    out.push_str("Insignificant=no\n");
                }
                continue;
            }
            let key = trimmed
                .split_once('=')
                .map(|(key, _)| key.trim().to_ascii_lowercase());
            match key.as_deref() {
                Some("country" | "multiplaypassive") if section == "[neutral]" => continue,
                Some("insignificant") if section == building_header => continue,
                Some(_) if section == "[structures]" && !moved => {
                    moved = true;
                    let (key, value) = trimmed.split_once('=').unwrap();
                    let (_, rest) = value.split_once(',').unwrap();
                    out.push_str(&format!("{key}=Neutral,{rest}\n"));
                    continue;
                }
                _ => {}
            }
            out.push_str(trimmed);
            out.push('\n');
        }
        if !neutral_seen {
            out.push_str("[Neutral]\nCountry=Russians\nMultiplayPassive=no\n");
        }
        if !building_seen {
            out.push_str(&format!("[{building}]\nInsignificant=no\n"));
        }
        (out, building)
    }

    /// Skirmish `CreateHouses` builds Neutral from the "Neutral" HouseType
    /// (`HouseTypeClass::FindIndexOfName @ 0x005117D0` at `0x006882E6`); a
    /// map House's `Country=` is read only by the campaign reader
    /// (`HouseClass::Read_INI`, `0x005009FD`). Survival maps (Survive It,
    /// the RAZER maps) name `Country=Russians` there and turn
    /// `MultiplayPassive=` off to make Neutral their enemy. Built as
    /// Russians, Neutral took that name, its buildings found no owner, and
    /// the empty House lost at frame 1: a human teamed with an AI then won
    /// at once. Neutral must keep its type and buildings and stay in play.
    #[test]
    fn a_survival_maps_neutral_keeps_its_type_buildings_and_place_in_the_match() {
        let Some((root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let retail = assets.get_ref("XMP29U2.MAP").expect("retail XMP29U2.MAP");
        let text: String = retail.iter().map(|&byte| char::from(byte)).collect();
        let (survival, building) = as_survival_map(&text);
        let roster = crate::map::houses::parse_house_roster(
            &crate::rules::ini_parser::IniFile::from_str(&survival),
            &[],
            None,
        );
        assert_eq!(
            roster
                .houses
                .iter()
                .find(|house| house.name.eq_ignore_ascii_case("Neutral"))
                .and_then(|house| house.country.as_deref()),
            Some("Russians"),
            "the map's own [Neutral] names another Country"
        );
        let path = std::env::temp_dir().join(format!(
            "vera20k-survival-neutral-{}.map",
            std::process::id()
        ));
        std::fs::write(&path, survival.chars().map(|c| c as u8).collect::<Vec<_>>()).unwrap();
        let map = path.to_str().unwrap();
        let mut session = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
        session.humans[0].slot.team = LaunchTeam::Team(0);
        session.opponents[0].team = LaunchTeam::Team(0);
        let loaded = load_session(&root, map, 0x1234_5678, session);
        let _ = std::fs::remove_file(&path);
        let mut scene = loaded.unwrap();

        let sim = scene.sim();
        let neutral = sim.interner().get("Neutral").expect("Neutral House");
        let player = sim.session().current_house().expect("local House");
        let house = &sim.houses()[&neutral];
        assert_eq!(
            house
                .country()
                .map(|country| sim.interner().resolve(country)),
            Some("Neutral")
        );
        assert!(
            !house.multiplay_passive(),
            "the map's [Neutral] rules still make Neutral an enemy"
        );
        assert!(
            sim.entities().values().any(|entity| {
                entity.category().is_structure()
                    && entity.owner() == neutral
                    && sim.interner().resolve(entity.type_ref()) == building
            }),
            "Neutral's {building} is placed"
        );
        // Past frame 1's defeat check and the 90-frame savour delay.
        while scene.sim().session().binary_frame() < 120 {
            scene.tick();
        }
        let sim = scene.sim();
        assert!(!sim.houses()[&neutral].is_defeated());
        assert_eq!(
            sim.ready_outcome_for_owner(player)
                .map(|outcome| outcome.kind),
            None
        );
    }
}
