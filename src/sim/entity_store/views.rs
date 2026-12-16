//! Component reads by live slot and ordered sweeps for the checksum and
//! presentation. The store owns the slices and checks slot generations.

//! ## Dependency rules
//! - Part of `sim/`; depends only on `sim/` component types.
//! - `sim/` NEVER depends on `render/`, `ui/`, `audio/`, `net/`.

use crate::map::entities::EntityCategory;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::{MissionCom, MissionType};
use crate::sim::movement::FacingClass;

use super::components::{HotComponents, HotCore, HotRow};
use super::hot_status::HotStatus;
use super::{EntitySlot, EntityStore};

/// The checksum visits live entities in ascending stable ID order.
#[derive(Clone, Copy)]
pub struct ChecksumColumns<'a> {
    categories: &'a [Option<EntityCategory>],
    core: &'a [HotCore],
    entities: &'a [Option<GameEntity>],
}

impl<'a> ChecksumColumns<'a> {
    /// Entities of `category` paired with their dense `FacingClass` and `Health`
    /// columns, yielded in exact ascending stable-ID order without hashing IDs.
    #[inline]
    pub fn iter_category(
        self,
        category: EntityCategory,
    ) -> impl Iterator<Item = (FacingClass, Health, &'a GameEntity)> {
        self.categories
            .iter()
            .zip(self.core)
            .zip(self.entities)
            .filter(move |&((&stored, _), _)| stored == Some(category))
            .filter_map(|((_, core), entity)| {
                Some((core.body_facing(), core.health(), entity.as_ref()?))
            })
    }

    /// Live entities' dense `Health` in exact ascending stable-ID order,
    /// without dereferencing any cold `GameEntity`.
    #[inline]
    pub fn healths_sorted(self) -> impl Iterator<Item = Health> + 'a {
        self.core
            .iter()
            .zip(self.categories)
            .filter_map(|(core, tag)| tag.is_some().then_some(core.health()))
    }
}

