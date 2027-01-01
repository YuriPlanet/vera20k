//! The save envelope always carries the same six ordered tables. Cloak lives
//! in its `EntityStore` column; mind-control records belong to individual
//! entities during play. Gather borrowed rows only at the save boundary.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::sim::bomb::Bomb;
use crate::sim::capture_manager::CaptureManagerState;
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::entity_store::EntityStore;
use crate::sim::miner::Miner;
use crate::sim::slave_manager::SlaveManager;
use crate::sim::spawn_manager::SpawnManagerState;
use crate::sim::world::Simulation;

/// Borrowed form written by a normal save.
#[derive(Serialize)]
pub struct ManagerStoresRef<'a> {
    #[serde(serialize_with = "serialize_rows")]
    miners: Vec<(u64, &'a Miner)>,
    bombs: &'a BTreeMap<u64, Bomb>,
    #[serde(serialize_with = "serialize_rows")]
    capture_managers: Vec<(u64, &'a CaptureManagerState)>,
    #[serde(serialize_with = "serialize_rows")]
    spawn_managers: Vec<(u64, &'a SpawnManagerState)>,
    #[serde(serialize_with = "serialize_rows")]
    slave_managers: Vec<(u64, &'a SlaveManager)>,
    #[serde(serialize_with = "serialize_rows")]
    cloaks: Vec<(u64, &'a CloakRuntime)>,
}

fn serialize_rows<T: Serialize, S: serde::Serializer>(
    rows: &[(u64, &T)],
    writer: S,
) -> Result<S::Ok, S::Error> {
    writer.collect_map(rows.iter().copied())
}

impl<'a> ManagerStoresRef<'a> {
    pub fn capture(sim: &'a Simulation) -> Self {
        let mut capture_managers = Vec::new();
        let mut cloaks = Vec::new();
        for (id, actor) in sim.substrate.entities.iter_sorted() {
            if let Some(manager) = actor.capture_manager() {
                capture_managers.push((id, manager));
            }
            if let Some(cloak) = sim.substrate.entities.cloak(id) {
                cloaks.push((id, cloak));
            }
        }
        Self {
            miners: sim.substrate.miners.records().collect(),
            bombs: sim.bombs.records(),
            capture_managers,
            spawn_managers: sim.substrate.spawn_managers.records().collect(),
            slave_managers: sim.substrate.slave_managers.records().collect(),
            cloaks,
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
        let rows = ManagerStoresRef::capture(sim);
        Self {
            miners: rows
                .miners
                .into_iter()
                .map(|(id, miner)| (id, miner.clone()))
                .collect(),
            bombs: rows.bombs.clone(),
            capture_managers: rows
                .capture_managers
                .into_iter()
                .map(|(id, manager)| (id, manager.clone()))
                .collect(),
            spawn_managers: rows
                .spawn_managers
                .into_iter()
                .map(|(id, manager)| (id, manager.clone()))
                .collect(),
            slave_managers: rows
                .slave_managers
                .into_iter()
                .map(|(id, manager)| (id, manager.clone()))
                .collect(),
            cloaks: rows
                .cloaks
                .into_iter()
                .map(|(id, cloak)| (id, *cloak))
                .collect(),
        }
    }

    /// Build the tables from the entity caches an old save carries. Used by
    /// the layout converter before it writes the current block.
    pub fn from_entity_caches(sim: &Simulation) -> Self {
        let mut stores = Self::capture(sim);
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
    }

    /// Normalize both halves of a loaded save before installing a copy.
    /// Reference restoration can install the tables again. Keeping the
    /// combined cargo here prevents it from losing the old infantry load.
    /// Layout conversion uses the raw tables alongside the original entity
    /// bytes and must leave both untouched until the converted save loads.
    pub fn install_decoded(&mut self, sim: &mut Simulation) {
        for (&id, miner) in &mut self.miners {
            crate::sim::miner::adopt_storage(miner, &mut sim.substrate.entities, id);
        }
        self.install(sim);
        #[cfg(debug_assertions)]
        sim.substrate.debug_assert_spawn_managers();
    }

    /// Restore only admitted owners. Installing a second time must also clear
    /// any stale managers or cloak column entries absent from the incoming
    /// tables.
    pub fn install(&self, sim: &mut Simulation) {
        let world = &mut sim.substrate;
        world.restore_miners(only_entities(&self.miners, &world.entities));
        world
            .spawn_managers
            .replace_records(only_entities(&self.spawn_managers, &world.entities));
        world
            .slave_managers
            .replace_records(only_entities(&self.slave_managers, &world.entities));
        sim.bombs
            .replace_records(only_entities(&self.bombs, &world.entities));
        let ids = world.entities.keys_sorted();
        for id in ids {
            let cloak = self.cloaks.get(&id);
            if world.entities.cloak(id) != cloak {
                match cloak {
                    Some(&cloak) => world.entities.install_cloak_record(id, cloak),
                    None => {
                        let _ = world.entities.remove_cloak(id);
                    }
                }
            }
        }
        world.entities.for_each_entry_mut(
            |_| true,
            |entry| {
                let id = entry.id();
                let manager = self.capture_managers.get(&id);
                if entry.get().capture_manager() == manager {
                    return;
                }
                let actor = entry.into_mut();
                match manager {
                    Some(manager) => actor.install_capture_manager(Box::new(manager.clone())),
                    None => actor.clear_capture_manager(),
                }
            },
        );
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

fn only_entities<T: Clone>(records: &BTreeMap<u64, T>, entities: &EntityStore) -> BTreeMap<u64, T> {
    records
        .iter()
        .filter(|(id, _)| entities.contains(**id))
        .map(|(&id, record)| (id, record.clone()))
        .collect()
}
