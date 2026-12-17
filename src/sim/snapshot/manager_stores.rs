//! The six manager tables in the snapshot envelope.
//!
//! `#5424` moved Miner, Bomb, Capture, Spawn, Slave and Cloak gameplay records
//! into world-owned stores. The stores stay out of `ObjectSubstrate`'s wire
//! form, so the envelope carries them in one block. A current save writes
//! them from the stores; the old layout wrote the entity caches instead, and
//! [`GameSnapshot`]'s converter moves those caches into this block.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::sim::bomb::Bomb;
use crate::sim::capture_manager::CaptureManagerState;
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::miner::Miner;
use crate::sim::slave_manager::SlaveManager;
use crate::sim::spawn_manager::SpawnManagerState;
use crate::sim::world::Simulation;

/// Borrowed form written by a normal save.
#[derive(Serialize)]
pub struct ManagerStoresRef<'a> {
    miners: &'a BTreeMap<u64, Miner>,
    bombs: &'a BTreeMap<u64, Bomb>,
    capture_managers: &'a BTreeMap<u64, CaptureManagerState>,
    spawn_managers: &'a BTreeMap<u64, SpawnManagerState>,
    slave_managers: &'a BTreeMap<u64, SlaveManager>,
    cloaks: &'a BTreeMap<u64, CloakRuntime>,
}

impl<'a> ManagerStoresRef<'a> {
    pub fn capture(sim: &'a Simulation) -> Self {
        Self {
            miners: sim.substrate.miners.records(),
            bombs: sim.bombs.records(),
            capture_managers: sim.substrate.capture_managers.records(),
            spawn_managers: sim.substrate.spawn_managers.records(),
            slave_managers: sim.substrate.slave_managers.records(),
            cloaks: sim.substrate.cloaks.records(),
        }
    }
}

/// Owned form decoded from a save and installed into the stores.
#[derive(Serialize, Deserialize, Default)]
pub struct ManagerStores {
    #[serde(default)]
    miners: BTreeMap<u64, Miner>,
    #[serde(default)]
    bombs: BTreeMap<u64, Bomb>,
    #[serde(default)]
    capture_managers: BTreeMap<u64, CaptureManagerState>,
    #[serde(default)]
    spawn_managers: BTreeMap<u64, SpawnManagerState>,
    #[serde(default)]
    slave_managers: BTreeMap<u64, SlaveManager>,
    #[serde(default)]
    cloaks: BTreeMap<u64, CloakRuntime>,
}

impl ManagerStores {
    /// Copy the stores into the owned form the converter writes. A normal save
    /// uses [`ManagerStoresRef`] and does not call this.
    pub fn capture(sim: &Simulation) -> Self {
        Self {
            miners: sim.substrate.miners.records().clone(),
            bombs: sim.bombs.records().clone(),
            capture_managers: sim.substrate.capture_managers.records().clone(),
            spawn_managers: sim.substrate.spawn_managers.records().clone(),
            slave_managers: sim.substrate.slave_managers.records().clone(),
            cloaks: sim.substrate.cloaks.records().clone(),
        }
    }

    /// Build the tables from the entity caches an old save carries. Used by
    /// the layout converter before it writes the current block.
    pub fn from_entity_caches(sim: &Simulation) -> Self {
        let mut stores = Self {
            // A live store already owns current bombs; an old layout decoded
            // them off the entity wire slot into the compatibility map.
            bombs: sim.bombs.records().clone(),
            // Live records stay; an old layout's decoded slots add to them.
            miners: sim.substrate.miners.records().clone(),
            slave_managers: sim.substrate.slave_managers.records().clone(),
            spawn_managers: sim.substrate.spawn_managers.records().clone(),
            capture_managers: sim.substrate.capture_managers.records().clone(),
            ..Self::default()
        };
        stores
            .bombs
            .extend(crate::sim::game_entity::take_legacy_bombs());
        stores
            .miners
            .extend(crate::sim::game_entity::take_legacy_miners());
        stores
            .slave_managers
            .extend(crate::sim::game_entity::take_legacy_slave_managers());
        stores
            .spawn_managers
            .extend(crate::sim::game_entity::take_legacy_spawn_managers());
        stores
            .capture_managers
            .extend(crate::sim::game_entity::take_legacy_capture_managers());
        for (id, entity) in sim.substrate.entities.iter_sorted() {
            if let Some(record) = entity.cloak() {
                stores.cloaks.insert(id, *record);
            }
        }
        stores
    }

    /// Normalize both halves of a loaded save before installing a copy.
    /// Reference restoration can install the tables again. Keeping the
    /// combined cargo here prevents it from losing the old infantry load.
    /// Layout conversion uses the raw tables alongside the original entity
    /// bytes and must leave both untouched until the converted save loads.
    pub fn install_decoded(&mut self, sim: &mut Simulation) {
        for (&id, miner) in &mut self.miners {
            miner.adopt_storage(&mut sim.substrate.entities, id);
        }
        self.install(sim);
        Self::mirror_caches(sim);
    }

    /// Install the decoded tables, dropping records whose entity the world
    /// did not admit. Entity caches are mirrored later, once the rest of the
    /// restore has run.
    pub fn install(&self, sim: &mut Simulation) {
        let ids: BTreeSet<u64> = sim.substrate.entities.keys_sorted().into_iter().collect();
        sim.substrate
            .restore_miners(only_entities(self.miners.clone(), &ids));
        sim.substrate
            .capture_managers
            .replace_records(only_entities(self.capture_managers.clone(), &ids));
        sim.substrate
            .spawn_managers
            .replace_records(only_entities(self.spawn_managers.clone(), &ids));
        sim.substrate
            .slave_managers
            .replace_records(only_entities(self.slave_managers.clone(), &ids));
        sim.substrate
            .cloaks
            .replace_records(only_entities(self.cloaks.clone(), &ids));
        sim.bombs
            .replace_records(only_entities(self.bombs.clone(), &ids));
    }

    /// Replace the entity caches with the authoritative table records.
    pub fn mirror_caches(sim: &mut Simulation) {
        sim.substrate.mirror_manager_caches();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn miners(&self) -> &BTreeMap<u64, Miner> {
        &self.miners
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bombs(&self) -> &BTreeMap<u64, Bomb> {
        &self.bombs
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn capture_managers(&self) -> &BTreeMap<u64, CaptureManagerState> {
        &self.capture_managers
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_managers(&self) -> &BTreeMap<u64, SpawnManagerState> {
        &self.spawn_managers
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn slave_managers(&self) -> &BTreeMap<u64, SlaveManager> {
        &self.slave_managers
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cloaks(&self) -> &BTreeMap<u64, CloakRuntime> {
        &self.cloaks
    }
}

fn only_entities<T>(records: BTreeMap<u64, T>, ids: &BTreeSet<u64>) -> BTreeMap<u64, T> {
    records
        .into_iter()
        .filter(|(id, _)| ids.contains(id))
        .collect()
}