impl EntityStore {
    /// Narrow column view for multiplayer frame checksum folds (slot-indexed,
    /// ascending stable-ID order, zero per-entity ID lookups).
    #[inline]
    pub fn checksum_columns(&self) -> ChecksumColumns<'_> {
        self.check_attached();
        ChecksumColumns {
            categories: self.cols.classes.tags(),
            core: self.cols.hot.core_slice(),
            entities: &self.cols.entities,
        }
    }

    /// Primary hot cohort for `stable_id` in one lookup and one cache line.
    #[inline]
    pub fn core_of(&self, stable_id: u64) -> Option<HotCore> {
        self.read_col_of(stable_id, HotComponents::core)
    }

    /// Primary hot cohort at a live [`EntitySlot`] in one cache line.
    #[inline]
    pub(crate) fn core_at(&self, slot: EntitySlot) -> HotCore {
        self.read_col_at(slot, HotComponents::core)
    }

    /// Borrow the two columns used in a cell entry check. Many occupants
    /// only need their owner and category, so defer loading either column.
    #[inline]
    pub(crate) fn entry_columns_at(&self, slot: EntitySlot) -> (&HotCore, &MissionCom) {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        let index = slot.index();
        (
            &self.cols.hot.core_slice()[index],
            &self.cols.hot.missions_slice()[index],
        )
    }

    /// Packed [`HotStatus`] for `stable_id` without touching its cold record.
    #[inline]
    pub fn status(&self, stable_id: u64) -> Option<HotStatus> {
        self.read_col_of(stable_id, HotComponents::status)
    }

    /// Packed [`HotStatus`] at a live [`EntitySlot`] without hashing `stable_id`.
    #[inline]
    pub(crate) fn status_at(&self, slot: EntitySlot) -> HotStatus {
        self.read_col_at(slot, HotComponents::status)
    }

    /// Dense [`Health`] for `stable_id` without touching its cold record.
    #[inline]
    pub fn health(&self, stable_id: u64) -> Option<Health> {
        self.read_col_of(stable_id, HotComponents::health)
    }

    /// Dense [`Health`] at a live [`EntitySlot`] without hashing `stable_id`.
    #[inline]
    pub(crate) fn health_at(&self, slot: EntitySlot) -> Health {
        self.read_col_at(slot, HotComponents::health)
    }

    /// Whether `stable_id` is stored with positive health (`health > 0`),
    /// without touching its cold record.
    #[inline]
    pub fn is_alive(&self, stable_id: u64) -> bool {
        self.health(stable_id).is_some_and(Health::is_alive)
    }

    /// Dense [`MissionCom`] for `stable_id` without touching its cold record.
    #[inline]
    pub fn mission(&self, stable_id: u64) -> Option<MissionCom> {
        self.read_col_of(stable_id, HotComponents::mission)
    }

    /// Dense [`MissionCom`] at a live [`EntitySlot`] without hashing `stable_id`.
    #[inline]
    pub(crate) fn mission_at(&self, slot: EntitySlot) -> MissionCom {
        self.read_col_at(slot, HotComponents::mission)
    }

    /// Committed known [`MissionType`] for `stable_id` without touching its
    /// cold record.
    #[inline]
    pub fn current_mission(&self, stable_id: u64) -> Option<MissionType> {
        Some(self.mission(stable_id)?.known_current())
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its packed [`HotCore`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_core(&self, stable_id: u64) -> Option<(&GameEntity, HotCore)> {
        let slot = self.slot(stable_id)?;
        let entity = self.cols.entities[slot].as_ref()?;
        Some((entity, self.cols.hot.core(slot)))
    }

    /// One lookup for a member's record, combat state and mission. Team
    /// movement does not need the timers and effects in the other columns.
    #[inline]
    pub fn get_with_core_and_mission(
        &self,
        stable_id: u64,
    ) -> Option<(&GameEntity, &HotCore, &MissionCom)> {
        let slot = self.slot(stable_id)?;
        Some((
            self.cols.entities[slot].as_ref()?,
            &self.cols.hot.core_slice()[slot],
            &self.cols.hot.missions_slice()[slot],
        ))
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its complete [`HotRow`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_hot(&self, stable_id: u64) -> Option<(&GameEntity, HotRow)> {
        let slot = self.slot(stable_id)?;
        let entity = self.cols.entities[slot].as_ref()?;
        Some((entity, self.cols.hot.row(slot)))
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its packed [`HotStatus`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_status(&self, stable_id: u64) -> Option<(&GameEntity, HotStatus)> {
        let slot = self.slot(stable_id)?;
        let entity = self.cols.entities[slot].as_ref()?;
        Some((entity, self.cols.hot.status(slot)))
    }

    #[inline]
    pub fn is_object_alive(&self, stable_id: u64) -> bool {
        self.status(stable_id)
            .is_some_and(HotStatus::is_object_alive)
    }

    #[inline]
    pub fn in_limbo(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::in_limbo)
    }

    #[inline]
    pub fn is_active(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::is_active)
    }

    #[inline]
    pub fn is_warped_out(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::is_warped_out)
    }

    #[inline]
    pub fn on_bridge(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::on_bridge)
    }

    #[inline]
    pub fn in_playfield(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::in_playfield)
    }

    #[inline]
    pub fn is_offline(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::is_offline)
    }

    #[inline]
    pub fn is_live_on_map(&self, stable_id: u64) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let core = self.cols.hot.core(slot);
        core.status().is_live_on_map(core.is_alive())
    }

    #[inline]
    pub fn is_ai_alive(&self, stable_id: u64) -> bool {
        let Some(idx) = self.slot(stable_id) else {
            return false;
        };
        let core = self.cols.hot.core(idx);
        if !core.status().is_active() {
            return false;
        }
        if core.is_alive() {
            return true;
        }
        self.cols.entities[idx]
            .as_ref()
            .is_some_and(|entity| entity.crash.is_crashing())
    }

    /// Mission handler dispatch gate directly from dense hot columns without
    /// loading the cold `GameEntity` record.
    #[inline]
    pub(crate) fn mission_handler_due_at(&self, slot: EntitySlot, now: u32) -> bool {
        self.check_attached();
        debug_assert!(
            self.slot_matches(slot),
            "stale EntitySlot {slot:?} read from EntityStore::mission_handler_due_at"
        );
        let idx = slot.index();
        let core = self.cols.hot.core(idx);
        core.status().is_active()
            && core.is_alive()
            && self.cols.hot.mission(idx).dispatch_timer().due(now)
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn mission_handler_due(&self, stable_id: u64, now: u32) -> bool {
        self.slot_of(stable_id)
            .is_some_and(|slot| self.mission_handler_due_at(slot, now))
    }

    /// Iterate live entities paired with their packed [`HotCore`] in ascending
    /// stable-ID slot order with zero ID hashing.
    #[inline]
    pub fn iter_with_core(
        &self,
    ) -> impl DoubleEndedIterator<Item = (u64, &GameEntity, HotCore)> {
        self.check_attached();
        self.cols
            .slots
            .ids()
            .iter()
            .zip(&self.cols.entities)
            .zip(self.cols.hot.core_slice())
            .filter_map(|((&id, entity), &core)| Some((id, entity.as_ref()?, core)))
    }

    /// Iterate live entities paired with their complete [`HotRow`] in ascending
    /// stable-ID slot order with zero ID hashing.
    #[inline]
    pub fn iter_with_hot(&self) -> impl DoubleEndedIterator<Item = (u64, &GameEntity, HotRow)> {
        self.check_attached();
        self.cols
            .slots
            .ids()
            .iter()
            .enumerate()
            .filter_map(|(slot, &id)| {
                Some((
                    id,
                    self.cols.entities[slot].as_ref()?,
                    self.cols.hot.row(slot),
                ))
            })
    }

    /// Iterate live entities paired with their packed [`HotStatus`] in
    /// ascending stable-ID slot order with zero ID hashing.
    #[inline]
    pub fn iter_with_status(
        &self,
    ) -> impl DoubleEndedIterator<Item = (u64, &GameEntity, HotStatus)> {
        self.check_attached();
        self.cols
            .slots
            .ids()
            .iter()
            .zip(&self.cols.entities)
            .zip(self.cols.hot.core_slice())
            .filter_map(|((&id, entity), core)| Some((id, entity.as_ref()?, core.status())))
    }

    /// Iterate live entity values paired with their packed [`HotStatus`] in
    /// ascending stable-ID slot order.
    #[inline]
    pub fn values_with_status(&self) -> impl Iterator<Item = (&GameEntity, HotStatus)> {
        self.iter_with_status().map(|(_, entity, status)| (entity, status))
    }

    /// Iterate live entities of `category` paired with their packed
    /// [`HotStatus`] in ascending stable-ID slot order.
    #[inline]
    pub fn values_of_category_with_status(
        &self,
        category: EntityCategory,
    ) -> impl Iterator<Item = (&GameEntity, HotStatus)> {
        self.check_attached();
        self.cols
            .classes
            .tags()
            .iter()
            .zip(&self.cols.entities)
            .zip(self.cols.hot.core_slice())
            .filter(move |&((&stored, _), _)| stored == Some(category))
            .filter_map(|((_, entity), core)| Some((entity.as_ref()?, core.status())))
    }
}
