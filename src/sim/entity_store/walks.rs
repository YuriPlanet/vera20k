// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Ordered entity walks. Borrowed walks and paired component reads share
//! the slot directory's live order. Cursors that outlive a borrow use IDs
//! so callbacks can remove actors or compact storage between visits.

use super::{
    EntityCategory, EntitySlot, EntityStore, GameEntity, HotCore, HotMut, HotRow, HotStatus,
    InternedId,
};
use crate::sim::animation_state::Animation;
use crate::sim::combat::Health;
use crate::sim::combat::TarCom;
use crate::sim::combat::rof::RearmTimer;
use crate::sim::movement::FacingClass;

#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    static LIVE_ROW_VISITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
#[inline]
fn note_live_row_visit() {
    LIVE_ROW_VISITS.with(|count| count.set(count.get() + 1));
}

/// A live object of [`EntityStore::live_slot`].
#[derive(Clone, Copy)]
pub struct LiveSlot<'a> {
    store: &'a EntityStore,
    slot: EntitySlot,
}

impl<'a> LiveSlot<'a> {
    /// The object's stable ID, from the dense id column.
    #[inline]
    pub fn id(&self) -> u64 {
        self.store.cols.slots.ids()[self.slot.index()]
    }

    /// The owning house, from the dense owner column.
    #[inline]
    pub fn owner(&self) -> InternedId {
        self.store.owner_at(self.slot)
    }

    /// The object's category, from the dense category column.
    #[inline]
    pub fn category(&self) -> EntityCategory {
        self.store.category_at(self.slot)
    }

    /// The object's packed hot status flags from the dense `statuses` column.
    #[inline]
    pub fn status(&self) -> HotStatus {
        self.store.status_at(self.slot)
    }

    /// The object's record.
    #[inline]
    pub fn entity(&self) -> Option<&'a GameEntity> {
        self.store.get_slot(self.slot)
    }

    /// The object's hot SoA row.
    #[inline]
    pub fn hot(&self) -> HotRow {
        self.store.hot_at(self.slot)
    }

    /// The object's attack target from the dense `attack_targets` column.
    #[inline]
    pub fn attack_target(&self) -> TarCom {
        self.store.attack_target_at(self.slot)
    }

    /// The object's body facing from the dense `body_facings` column.
    #[inline]
    pub fn body_facing(&self) -> FacingClass {
        self.store.body_facing_at(self.slot)
    }

    /// The object's rearm countdown from the dense `rearm_timers` column.
    #[inline]
    pub fn rearm_timer(&self) -> RearmTimer {
        self.store.rearm_timer_at(self.slot)
    }

    /// The object's body-rocking state, once a producer has created it.
    #[inline]
    pub fn rocking(&self) -> Option<&crate::sim::rocking::rocking_state::RockingState> {
        self.store.rocking_at(self.slot)
    }

    /// The object's berserk status and countdown.
    #[inline]
    pub fn berserk(&self) -> crate::sim::combat::BerserkState {
        self.store.berserk_at(self.slot)
    }

    /// The object's raw low-bridge tube state, by value, once a
    /// producer has created it.
    #[inline]
    pub fn low_bridge_tube_state(
        &self,
    ) -> Option<crate::sim::movement::state::LowBridgeTubeMovementState> {
        self.store.low_bridge_tube_state_at(self.slot)
    }

    /// The object's raw Kratos aircraft attitude, by value, once a
    /// producer has created it.
    #[inline]
    pub fn kratos_aircraft_attitude(
        &self,
    ) -> Option<crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude> {
        self.store.kratos_aircraft_attitude_at(self.slot)
    }

    /// The object's rare Ares / Behind-indicator links, the all-`None`
    /// default when unwritten.
    #[inline]
    pub fn rare_links(&self) -> &crate::sim::game_entity_state::RareEntityLinks {
        self.store.rare_links_at(self.slot)
    }

    /// The object's Iron Curtain / Force Shield state, by value, once a
    /// producer has created it.
    #[inline]
    pub fn invulnerability(
        &self,
    ) -> Option<crate::sim::superweapon::invulnerability_state::InvulnerabilityState> {
        self.store.invulnerability_at(self.slot)
    }

    /// The object's effective foot-air state: the stored value, or
    /// `FootAirState::new(stable_id)` when its row is unwritten.
    #[inline]
    pub fn foot_air(&self) -> crate::sim::game_entity::foot_air_state::FootAirState {
        self.store.foot_air_value_at(self.slot)
    }

    /// The object's parasite record.
    #[inline]
    pub fn parasite(&self) -> &crate::sim::combat::parasite_state::FootParasite {
        self.store.parasite_at(self.slot)
    }

    /// The object's production start price (Techno+300).
    #[inline]
    pub fn production_start_price(&self) -> i32 {
        self.store.production_start_price_at(self.slot)
    }

    /// The object's capture manager, once installed.
    #[inline]
    pub fn capture_manager(
        &self,
    ) -> Option<&crate::sim::capture_manager_state::CaptureManagerState> {
        self.store.capture_manager_at(self.slot)
    }
}

