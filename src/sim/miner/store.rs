//! World-owned entity→[`Miner`] records.
//!
//! More than one harvester type carries one: a War or Chrono Miner and a
//! Slave Miner (`UnitClass` Techno Storage `+0x33C`). This table is the only
//! owner and gameplay writer; the snapshot carries it.

use std::collections::BTreeMap;

use crate::rules::object_type::ObjectType;
use crate::sim::side_records::SideRecords;
use crate::sim::world::ObjectSubstrate;

use super::{Miner, MinerConfig, miner_kind_for_object};

/// Authoritative entity→Miner records.
#[derive(Debug, Clone, Default)]
pub struct MinerStore {
    records: SideRecords<Miner>,
}

impl MinerStore {
    pub(crate) fn reconcile_regions(&mut self,entities:&crate::sim::entity_store::EntityStore)->usize {
        self.records.reconcile_regions(|id|entities.regional_owner(id))
    }
    pub(crate) fn regional_summary(&self)->Option<(usize,usize,usize,u64)> {
        self.records.regional_summary()
    }
    pub(crate) fn physical_owner(&self,id:u64)->Option<Option<(u16,u16)>> {
        self.records.physical_owner(id)
    }

    pub(crate) fn records(&self) -> impl ExactSizeIterator<Item = (u64, &Miner)> {
        self.records.iter()
    }

    /// Miner `id`'s record.
    pub fn get(&self, id: u64) -> Option<&Miner> {
        self.records.get(id)
    }

    fn replace_records(&mut self, records: BTreeMap<u64, Miner>) {
        self.records.replace_from_btree(records);
    }

    /// Whether any entity carries a harvester record.
    pub(crate) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut Miner> {
        self.records.get_mut(id)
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

/// A larger hold immediately admits old surplus, just as loading a save does.
pub(crate) fn adopt_storage(
    miner: &mut Miner,
    entities: &mut crate::sim::entity_store::EntityStore,
    id: u64,
) {
    let Some(entity) = entities.get_mut_if(id, |entity| !entity.seldom.slave.cargo().is_empty())
    else {
        return;
    };
    if miner.cargo().is_empty() {
        // A type gaining a miner keeps its whole load, even if its new
        // capacity is smaller. This also covers a save with one load.
        miner.load_cargo(entity.take_slave_cargo());
    } else {
        // Old saves could contain a full reinforcement plus extra cuts.
        // Combining those into an overfull load would never satisfy the
        // exact return condition. Keep any excess for the next deposit.
        let room = usize::from(miner.capacity_bales()).saturating_sub(miner.cargo().len());
        let mut more = Vec::new();
        entity.move_slave_bales_to(&mut more, room);
        miner.top_up(more);
    }
}

impl ObjectSubstrate {
    /// The harvester record for `id`.
    #[cfg(test)]
    pub(crate) fn miner(&self, id: u64) -> Option<&Miner> {
        self.miners.get(id)
    }

    /// Whether `id` carries a harvester record.
    pub(crate) fn has_miner(&self, id: u64) -> bool {
        self.miners.records.contains_key(id)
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
        let owner=self.entities.regional_owner(id);
        let result = update(self.miners.records.get_owned_mut(id,owner)?);
        self.entities.wake(id);
        Some(result)
    }

    /// Install the snapshot's records. A load does not wake anything.
    pub(crate) fn restore_miners(&mut self, records: BTreeMap<u64, Miner>) {
        self.miners.replace_records(records);
    }

    /// Take one load, including any surplus already mined in an old save.
    pub(crate) fn take_storage_bales(&mut self, id: u64) -> Option<Vec<super::CargoBale>> {
        let carried = self.entities.get_mut(id)?.take_slave_cargo();
        let Some(mut load) = self.update_miner(id, Miner::take_cargo) else {
            return Some(carried);
        };
        load.extend(carried);
        Some(load)
    }

    /// Install a record built during construction or restored from a snapshot.
    pub(crate) fn install_miner_record(&mut self, id: u64, miner: Miner) {
        if self.entities.get(id).is_none() {
            return;
        }
        self.entities.wake(id);
        self.miners.records.insert(id, miner);
    }

    /// Ares10043740 changes the live Type without reconstructing Unit storage.
    /// Unit Harvest73E5E0 reads the new Type's Storage (+800); only VERA's
    /// derived role/capacity change, not its existing bales or unload state.
    pub(crate) fn change_miner_type(&mut self, id: u64, object: &ObjectType) {
        let kind = miner_kind_for_object(object);
        if !self.miners.records.contains_key(id) {
            let Some(kind) = kind else { return };
            let mut miner = Miner::new(kind, &MinerConfig::default(), object.storage.max(0) as u16);
            adopt_storage(&mut miner, &mut self.entities, id);
            self.install_miner_record(id, miner);
            return;
        }
        let Some(miner) = self.miners.records.get_owned_mut(id,self.entities.regional_owner(id)) else {
            return;
        };
        miner.rebind_type(kind, object);
        adopt_storage(miner, &mut self.entities, id);
        self.entities.wake(id);
    }

    /// Drop the record with its object; nothing else may outlive the entity.
    pub(crate) fn remove_miner(&mut self, id: u64) {
        if self.miners.records.remove(id).is_some() {
            self.entities.wake(id);
        }
    }

    /// The table's size, for the ownership regression tests.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn miner_record_count_for_test(&self) -> usize {
        self.miners.records().len()
    }

    /// Records only reference stored entities.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn assert_miners_consistent_for_test(&self) {
        for id in self.miners.records.keys() {
            assert!(
                self.entities.get(id).is_some(),
                "miner table contains a missing entity {id}"
            );
        }
    }
}
