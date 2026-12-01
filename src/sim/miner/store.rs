//! World-owned entity→[`Miner`] records.
//!
//! More than one harvester type carries one: a War or Chrono Miner and a
//! Slave Miner (`UnitClass` Techno Storage `+0x33C`). The entity's
//! `GameEntity::miner` box is a derived read/save cache kept in step here; the
//! table is the only gameplay writer, so a load rebuilds it from the saved
//! caches ([`ObjectSubstrate::rebuild_miners`]) exactly as the capture, spawn,
//! slave, bomb and cloak owners do.

use std::collections::BTreeMap;

use crate::rules::object_type::ObjectType;
use crate::sim::world::ObjectSubstrate;

use super::{Miner, MinerConfig, miner_kind_for_object};

/// Authoritative entity→Miner records. The entity's box is a derived
/// read/save cache; this table is the only gameplay writer.
#[derive(Debug, Clone, Default)]
pub(crate) struct MinerStore {
    records: BTreeMap<u64, Miner>,
}

impl MinerStore {
    pub(crate) fn records(&self) -> &BTreeMap<u64, Miner> {
        &self.records
    }

    pub(crate) fn replace_records(&mut self, records: BTreeMap<u64, Miner>) {
        self.records = records;
    }
}

impl crate::sim::world::Simulation {
    /// Client-crate fixtures mutate the owner's record; the entity cache is
    /// left in step by [`ObjectSubstrate::update_miner`].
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
    /// The harvester record for `id`, falling back to the entity's cache so a
    /// fixture that installed the box before storage still reads it.
    #[cfg(test)]
    pub(crate) fn miner(&self, id: u64) -> Option<&Miner> {
        self.miners
            .records
            .get(&id)
            .or_else(|| self.entities.get(id)?.miner())
    }

    /// Whether `id` carries a harvester record.
    pub(crate) fn has_miner(&self, id: u64) -> bool {
        self.miners.records.contains_key(&id)
            || self.entities.get(id).is_some_and(|e| e.miner().is_some())
    }

    /// Mutate `id`'s authoritative record and leave the entity a snapshot copy.
    ///
    /// Returns `None` when the entity carries no Miner. `Miner` owns a bale
    /// vector, so the cache is cloned per mutation; a bale is 8 bytes and the
    /// hold is bounded by `Storage=`, the same cost class the managers pay.
    pub(crate) fn update_miner<T>(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut Miner) -> T,
    ) -> Option<T> {
        if !self.miners.records.contains_key(&id) {
            self.import_miner_cache(id);
        }
        let result = update(self.miners.records.get_mut(&id)?);
        self.mirror_miner_cache(id);
        Some(result)
    }

    /// Install a record built during construction or restored from a snapshot.
    ///
    /// The entity must already be stored; a constructor seeds its box before
    /// [`ObjectSubstrate::import_miner_cache`] adopts it.
    pub(crate) fn install_miner_record(&mut self, id: u64, miner: Miner) {
        if self.entities.get(id).is_none() {
            return;
        }
        self.miners.records.insert(id, miner);
        self.mirror_miner_cache(id);
    }

    /// Ares10043740 changes the live Type without reconstructing Unit storage.
    /// Unit Harvest73E5E0 reads the new Type's Storage (+800); only VERA's
    /// derived role/capacity change, not its existing bales or unload state.
    pub(crate) fn change_miner_type(&mut self, id: u64, object: &ObjectType) {
        if !self.miners.records.contains_key(&id) {
            self.import_miner_cache(id);
        }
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
        self.mirror_miner_cache(id);
    }

    /// Copy the authoritative record into the entity's serialized cache, reusing
    /// the cache's bale vector instead of allocating a new box.
    fn mirror_miner_cache(&mut self, id: u64) {
        let Some(miner) = self.miners.records.get(&id) else {
            return;
        };
        if self.entities.get(id).and_then(|entity| entity.miner()) == Some(miner) {
            return;
        }
        if let Some(entity) = self.entities.get_mut(id) {
            if let Some(cached) = entity.miner_mut() {
                cached.clone_from(miner);
            } else {
                entity.install_miner(Box::new(miner.clone()));
            }
        }
    }

    /// Adopt the box a constructor or fixture wrote before storage.
    pub(crate) fn import_miner_cache(&mut self, id: u64) {
        if let Some(miner) = self
            .entities
            .get(id)
            .and_then(|entity| entity.miner())
            .cloned()
        {
            self.miners.records.insert(id, miner);
        }
    }

    /// A load starts from `Default` and rebuilds every record from the saved
    /// entity caches, the only serialized copy.
    pub(crate) fn rebuild_miners(&mut self) {
        self.miners.records = self
            .entities
            .iter_sorted()
            .filter_map(|(id, entity)| entity.miner().cloned().map(|miner| (id, miner)))
            .collect();
        #[cfg(debug_assertions)]
        self.debug_assert_miners();
    }

    /// Drop the record with its object; nothing else may outlive the entity.
    pub(crate) fn remove_miner(&mut self, id: u64) {
        self.miners.records.remove(&id);
        if let Some(entity) = self.entities.get_mut(id) {
            entity.clear_miner();
        }
    }

    #[cfg(debug_assertions)]
    fn debug_assert_miners(&self) {
        for (id, entity) in self.entities.iter_sorted() {
            debug_assert_eq!(
                entity.miner(),
                self.miners.records.get(&id),
                "miner cache differs from its authoritative record"
            );
        }
        debug_assert_eq!(
            self.miners.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.miner().is_some())
                .count(),
            "miner table contains a missing entity"
        );
    }

    /// The table's size, for the ownership regression tests.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn miner_record_count_for_test(&self) -> usize {
        self.miners.records.len()
    }

    /// Every record agrees with its entity cache, and no record lacks an
    /// entity.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn assert_miners_consistent_for_test(&self) {
        assert_eq!(
            self.miners.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.miner().is_some())
                .count(),
            "miner table contains a missing entity"
        );
        for (id, entity) in self.entities.iter_sorted() {
            assert_eq!(
                entity.miner(),
                self.miners.records.get(&id),
                "miner cache differs from its authoritative record for {id}"
            );
        }
    }
}