impl EntityStore {
    /// One more than the highest slot: [`Self::live_slot`] reads any below it.
    pub fn slot_count(&self) -> usize {
        self.cols.entities.len()
    }

    /// The live object in slot `index`, if any. Its owner and category come
    /// from dense columns, so a scan that skips most objects by owner or
    /// category never loads their records.
    #[inline]
    pub fn live_slot(&self, index: usize) -> Option<LiveSlot<'_>> {
        let (slot, _) = self.live_slot_at(index)?;
        Some(LiveSlot { store: self, slot })
    }

    /// Every live object in slot order ([`Self::live_slot`]), which is
    /// deterministic.
    pub fn live_slots(&self) -> impl Iterator<Item = LiveSlot<'_>> + '_ {
        (0..self.slot_count()).filter_map(|index| self.live_slot(index))
    }

    /// Visit the stored entities whose category `keep` selects, in ascending
    /// stable_id order, without an id list or a lookup by id. `visit` reads
    /// each through [`EntryMut::get`] and borrows it for writing through
    /// [`EntryMut::into_mut`], which is a hand-out as [`Self::get_mut`] makes
    /// one; an entity only read stays out of the touch logs. For walks that
    /// write only the visited entity's own fields.
    pub fn for_each_entry_mut(
        &mut self,
        keep: impl Fn(EntityCategory) -> bool,
        mut visit: impl FnMut(EntryMut<'_>),
    ) {
        self.check_attached();
        for slot in 0..self.cols.entities.len() {
            if self.cols.classes.tags()[slot].is_some_and(&keep) {
                visit(EntryMut { store: self, slot });
            }
        }
    }

    /// A copy of the stored ids in ascending order. Right only where the
    /// walk needs the ids as they stood when it began, in ascending order,
    /// while its visits change the store through the whole world: a visit
    /// that may insert or remove entities below the walk, or callers outside
    /// the simulation. A walk that writes only the visited entity uses
    /// [`Self::for_each_entry_mut`]; a sweep from the highest id down uses
    /// [`Self::descending_ids`]; both copy no ids.
    pub fn keys_sorted(&self) -> Vec<u64> {
        self.check_attached();
        let slots = &self.cols.slots;
        slots.live_indices().map(|i| slots.ids()[i]).collect()
    }

    /// A walk of the stored ids whose category `keep` selects, from the
    /// highest down, that holds no borrow of the store between steps
    /// ([`DescendingIds::next`]): for sweeps whose visits mutate the world,
    /// without a copy of every id.
    pub fn descending_ids(keep: fn(EntityCategory) -> bool) -> DescendingIds {
        DescendingIds { below: None, keep }
    }

    /// The ids of the stored entities `keep` selects, in ascending stable_id
    /// order. `keep` runs on worker threads ([`crate::sim::parallel`]), so it
    /// only reads.
    pub fn par_select(&self, keep: impl Fn(u64, &GameEntity) -> bool + Sync) -> Vec<u64> {
        self.par_filter_map(|id, entity| keep(id, entity).then_some(id))
    }

    /// Refill the records and index in stable ID order. Gather the live
    /// slots once so both columns stay aligned across holes.
    pub fn par_map<'a, R: Send, I: Send>(
        &'a self,
        previous: (Vec<R>, Vec<I>),
        work: impl Fn(u64, &'a GameEntity, &HotRow) -> (R, I) + Sync,
    ) -> (Vec<R>, Vec<I>) {
        self.check_attached();
        let cols = &self.cols;
        let live: Vec<_> = cols.slots.live_indices().collect();
        crate::sim::parallel::map_pairs(&live, previous, |&slot| {
            let entity = cols.entities[slot]
                .as_ref()
                .expect("a live slot has an entity");
            work(entity.stable_id(), entity, &cols.hot.row(slot))
        })
    }

    /// `pick`'s answers for the stored entities it answers, in ascending
    /// stable_id order. `pick` runs on worker threads
    /// ([`crate::sim::parallel`]), so it only reads.
    pub fn par_filter_map<'a, R: Send>(
        &'a self,
        pick: impl Fn(u64, &'a GameEntity) -> Option<R> + Sync,
    ) -> Vec<R> {
        let cols = &self.cols;
        crate::sim::parallel::filter_map_indices(cols.slots.ids().len(), |slot| {
            let entity = cols.entities[slot].as_ref()?;
            pick(cols.slots.ids()[slot], entity)
        })
    }

    fn live_rows(
        &self,
    ) -> impl ExactSizeIterator<Item = (usize, u64, &GameEntity)> + DoubleEndedIterator {
        self.check_attached();
        let cols = &self.cols;
        cols.slots.live_indices().map(|i| {
            let actor = cols.entities[i]
                .as_ref()
                .expect("a live slot has an entity");
            (i, cols.slots.ids()[i], actor)
        })
    }

    /// Stored records in ascending stable ID order.
    pub fn iter_sorted(
        &self,
    ) -> impl DoubleEndedIterator<Item = (u64, &GameEntity)> + ExactSizeIterator {
        self.live_rows().map(|(_, id, entity)| (id, entity))
    }

    /// [`Self::iter_sorted`] from the first id not below `after`, reached
    /// without walking those before it.
    pub fn iter_sorted_from(&self, after: u64) -> impl Iterator<Item = (u64, &GameEntity)> {
        self.check_attached();
        let start = self.cols.slots.ids().partition_point(|&id| id < after);
        self.cols.slots.ids()[start..]
            .iter()
            .zip(&self.cols.entities[start..])
            .filter_map(|(&id, entity)| Some((id, entity.as_ref()?)))
    }

    /// Iterate all entity values in deterministic stable_id order (immutable).
    pub fn values_sorted(&self) -> impl ExactSizeIterator<Item = &GameEntity> {
        self.values()
    }

    /// Iterate all entities in stable_id order (immutable).
    pub fn values(&self) -> impl ExactSizeIterator<Item = &GameEntity> + DoubleEndedIterator {
        self.iter_sorted().map(|(_, entity)| entity)
    }

    /// The entities of `category` in stable_id order, chosen by the category
    /// column without loading the others.
    pub fn values_of_category(
        &self,
        category: EntityCategory,
    ) -> impl DoubleEndedIterator<Item = &GameEntity> {
        self.values_filtered(move |stored| stored == category)
    }

    /// The entities whose category matches `keep`, in stable_id order, chosen
    /// from the dense category column without loading other records.
    pub fn values_filtered(
        &self,
        mut keep: impl FnMut(EntityCategory) -> bool,
    ) -> impl DoubleEndedIterator<Item = &GameEntity> {
        self.check_attached();
        self.cols
            .classes
            .tags()
            .iter()
            .zip(&self.cols.entities)
            .filter(move |&(stored, _)| stored.is_some_and(&mut keep))
            .filter_map(|(_, entity)| entity.as_ref())
    }

    /// The entities `keep` selects by id and owner, in stable_id order,
    /// chosen from the id and owner columns without loading the others.
    /// Debug builds check each owner against its entity (the live-read
    /// check).
    pub fn values_of_owners(
        &self,
        mut keep: impl FnMut(u64, InternedId) -> bool,
    ) -> impl Iterator<Item = &GameEntity> {
        self.check_attached();
        let cols = &self.cols;
        cols.slots.live_indices().filter_map(move |i| {
            let id = cols.slots.ids()[i];
            let owner = cols.owners[i];
            debug_assert!(
                !crate::sim::live_read_check_enabled()
                    || cols.entities[i].as_ref().map(GameEntity::owner) == Some(owner),
                "the owner column disagrees with entity {id}"
            );
            if keep(id, owner) {
                cols.entities[i].as_ref()
            } else {
                None
            }
        })
    }

    /// Iterate all entities mutably in stable_id order.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut GameEntity> {
        self.touched.note_all();
        self.blocker_changes.invalidate_all();
        self.looks.note_all();
        self.wake_all();
        self.cols.entities.iter_mut().filter_map(Option::as_mut)
    }

    /// Iterate live entities paired with their packed [`HotCore`] in ascending
    /// stable-ID slot order with zero ID hashing.
    #[inline]
    pub fn iter_with_core(&self) -> impl DoubleEndedIterator<Item = (u64, &GameEntity, HotCore)> {
        self.live_rows().map(|(slot, id, entity)| {
            #[cfg(any(test, feature = "test-support"))]
            note_live_row_visit();
            (id, entity, self.cols.hot.core(slot))
        })
    }

    /// Iterate live entities paired with their complete [`HotRow`] in ascending
    /// stable-ID slot order with zero ID hashing.
    #[inline]
    pub fn iter_with_hot(&self) -> impl DoubleEndedIterator<Item = (u64, &GameEntity, HotRow)> {
        self.live_rows().map(|(slot, id, entity)| {
            #[cfg(any(test, feature = "test-support"))]
            note_live_row_visit();
            (id, entity, self.cols.hot.row(slot))
        })
    }

    /// Reset the test-only count of live rows yielded by `iter_with_core` and
    /// `iter_with_hot`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reset_live_row_visits_for_test(&self) {
        LIVE_ROW_VISITS.with(|count| count.set(0));
    }

    /// The live rows yielded by `iter_with_core` and `iter_with_hot` since the
    /// last reset (test builds only).
    #[cfg(any(test, feature = "test-support"))]
    pub fn live_row_visits_for_test(&self) -> u64 {
        LIVE_ROW_VISITS.with(std::cell::Cell::get)
    }

    /// Iterate live entities paired with their packed [`HotStatus`] in
    /// ascending stable-ID slot order with zero ID hashing.
    #[inline]
    pub fn iter_with_status(
        &self,
    ) -> impl DoubleEndedIterator<Item = (u64, &GameEntity, HotStatus)> {
        self.live_rows()
            .map(|(slot, id, entity)| (id, entity, self.cols.hot.status(slot)))
    }

    /// Iterate live entity values paired with their packed [`HotStatus`] in
    /// ascending stable-ID slot order.
    #[inline]
    pub fn values_with_status(&self) -> impl Iterator<Item = (&GameEntity, HotStatus)> {
        self.iter_with_status()
            .map(|(_, entity, status)| (entity, status))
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

/// One stored entity of an [`EntityStore::for_each_entry_mut`] walk. It holds
/// the store, so the visit can neither add nor remove an entity: the slot
/// stays filled for as long as the entry lives.
pub struct EntryMut<'a> {
    store: &'a mut EntityStore,
    slot: usize,
}

