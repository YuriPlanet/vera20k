//! Snapshot fixtures for unit tests in `vera20k-sim`.
//!
//! Compiled strictly under `#[cfg(test)]` inside `vera20k-sim` (never in
//! `--lib`, `test-support`, `wasm`, or `android`). Full `GameSnapshot`
//! envelopes, layout tracing, and migration live above
//! `vera20k-sim` in `vera20k-sim-snapshot`.

use serde::{Deserialize, Serialize};

use crate::rules::ruleset::RuleSet;
use crate::sim::pathfinding::zone_hierarchy::{ZONE_PRECHECK_LEVELS, ZoneLevelGraph};
use crate::sim::snapshot_restore::{
    AdmittedSnapshotCheckError, ManagerStores, ManagerStoresRef, SnapshotContinuation,
};
use crate::sim::world::Simulation;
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
