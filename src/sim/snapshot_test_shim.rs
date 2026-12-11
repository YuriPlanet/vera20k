//! Unit-test-only snapshot & replay fixture shims for `vera20k-sim`.
//!
//! Compiled strictly under `#[cfg(test)]` inside `vera20k-sim` (never in
//! `--lib`, `test-support`, `wasm`, or `android`). Full `GameSnapshot`
//! envelopes, layout tracing, migration, and production replay live above
//! `vera20k-sim` in `vera20k-sim-snapshot`.

use serde::{Deserialize, Serialize};

use crate::rules::ruleset::RuleSet;
use crate::sim::command::CommandEnvelope;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_hierarchy::{ZONE_PRECHECK_LEVELS, ZoneLevelGraph};
use crate::sim::runtime::SimRuntime;
use crate::sim::snapshot_restore::{
    AdmittedSnapshotCheckError, ManagerStores, ManagerStoresRef, SnapshotContinuation,
};
use crate::sim::world::{Simulation, TickLane};
use crate::util::save_codec;

#[cfg(test)] // shared by test groups
pub(crate) mod snapshot_shim {
    use super::*;
    use crate::sim::snapshot_restore::SnapshotMapRestoreOutput;
    pub use crate::sim::snapshot_restore::{
        PlayerSaveCells, SnapshotRestoreError, saved_ids,
    };

    #[derive(Debug, thiserror::Error)]
    pub enum SnapshotError {
        #[error("invalid saved module projectile path")]
        InvalidModuleProjectilePath,
        #[error("snapshot contains an invalid simulation random number cursor")]
        InvalidRandomCursor,
        #[error("snapshot map continuation does not match the saved scenario rules and authority")]
        InvalidContinuation,
        #[error("map hash {found:#018x} does not match active map {expected:#018x}")]
        MapMismatch { expected: u64, found: u64 },
        #[error("rules hash {found:#018x} does not match active rules {expected:#018x}")]
        RulesMismatch { expected: u64, found: u64 },
        #[error("snapshot map name {found:?} does not match active map {expected:?}")]
        MapNameMismatch { expected: String, found: String },
        #[error("deserialization failed: {0}")]
        DeserializeFailed(#[from] save_codec::Error),
    }

    #[derive(Serialize, Deserialize)]
    pub struct GameSnapshotHeader {
        pub layout: u32,
        pub map_hash: u64,
        pub rules_hash: u64,
        pub tick: u64,
        pub save_timestamp: u64,
        pub map_name: String,
    }

    pub fn snapshot_layout() -> u32 {
        0x8000_0001
    }

    #[derive(Serialize)]
    struct TestSnapshotRef<'a> {
        layout: u32,
        map_hash: u64,
        rules_hash: u64,
        tick: u64,
        save_timestamp: u64,
        map_name: String,
        sim: &'a Simulation,
        continuation: Option<SnapshotContinuation<&'a [ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>>,
        manager_stores: ManagerStoresRef<'a>,
    }

    #[derive(Serialize, Deserialize)]
    pub struct GameSnapshot {
        pub layout: u32,
        pub map_hash: u64,
        pub rules_hash: u64,
        pub tick: u64,
        pub save_timestamp: u64,
        pub map_name: String,
        pub sim: Simulation,
        continuation: Option<SnapshotContinuation<[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>>,
        manager_stores: ManagerStores,
    }

    impl GameSnapshot {
        pub fn read_header(bytes: &[u8]) -> Result<GameSnapshotHeader, SnapshotError> {
            Ok(save_codec::deserialize(bytes)?)
        }

        pub fn save(
            sim: &Simulation,
            map_hash: u64,
            rules_hash: u64,
            map_name: &str,
            save_timestamp: u64,
        ) -> Vec<u8> {
            save_codec::serialize(&TestSnapshotRef {
                layout: snapshot_layout(),
                map_hash,
                rules_hash,
                tick: sim.session().tick(),
                save_timestamp,
                map_name: map_name.to_string(),
                sim,
                continuation: sim.capture_snapshot_continuation(),
                manager_stores: ManagerStoresRef::capture(sim),
            })
            .expect("serialize test snapshot")
        }

        pub fn save_validated(
            sim: &Simulation,
            map_hash: u64,
            rules_hash: u64,
            _description: &str,
            save_timestamp: u64,
        ) -> Vec<u8> {
            Self::save(
                sim,
                map_hash,
                rules_hash,
                sim.session().map_name(),
                save_timestamp,
            )
        }