impl<'a> EntryMut<'a> {
    #[inline]
    pub fn has_animation(&self) -> bool {
        self.store.cols.hot.animation(self.slot).is_some()
    }

    /// The two fields a completed sprite sequence can change together.
    pub fn into_sprite_mut(self) -> (&'a mut Animation, &'a mut FacingClass) {
        let id = self.id();
        self.store.note_hand_out_without_expiry(id, self.slot);
        self.store.cols.rest.wake(self.slot);
        self.store.cols.hot.sprite_mut(self.slot)
    }

    pub fn id(&self) -> u64 {
        self.store.cols.slots.ids()[self.slot]
    }

    /// Read the entity without handing it out.
    pub fn get(&self) -> &GameEntity {
        self.store.cols.entities[self.slot]
            .as_ref()
            .expect("the walk visits filled slots only")
    }

    /// Hand the entity out for writing, as [`EntityStore::get_mut`] does:
    /// noted in the touch logs and woken first.
    pub fn into_mut(self) -> &'a mut GameEntity {
        let id = self.id();
        let store = self.store;
        store.prepare_actor_edit(id, self.slot);
        store.cols.entities[self.slot]
            .as_mut()
            .expect("the walk visits filled slots only")
    }
}

/// A descending walk of an [`EntityStore`]'s stored ids
/// ([`EntityStore::descending_ids`]). Each step looks up the highest stored id
/// below the last one it gave, so between steps the store may change:
///
/// - An entity removed before the walk reaches it is not visited, as a
///   snapshot walk's lookup of it finds nothing.
/// - An entity stored during the walk has a fresh id, above every id the
///   store held ([`crate::sim::world::StableIdCursor::allocate`] counts
///   up and a load refuses a counter behind the highest id), so the walk,
///   which only goes down, never visits it: again as a snapshot taken at
///   the start would not. This holds for allocated ids only; a test that
///   stores hand-picked ids with gaps can be handed an id in a gap.
/// - Compaction moves slots, not ids, and the cursor is an id.
///
/// The walk therefore visits exactly the ids a copy of the stored ids taken
/// at its start would, in the same order, less those removed before their
/// turn.
#[derive(Debug, Clone, Copy)]
pub struct DescendingIds {
    /// The last id given; `None` before the first step.
    below: Option<u64>,
    keep: fn(EntityCategory) -> bool,
}

