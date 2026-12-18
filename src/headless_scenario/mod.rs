// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Headless retail-scenario loading for parity runs (no GPU, no window), with
//! the simulation modules and the drivers of the crates above `vera20k-sim`.
//!
//! `vera20k_sim::sim::headless_scenario` loads the scenario. Each function here
//! passes it [`HeadlessPlugins`]: the modules prepared with the rules
//! (`vera20k-sim-ext`) and the drivers of VERA AI's commanders
//! (`vera20k-sim-commander`), of the team scripts (`vera20k-sim-teams`) and
//! of the module host.

// Authored campaigns can start team scripts on their first frame.
#[cfg(all(test, tests_vera_ai))]
mod campaign_tests;
// The simulation modules' tests, which load scenarios with their drivers.
#[cfg(all(test, tests_sim_ext_modules))]
mod ext_module_tests;
// Retail matches whose computer houses play VERA AI's commander.
#[cfg(all(test, tests_vera_ai))]
mod vera_ai_tests;

use std::path::Path;

use crate::assets::asset_manager::AssetManager;
use crate::rules::ini_parser::IniFile;
use crate::sim::drivers::SimDrivers;
use crate::sim::headless_scenario::{self as loader, ScenarioModules, ScenarioPlugins};
use crate::sim::world::Simulation;
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, SkirmishLaunchSession};

pub use crate::sim::headless_scenario::{
    CampaignStageCheck, HeadlessScenario, SIM_TICK_MS, battle_session, record_authored_match,
};
#[cfg(any(test, feature = "test-support"))]
pub use crate::sim::headless_scenario::{RetailHarrierDockScene, bridge_test_evidence};
#[cfg(any(test, feature = "test-support"))]
pub mod radiation_test_evidence;