        pub fn load_unchecked(bytes: &[u8]) -> Result<Self, SnapshotError> {
            let mut snapshot: Self = save_codec::deserialize(bytes)?;
            snapshot.sim.reseed_rngs_for_stock_load();
            snapshot.manager_stores.install(&mut snapshot.sim);
            ManagerStores::mirror_caches(&mut snapshot.sim);
            Ok(snapshot)
        }

        pub fn load(bytes: &[u8]) -> Result<Self, SnapshotError> {
            Self::load_unchecked(bytes)
        }

        pub fn load_validated(
            bytes: &[u8],
            expected_map_hash: u64,
            expected_rules_hash: u64,
            expected_map_name: &str,
        ) -> Result<Self, SnapshotError> {
            let mut snapshot = Self::load_unchecked(bytes)?;
            if snapshot.map_hash != expected_map_hash {
                return Err(SnapshotError::MapMismatch {
                    expected: expected_map_hash,
                    found: snapshot.map_hash,
                });
            }
            if snapshot.rules_hash != expected_rules_hash {
                return Err(SnapshotError::RulesMismatch {
                    expected: expected_rules_hash,
                    found: snapshot.rules_hash,
                });
            }
            if snapshot.map_name != expected_map_name {
                return Err(SnapshotError::MapNameMismatch {
                    expected: expected_map_name.to_string(),
                    found: snapshot.map_name,
                });
            }
            snapshot
                .sim
                .check_admitted_snapshot(snapshot.continuation.is_some())
                .map_err(|error| match error {
                    AdmittedSnapshotCheckError::InvalidModuleProjectilePath => {
                        SnapshotError::InvalidModuleProjectilePath
                    }
                    AdmittedSnapshotCheckError::InvalidContinuation => {
                        SnapshotError::InvalidContinuation
                    }
                    AdmittedSnapshotCheckError::InvalidRandomCursor => {
                        SnapshotError::InvalidRandomCursor
                    }
                })?;
            Ok(snapshot)
        }

        pub fn restore_references_for_test(self) -> Result<Simulation, SnapshotRestoreError> {
            let mut simulation = self.sim;
            self.manager_stores.install(&mut simulation);
            simulation.restore_after_snapshot_load()?;
            Ok(simulation)
        }