impl DescendingIds {
    /// The next stored id down whose category the walk keeps.
    pub fn next(&mut self, store: &EntityStore) -> Option<u64> {
        store.check_attached();
        let cols = &store.cols;
        let end = self.below.map_or(cols.slots.ids().len(), |below| {
            cols.slots.ids().partition_point(|&id| id < below)
        });
        let slot = (0..end)
            .rev()
            .find(|&slot| cols.classes.tags()[slot].is_some_and(self.keep))?;
        let id = cols.slots.ids()[slot];
        self.below = Some(id);
        Some(id)
    }
}

impl<'a> EntryMut<'a> {
    /// Read the entry's packed [`HotStatus`] without handing the entity out.
    #[inline]
    pub fn status(&self) -> HotStatus {
        self.store.cols.hot.status(self.slot)
    }

    /// Read the entry's dense [`Health`] without handing the entity out.
    #[inline]
    pub fn health(&self) -> Health {
        self.store.cols.hot.health(self.slot)
    }

    /// Read the entry's capture manager without handing the entity out.
    #[inline]
    pub fn capture_manager(
        &self,
    ) -> Option<&crate::sim::capture_manager_state::CaptureManagerState> {
        self.store.cols.capture_manager[self.slot].as_deref()
    }

    /// Hand out the entry's cold entity alongside its [`HotMut`] view.
    #[inline]
    pub fn into_hot_mut(self) -> (&'a mut GameEntity, HotMut<'a>) {
        let id = self.id();
        let store = self.store;
        store.prepare_actor_edit(id, self.slot);
        let entity = store.cols.entities[self.slot]
            .as_mut()
            .expect("the walk visits filled slots only");
        (entity, store.cols.hot.hot_mut(self.slot))
    }

    /// Hand out the entry's cold entity alongside its capture-manager
    /// row, as one hand-out: a single `prepare_actor_edit` wakes once
    /// and the entity is noted for the pointer-expiry index, as the
    /// old `capture_manager_mut()` / `install_capture_manager()` /
    /// `clear_capture_manager()` did. For snapshot restore, which
    /// writes only the visited entity's own capture manager.
    pub fn into_mut_with_capture_manager(
        self,
    ) -> (
        &'a mut GameEntity,
        &'a mut Option<Box<crate::sim::capture_manager_state::CaptureManagerState>>,
    ) {
        let id = self.id();
        let store = self.store;
        store.prepare_actor_edit(id, self.slot);
        let super::Columns {
            entities,
            capture_manager,
            ..
        } = &mut store.cols;
        let actor = entities[self.slot]
            .as_mut()
            .expect("the walk visits filled slots only");
        let _ = actor.note_names();
        (actor, &mut capture_manager[self.slot])
    }
}