/// The same session with the local country, the skirmish options and the
/// computer houses' `LaunchTeam` named.
///
/// A retail Skirmish setup stores a team per seat, and `launch_alliance_map`
/// (`sim::scenario_bootstrap`) allies every seat on the same team. A setup whose
/// twenty-nine computers all carry team 3 is therefore one human against a
/// twenty-nine-member alliance, which is a different battle from the same seats
/// with no team at all (`LaunchTeam::None`), where every house is at war with
/// every other. The team is the scenario, not a cosmetic seat column, so a
/// harness that cannot state it cannot reproduce a saved setup.
pub fn battle_session_with_seats(
    selected_map_file: &str,
    opponents: &[(LaunchCountry, AiDifficulty)],
    local_country: LaunchCountry,
    options: crate::skirmish_launch::SkirmishLaunchOptions,
    ai_team: crate::skirmish_launch::LaunchTeam,
) -> SkirmishLaunchSession {
    use crate::skirmish_launch::{
        BATTLE_MODE_ID, LaunchStartPosition, LaunchTeam, SkirmishAiSlot, SkirmishLaunchMode,
        SkirmishLocalSlot,
    };

    SkirmishLaunchSession::from_rows(
        SkirmishLaunchMode::stock(BATTLE_MODE_ID).expect("stock Battle row"),
        Some(selected_map_file.to_string()),
        vec![crate::skirmish_launch::SkirmishHumanSlot {
            raw_slot_index: Some(0),
            name: "Player".to_string(),
            slot: SkirmishLocalSlot {
                country: local_country,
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
                team: ai_team,
                difficulty,
            })
            .collect(),
        options,
    )
}

/// What every headless load adds: the simulation modules (RFC 0001) and the
/// drivers of [`sim_drivers`].
pub struct HeadlessPlugins;

impl ScenarioPlugins for HeadlessPlugins {
    fn prepare_modules(
        &self,
        assets: &AssetManager,
        mod_module: Option<&[u8]>,
        mod_rules: &IniFile,
        map: &IniFile,
        player_budget: u32,
        mod_ai_seats: usize,
        automation_allowed: bool,
    ) -> Result<Box<dyn ScenarioModules>, String> {
        vera20k_sim_ext::prepare_scenario_modules(
            assets,
            mod_module,
            mod_rules,
            map,
            player_budget,
            mod_ai_seats,
            automation_allowed,
        )
    }

    fn drivers(&self) -> SimDrivers {
        sim_drivers()
    }
}

/// The drivers of the crates above `vera20k-sim` that run a match: VERA AI's
/// commanders (`vera20k-sim-commander`), the simulation modules
/// (`vera20k-sim-ext`) and the team scripts (`vera20k-sim-teams`). This is
/// the lowest crate that links them all, and `vera20k_core` re-exports it.
/// Every match gets them: the headless runner's scenarios in its one loader,
/// the client's in `SimHost::install`, and a staged player save in
/// `StagedPlayerSave::load`, which takes them so the restore can re-create
/// the save's modules. A world with a VERA AI commander and no driver stops a
/// debug build.
pub fn sim_drivers() -> SimDrivers {
    SimDrivers {
        commander: Some(vera20k_sim_commander::driver()),
        ext: Some(vera20k_sim_ext::driver()),
        teams: Some(vera20k_sim_teams::driver()),
    }
}

/// Plugs [`sim_drivers`] into `sim`.
pub fn attach_sim_drivers(sim: &mut Simulation) {
    sim.attach_drivers(sim_drivers());
}

/// Plugs [`sim_drivers`] into a save about to be restored: the restore
/// re-creates its modules, and the restored world keeps the drivers.
pub fn attach_snapshot_drivers(snapshot: &mut crate::sim::snapshot::GameSnapshot) {
    snapshot.attach_drivers(sim_drivers());
}

/// Load `map_file_name` from the retail install at `retail_dir` with a pinned seed.
///
/// `map_file_name` uses the game's shared loose/MIX source resolver (e.g.
/// `"Dustbowl.mmx"` or `"XMP03T4.MAP"`).
pub fn load(retail_dir: &Path, map_file_name: &str, seed: u32) -> Result<HeadlessScenario, String> {
    loader::load(&HeadlessPlugins, retail_dir, map_file_name, seed)
}

/// Load `map_file_name` as `session` launches it (see [`battle_session`]).
pub fn load_session(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    session: SkirmishLaunchSession,
) -> Result<HeadlessScenario, String> {
    loader::load_session(&HeadlessPlugins, retail_dir, map_file_name, seed, session)
}

/// [`loader::load_with_launch`]: an explicit resolved launch.
pub fn load_with_launch(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
) -> Result<HeadlessScenario, String> {
    loader::load_with_launch(&HeadlessPlugins, retail_dir, map_file_name, seed, launch)
}

/// [`loader::load_with_launch_and_ini`]: explicit asset policy and launch
/// GameMode.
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
    loader::load_with_launch_and_ini(
        &HeadlessPlugins,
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

/// [`loader::load_campaign_stage`]: a lockstep campaign from the map's own
/// Houses and the accepted role roster.
pub fn load_campaign_stage(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: crate::sim::scenario_bootstrap::AuthoredCampaignLaunch<'_>,
    accepted_native_id_prefix: Option<u32>,
    game_speed: Option<i32>,
    logical_map: Option<&str>,
) -> Result<HeadlessScenario, String> {
    loader::load_campaign_stage(
        &HeadlessPlugins,
        retail_dir,
        map_file_name,
        seed,
        launch,
        accepted_native_id_prefix,
        game_speed,
        logical_map,
    )
}

/// [`loader::check_campaign_stage`]: the author command's production
/// bootstrap and replay check.
pub fn check_campaign_stage(
    retail_dir: &Path,
    manifest_path: &Path,
    stage_id: &str,
    frames: u32,
) -> anyhow::Result<CampaignStageCheck> {
    loader::check_campaign_stage(
        &HeadlessPlugins,
        retail_dir,
        manifest_path,
        stage_id,
        frames,
    )
}

/// [`loader::load_replay_start`]: rebuild an authored map from the values
/// recorded at frame zero.
pub fn load_replay_start(
    retail_dir: &Path,
    map: &str,
    startup: &crate::sim::replay::ReplayStartup,
) -> anyhow::Result<HeadlessScenario> {
    loader::load_replay_start(&HeadlessPlugins, retail_dir, map, startup)
}

/// [`loader::verify_replay`]: reconstruct an authored replay with the same
/// loader and playback cursor as the client.
pub fn verify_replay(
    retail_dir: &Path,
    replay: &crate::sim::replay::ReplayLog,
    map_beside: Option<&str>,
) -> anyhow::Result<crate::sim::replay::ReplayVerification> {
    loader::verify_replay(&HeadlessPlugins, retail_dir, replay, map_beside)
}

/// [`loader::retail_harrier_dock_scene`] on `Death.mmx`.
#[cfg(any(test, feature = "test-support"))]
pub fn retail_harrier_dock_scene(retail: &Path) -> Result<RetailHarrierDockScene, String> {
    loader::retail_harrier_dock_scene(&HeadlessPlugins, retail)
}

/// [`loader::retail_harrier_dock_scene`] on an explicitly selected map.
#[cfg(any(test, feature = "test-support"))]
pub fn retail_harrier_dock_scene_on_map(
    retail: &Path,
    map: &str,
) -> Result<RetailHarrierDockScene, String> {
    loader::retail_harrier_dock_scene_on_map(&HeadlessPlugins, retail, map)
}

/// [`loader::load_with_registered_scenario_assets`]: the load after retail
/// scenario discovery registered loose YRO archives in `assets`.
#[cfg(any(test, feature = "test-support"))]
pub fn load_with_registered_scenario_assets(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
    assets: &mut AssetManager,
) -> Result<HeadlessScenario, String> {
    loader::load_with_registered_scenario_assets(
        &HeadlessPlugins,
        retail_dir,
        map_file_name,
        seed,
        launch,
        assets,
    )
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
    loader::load_with_mod_module(
        &HeadlessPlugins,
        retail_dir,
        map_file_name,
        seed,
        session,
        module,
    )
}

/// Test builds: [`load_session`] with the mod folder `mod_dir` selected
/// ([`loader::load_with_mod_folder`]).
#[cfg(any(test, feature = "test-support"))]
pub fn load_with_mod_folder(
    retail_dir: &Path,
    map_file_name: &str,
    seed: u32,
    session: SkirmishLaunchSession,
    mod_dir: &Path,
) -> Result<HeadlessScenario, String> {
    loader::load_with_mod_folder(
        &HeadlessPlugins,
        retail_dir,
        map_file_name,
        seed,
        session,
        mod_dir,
    )
}