        pub fn restore_player_world(
            self,
            process: crate::sim::world::SnapshotProcessState<'_>,
            rules: &RuleSet,
            terrain_template: crate::map::resolved_terrain::ResolvedTerrainGrid,
            terrain_speed_config: crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
            cells: PlayerSaveCells<'_, '_>,
        ) -> Result<(Simulation, SnapshotMapRestoreOutput), SnapshotRestoreError> {
            self.sim.restore_player_world_state(
                self.manager_stores,
                self.continuation,
                process,
                rules,
                terrain_template,
                terrain_speed_config,
                cells,
            )
        }
    }
}

#[cfg(test)] // shared by test groups
pub(crate) mod replay_shim {
    use super::*;
    pub use crate::sim::scenario_services::ScenarioServiceInput;
    pub use vera20k_sim_world::sim::replay::*;

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct ReplayTick {
        pub tick: u64,
        pub commands: Vec<CommandEnvelope>,
        pub state_hash: Option<u64>,
        pub scenario_services: Vec<ScenarioServiceInput>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct ReplayLog {
        pub header: ReplayHeader,
        pub ticks: Vec<ReplayTick>,
        pub initial_scenario_services: Vec<ScenarioServiceInput>,
    }

    impl ReplayLog {
        pub fn new(header: ReplayHeader) -> Self {
            Self {
                header,
                ticks: Vec::new(),
                initial_scenario_services: Vec::new(),
            }
        }

        pub fn record_tick(
            &mut self,
            tick: u64,
            commands: Vec<CommandEnvelope>,
            state_hash: Option<u64>,
        ) {
            self.ticks.push(ReplayTick {
                tick,
                commands,
                state_hash,
                scenario_services: Vec::new(),
            });
        }

        pub fn apply_scenario_service(
            &mut self,
            sim: &mut Simulation,
            service: ScenarioServiceInput,
        ) -> Vec<crate::sim::trigger_runtime::TriggerEffect> {
            let effects = service.apply(sim);
            if let Some(last) = self.ticks.last_mut() {
                last.scenario_services.push(service);
            } else {
                self.initial_scenario_services.push(service);
            }
            effects
        }
    }

    pub struct ReplayRunner;

    impl ReplayRunner {
        pub fn run_runtime(
            runtime: &mut SimRuntime,
            replay: &ReplayLog,
            tick_ms: u32,
        ) -> anyhow::Result<Vec<Option<u64>>> {
            runtime
                .simulation
                .set_debug_session_context(crate::sim::cheats::DebugSessionContext::Replay);
            anyhow::ensure!(
                runtime.simulation.session().pixel_conversion_bounds()
                    == replay.header.pixel_conversion_bounds,
                "replay pixel conversion bounds differ from the initialized match"
            );
            runtime
                .simulation
                .hash_state_every(std::num::NonZeroU64::MIN);
            for service in &replay.initial_scenario_services {
                let _ = service.apply(&mut runtime.simulation);
            }
            let mut hashes = Vec::with_capacity(replay.ticks.len());
            for entry in &replay.ticks {
                let due = runtime
                    .simulation
                    .take_due_replay_commands(entry.commands.iter().cloned());
                let output = runtime.advance_frame(
                    &due,
                    tick_ms,
                    TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::empty(),
                )?;
                let _ = runtime.simulation.drain_trigger_effects();
                hashes.push(output.tick.state_hash);
                for service in &entry.scenario_services {
                    let _ = service.apply(&mut runtime.simulation);
                }
            }
            Ok(hashes)
        }

        pub fn run_fixture(
            sim: &mut Simulation,
            replay: &ReplayLog,
            rules: Option<&RuleSet>,
            path_grid: Option<&PathGrid>,
            tick_ms: u32,
        ) -> Vec<Option<u64>> {
            Self::run_fixture_with_overlay_registry(sim, replay, rules, path_grid, None, tick_ms)
        }

        pub fn run_fixture_with_overlay_registry(
            sim: &mut Simulation,
            replay: &ReplayLog,
            rules: Option<&RuleSet>,
            path_grid: Option<&PathGrid>,
            overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
            tick_ms: u32,
        ) -> Vec<Option<u64>> {
            Self::run_fixture_master_frame(
                sim,
                replay,
                rules,
                path_grid,
                overlay_registry,
                tick_ms,
                false,
            )
        }

        pub fn run_fixture_master_frame(
            sim: &mut Simulation,
            replay: &ReplayLog,
            rules: Option<&RuleSet>,
            path_grid: Option<&PathGrid>,
            overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
            tick_ms: u32,
            poll_triggers: bool,
        ) -> Vec<Option<u64>> {
            sim.set_debug_session_context(crate::sim::cheats::DebugSessionContext::Replay);
            assert_eq!(
                sim.session().pixel_conversion_bounds(),
                replay.header.pixel_conversion_bounds,
                "replay pixel conversion bounds differ from the initialized match"
            );
            debug_assert_eq!(
                sim.session().seed(),
                replay.header.seed,
                "replay playback sim must be constructed from header.seed"
            );
            sim.install_fixture_path_grid_for_test(path_grid);
            sim.hash_state_every(std::num::NonZeroU64::MIN);
            let mut network = crate::sim::command_queue::FrameChecksumState::new();
            let mut hashes = Vec::with_capacity(replay.ticks.len());
            for service in &replay.initial_scenario_services {
                let _ = service.apply(sim);
            }
            for (index, entry) in replay.ticks.iter().enumerate() {
                let due_commands = sim.take_due_replay_commands(entry.commands.iter().cloned());
                let mut result = sim
                    .advance_master_frame(
                        &due_commands,
                        rules.unwrap_or(RuleSet::empty_for_test()),
                        overlay_registry,
                        tick_ms,
                        TickLane::Ordinary,
                        poll_triggers,
                        &mut crate::sim::world::FrameEffects::default()
                            .with_network_commands(&mut network),
                    )
                    .expect("fixture frame must complete")
                    .into_tick();
                if sim.pending_network_failure().is_some() {
                    assert_eq!(
                        index + 1,
                        replay.ticks.len(),
                        "diagnostic log continues after a fatal FRAMEINFO mismatch"
                    );
                    result = sim
                        .resume_after_network_failure_for_test(
                            rules.unwrap_or(RuleSet::empty_for_test()),
                            overlay_registry,
                            &mut crate::sim::world::FrameEffects::default()
                                .with_network_commands(&mut network),
                        )
                        .expect("recorded checksum modal tail must complete")
                        .tick;
                }
                let _ = sim.drain_trigger_effects();
                hashes.push(result.state_hash);
                for service in &entry.scenario_services {
                    let _ = service.apply(sim);
                }
            }
            hashes
        }
    }
}
