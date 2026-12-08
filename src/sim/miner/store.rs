//! World-owned entity→[`Miner`] records.
//!
//! More than one harvester type carries one: a War or Chrono Miner and a
//! Slave Miner (`UnitClass` Techno Storage `+0x33C`). This table is the only
//! owner and gameplay writer; the snapshot carries it.

use std::collections::BTreeMap;

use crate::rules::object_type::ObjectType;
use crate::sim::world::ObjectSubstrate;

use super::{Miner, MinerConfig, miner_kind_for_object};

/// Authoritative entity→Miner records.
#[derive(Debug, Clone, Default)]
pub(crate) struct MinerStore {
    records: BTreeMap<u64, Miner>,
}

impl MinerStore {
    pub(crate) fn records(&self) -> &BTreeMap<u64, Miner> {
        &self.records
    }

    pub(crate) fn get(&self, id: u64) -> Option<&Miner> {
        self.records.get(&id)
    }

    fn replace_records(&mut self, records: BTreeMap<u64, Miner>) {
        self.records = records;
    }

    /// Whether any entity carries a harvester record.
    pub(crate) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut Miner> {
        self.records.get_mut(&id)
    }
}

impl crate::sim::world::Simulation {
    /// Client-crate fixtures mutate the owner's record.
    #[cfg(any(test, feature = "test-support"))]
    pub fn update_miner_for_test<T>(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut Miner) -> T,
    ) -> Option<T> {
        self.substrate.update_miner(id, update)
    }
}

impl ObjectSubstrate {
    /// The harvester record for `id`.
    #[cfg(test)]
    pub(crate) fn miner(&self, id: u64) -> Option<&Miner> {
        self.miners.records.get(&id)
    }

    /// Whether `id` carries a harvester record.
    pub(crate) fn has_miner(&self, id: u64) -> bool {
        self.miners.records.contains_key(&id)
    }

    /// Mutate `id`'s authoritative record.
    ///
    /// Returns `None` when the entity carries no Miner. The record is external
    /// state the quiet/steady tests read, so a write wakes the entity.
    pub(crate) fn update_miner<T>(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut Miner) -> T,
    ) -> Option<T> {
        let result = update(self.miners.records.get_mut(&id)?);
        if let Some(active) = self
            .miners
            .records
            .get(&id)
            .map(|miner| miner.unload_active)
        {
            if let Some(entity) = self.entities.get_mut(id) {
                if active {
                    entity.seldom.unload_active.raise();
                } else {
                    entity.seldom.unload_active.lower();
                }
            }
        }
        self.entities.wake(id);
        Some(result)
    }

    /// Install the snapshot's records. A load does not wake anything; it only
    /// puts the Unit+0x6D1 byte back in step with the record.
    pub(crate) fn restore_miners(&mut self, records: BTreeMap<u64, Miner>) {
        self.miners.replace_records(records);
        for (id, miner) in &self.miners.records {
            if let Some(entity) = self.entities.get_mut(*id) {
                if miner.unload_active {
                    entity.seldom.unload_active.raise();
                } else {
                    entity.seldom.unload_active.lower();
                }
            }
        }
    }

    /// Install a record built during construction or restored from a snapshot.
    pub(crate) fn install_miner_record(&mut self, id: u64, miner: Miner) {
        if self.entities.get(id).is_none() {
            return;
        }
        self.entities.wake(id);
        let active = miner.unload_active;
        self.miners.records.insert(id, miner);
        if let Some(entity) = self.entities.get_mut(id) {
            if active {
                entity.seldom.unload_active.raise();
            } else {
                entity.seldom.unload_active.lower();
            }
        }
    }

    /// Ares10043740 changes the live Type without reconstructing Unit storage.
    /// Unit Harvest73E5E0 reads the new Type's Storage (+800); only VERA's
    /// derived role/capacity change, not its existing bales or unload state.
    pub(crate) fn change_miner_type(&mut self, id: u64, object: &ObjectType) {
        let kind = miner_kind_for_object(object);
        if !self.miners.records.contains_key(&id) {
            let Some(kind) = kind else { return };
            let miner = Miner::new(kind, &MinerConfig::default(), object.storage.max(0) as u16);
            self.install_miner_record(id, miner);
            return;
        }
        let Some(miner) = self.miners.records.get_mut(&id) else {
            return;
        };
        miner.rebind_type(kind, object);
        self.entities.wake(id);
    }

    /// Drop the record with its object; nothing else may outlive the entity.
    pub(crate) fn remove_miner(&mut self, id: u64) {
        if self.miners.records.remove(&id).is_some() {
            if let Some(entity) = self.entities.get_mut(id) {
                entity.seldom.unload_active.lower();
            }
            self.entities.wake(id);
        }
    }

    /// The table's size, for the ownership regression tests.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn miner_record_count_for_test(&self) -> usize {
        self.miners.records.len()
    }

    /// Records only reference stored entities.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn assert_miners_consistent_for_test(&self) {
        for (id, miner) in &self.miners.records {
            let Some(entity) = self.entities.get(*id) else {
                panic!("miner table contains a missing entity {id}");
            };
            assert_eq!(
                entity.unload_active(),
                miner.unload_active,
                "Unit+0x6D1 and the Miner record diverge for {id}"
            );
        }
    }
}
