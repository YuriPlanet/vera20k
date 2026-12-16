//! The LogicClass active-object vector: the authority on AI visitation order.
//!
//! Owns an insertion-ordered list of stable_ids. Tail-append on reveal,
//! order-preserving compacting remove on conceal, no sort. Membership itself is
//! a flag on each object ([`LogicMembership`] on a Techno); [`LogicVector`]
//! owns only the order. Serializes transparently as its inner `Vec<u64>` so the
//! saved order is restored verbatim.
//!
//! Dependency rules: part of sim/ — depends only on std, serde, the crate's
//! lookup hasher, the live-read check switch and the world's [`ObjectKind`].

use super::substrate::ObjectKind;
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::util::lookup_hash::LookupMap;

/// `ObjectClass+0x98`, IsInLogic: the object is in LogicClass's active vector.
/// The ObjectClass constructor clears it (`0x005F398D`);
/// `LogicClass::RegisterObject @ 0x0055BAA0` sets it after a successful
/// insert and `LogicClass::UnregisterObject @ 0x0055BAE0` clears it. The
/// world's register and unregister steps, the construction boundary and the
/// load rebuild write it ([`Self::mark`]). Not saved: a load rebuilds it from
/// the saved vector order (`Simulation::rebuild_logic_membership`); exact
/// native save/load reconstruction remains unverified.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LogicMembership {
    member: bool,
}

impl LogicMembership {
    /// The object is in the active vector.
    pub const fn is_member(self) -> bool {
        self.member
    }

    /// RegisterObject's set or UnregisterObject's clear.
    pub(in crate::sim::world) fn mark(&mut self, member: bool) {
        self.member = member;
    }

    /// Install a fixture's membership.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, member: bool) {
        self.member = member;
    }
}

/// Insertion-ordered, membership-gated active-object order.
#[derive(Debug, Default, Clone)]
pub struct LogicVector {
    order: Vec<u64>,
    /// VERA-only: where [`Self::remove_first`] finds an id's first slot
    /// without walking the order, and the kind its registration named
    /// ([`Self::kind_of`]). `order` is the source of truth; every writer
    /// below keeps this beside it, and a load or test order rebuilds it
    /// ([`Self::from_order`]). Never saved or hashed.
    slots: SlotIndex,
    /// Deterministic seam for the lifecycle transaction's append-failure test.
    /// Never exists in production builds and is never serialized.
    #[cfg(any(test, feature = "test-support"))]
    fail_next_insert: bool,
}

/// Each slot's append number, and each id's first slot's, so a binary search
/// finds the slot.
#[derive(Debug, Default, Clone)]
struct SlotIndex {
    /// Each slot's append number, beside `order`. An append takes the next
    /// number and a removal keeps the others', so the column ascends.
    appended: Vec<u64>,
    /// VERA-only cached generational [`EntitySlot`] beside `order` (`None` for
    /// non-entities or unresolved entries), kept in lockstep with `order` on
    /// push/remove and refreshed when `EntityStore::slot_layout_version` moves.
    /// Never saved or hashed.
    entity_slots: Vec<Option<EntitySlot>>,
    /// VERA-only cached [`ObjectKind`] / tombstone tag beside `order`, so
    /// refreshes skip probing `EntityStore` for known Bullets/Anims/Waves and
    /// deferred removals mark tombstones out-of-band without reserving any
    /// `u64` sentinel. Never saved/hashed.
    kinds: Vec<SlotKind>,
    /// Last `EntityStore::slot_layout_version` `entity_slots` was synced to.
    synced_layout: u64,
    /// True when any entry may lack a resolved `EntitySlot` (e.g. after load
    /// or `try_push` without a slot).
    has_unresolved_slots: bool,
    /// Each stored id's first slot.
    first: LookupMap<u64, FirstSlot>,
    /// Slots whose id an earlier slot holds. Registration is gated on the
    /// membership flag and a load rejects a repeated id, so only fixtures
    /// make one; the removal of an id with a repeat walks to its next slot.
    repeats: usize,
    /// The next append's number.
    next: u64,
    /// Monotonic count of removals from this vector, allowing callers to skip
    /// membership hash probes when no removal occurred since a snapshot.
    removals: u64,
    /// When true (during `advance_live_object_pass`), `remove_first` marks
    /// `SlotKind::Tombstone` in O(1) instead of shifting all 4 parallel
    /// vectors, and `flush_deferred_removals` compacts them once at pass end.
    deferred_removals: bool,
    /// Number of `SlotKind::Tombstone` entries currently in `order`.
    tombstones: usize,
}

/// Out-of-band per-slot classification parallel to `LogicVector::order`.
/// Keeps tombstones disjoint from all `0..=u64::MAX` ids in a single byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotKind {
    Unknown,
    Live(ObjectKind),
    Tombstone,
}

const _: () = assert!(std::mem::size_of::<SlotKind>() == 1);

/// An id's first slot, and the kind its registration named.
#[derive(Debug, Clone, Copy)]
struct FirstSlot {
    /// The slot's append number.
    number: u64,
    /// The store the id's registration found it in; `None` after a load or
    /// a test order until [`LogicVector::note_kind`].
    kind: Option<ObjectKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicInsertError {
    Capacity,
    #[cfg(any(test, feature = "test-support"))]
    ForcedTestFailure,
}

impl LogicVector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fallible tail-append. The caller sets object-local membership only after
    /// this succeeds; allocation failure must not roll back an already-successful
    /// cell Mark transaction.
    ///
    /// gamemd-derived: active YR's unsorted LogicClass path calls
    /// `LayerClass__Insert @ 0x005519B0` with a zero sort argument, which
    /// appends the new element at the current tail after capacity succeeds.
    /// `kind` is the store that holds `id`, kept for [`Self::kind_of`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn try_push_for_test(&mut self, id: u64, kind: ObjectKind) -> Result<(), LogicInsertError> {
        self.try_push_with_slot(id, kind, None)
    }

    #[cfg(test)]
    pub(crate) fn try_push(&mut self, id: u64, kind: ObjectKind) -> Result<(), LogicInsertError> {
        self.try_push_with_slot(id, kind, None)
    }

    /// Fallible tail-append carrying the entity's current generational slot so
    /// pass walks resolve the entity in O(1) without hashing `id`.
    pub(crate) fn try_push_with_slot(
        &mut self,
        id: u64,
        kind: ObjectKind,
        slot: Option<EntitySlot>,
    ) -> Result<(), LogicInsertError> {
        #[cfg(any(test, feature = "test-support"))]
        if std::mem::take(&mut self.fail_next_insert) {
            return Err(LogicInsertError::ForcedTestFailure);
        }

        let capacity = |_| LogicInsertError::Capacity;
        self.order.try_reserve(1).map_err(capacity)?;
        self.slots.appended.try_reserve(1).map_err(capacity)?;
        self.slots.entity_slots.try_reserve(1).map_err(capacity)?;
        self.slots.kinds.try_reserve(1).map_err(capacity)?;
        self.slots.first.try_reserve(1).map_err(capacity)?;
        self.order.push(id);
        self.slots.append(id, Some(kind), slot);
        Ok(())
    }

    /// Remove the first matching slot and compact later entries left. This
    /// deliberately does not remove duplicates beyond the first match.
    ///
    /// gamemd-derived: active YR `LogicClass__UnregisterObject @ 0x0055BAE0`
    /// removes only the first matching vector slot and preserves later order.
    /// VERA-only: the slot comes from a binary search of the append numbers
    /// instead of a walk; debug builds check it against the walk (the
    /// live-read check).
    pub(crate) fn remove_first(&mut self, id: u64) -> bool {
        let Some(first) = self.slots.first.remove(&id) else {
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled()
                    || !self.iter().any(|live| live == id),
                "the Logic slot index misses {id}, which the order holds"
            );
            return false;
        };
        let index = self
            .slots
            .appended
            .binary_search(&first.number)
            .expect("an id's first slot is stored");
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self
                    .order
                    .iter()
                    .zip(self.slots.kinds.iter())
                    .position(|(&candidate, &kind)| kind != SlotKind::Tombstone && candidate == id)
                    == Some(index),
            "the Logic slot index disagrees with the order for {id}"
        );
        if self.slots.deferred_removals {
            self.slots.entity_slots[index] = None;
            self.slots.kinds[index] = SlotKind::Tombstone;
            self.slots.tombstones += 1;
            self.slots.removals = self.slots.removals.wrapping_add(1);
            if self.slots.repeats > 0
                && let Some(offset) = self.order[index + 1..]
                    .iter()
                    .zip(self.slots.kinds[index + 1..].iter())
                    .position(|(&other, &kind)| kind != SlotKind::Tombstone && other == id)
            {
                self.slots.first.insert(
                    id,
                    FirstSlot {
                        number: self.slots.appended[index + 1 + offset],
                        kind: first.kind,
                    },
                );
                self.slots.repeats -= 1;
            }
            return true;
        }
        self.order.remove(index);
        self.slots.appended.remove(index);
        self.slots.entity_slots.remove(index);
        self.slots.kinds.remove(index);
        self.slots.removals = self.slots.removals.wrapping_add(1);
        if self.slots.repeats > 0
            && let Some(offset) = self.order[index..]
                .iter()
                .zip(self.slots.kinds[index..].iter())
                .position(|(&other, &kind)| kind != SlotKind::Tombstone && other == id)
        {
            self.slots.first.insert(
                id,
                FirstSlot {
                    number: self.slots.appended[index + offset],
                    kind: first.kind,
                },
            );
            self.slots.repeats -= 1;
        }
        true
    }

    /// Whether deferred tombstoned removals are currently active.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub(crate) fn is_deferred_removals(&self) -> bool {
        self.slots.deferred_removals
    }

    /// Enable O(1) tombstoned removals for the duration of an ECS object pass.
    pub(crate) fn begin_deferred_removals(&mut self) {
        self.slots.deferred_removals = true;
    }

    /// Compact any deferred tombstones in one linear pass and restore eager
    /// compaction so `&[u64]` slice readers see a dense vector.
    pub(crate) fn flush_deferred_removals(&mut self) {
        self.slots.deferred_removals = false;
        self.compact_deferred();
    }

    /// Compact any pending tombstones in place without changing the deferred mode.
    fn compact_deferred(&mut self) {
        if self.slots.tombstones == 0 {
            return;
        }
        let mut write = 0usize;
        let len = self.order.len();
        for read in 0..len {
            let kind = self.slots.kinds[read];
            if kind != SlotKind::Tombstone {
                if write != read {
                    self.order[write] = self.order[read];
                    self.slots.appended[write] = self.slots.appended[read];
                    self.slots.entity_slots[write] = self.slots.entity_slots[read];
                    self.slots.kinds[write] = kind;
                }
                write += 1;
            }
        }
        self.order.truncate(write);
        self.slots.appended.truncate(write);
        self.slots.entity_slots.truncate(write);
        self.slots.kinds.truncate(write);
        self.slots.tombstones = 0;
    }

    /// The order verbatim, with its slot index rebuilt.
    fn from_order(order: Vec<u64>) -> Self {
        let mut slots = SlotIndex::default();
        for &id in &order {
            slots.append(id, None, None);
        }
        slots.synced_layout = u64::MAX;
        slots.has_unresolved_slots = !order.is_empty();
        Self {
            order,
            slots,
            #[cfg(any(test, feature = "test-support"))]
            fail_next_insert: false,
        }
    }

    /// Ensure the parallel `entity_slots` column matches `entities`'s current
    /// layout version. O(1) no-op on ticks without compaction or unresolved
    /// entries.
    pub(crate) fn sync_entity_slots(&mut self, entities: &EntityStore) {
        self.compact_deferred();
        let version = entities.slot_layout_version();
        if self.slots.synced_layout == version && !self.slots.has_unresolved_slots {
            return;
        }
        let refresh_all = self.slots.synced_layout != version;
        for ((&id, slot_cell), kind_cell) in self
            .order
            .iter()
            .zip(self.slots.entity_slots.iter_mut())
            .zip(self.slots.kinds.iter_mut())
        {
            if matches!(*kind_cell, SlotKind::Live(k) if k != ObjectKind::Entity) {
                *slot_cell = None;
                continue;
            }
            if !refresh_all && slot_cell.is_some() {
                continue;
            }
            let resolved = entities.slot_of(id);
            *slot_cell = resolved;
            if resolved.is_some() {
                *kind_cell = SlotKind::Live(ObjectKind::Entity);
            }
        }
        self.slots.synced_layout = version;
        self.slots.has_unresolved_slots = false;
    }

    /// Cached generational `EntitySlot`s parallel to [`Self::as_slice`].
    #[inline]
    pub(crate) fn entity_slots(&self) -> &[Option<EntitySlot>] {
        debug_assert_eq!(
            self.slots.tombstones, 0,
            "LogicVector::entity_slots called with unflushed deferred removals"
        );
        &self.slots.entity_slots
    }

    /// The kind `id`'s registration named, if `id` is in the order and that
    /// is known. VERA-only: a hint that spares
    /// [`Simulation::classify_object`](super::Simulation::classify_object)
    /// probing every store; it confirms the hint with that kind's store.
    pub(crate) fn kind_of(&self, id: u64) -> Option<ObjectKind> {
        self.slots.first.get(&id).and_then(|first| first.kind)
    }

    /// Record the kind of `id`, which the order holds since a load or a test
    /// order ([`Self::from_order`] knows no kinds).
    pub(crate) fn note_kind(&mut self, id: u64, kind: ObjectKind) {
        if let Some(first) = self.slots.first.get_mut(&id) {
            first.kind = Some(kind);
            if let Ok(index) = self.slots.appended.binary_search(&first.number) {
                self.slots.kinds[index] = SlotKind::Live(kind);
                if kind != ObjectKind::Entity {
                    self.slots.entity_slots[index] = None;
                }
            }
        }
    }

    /// The order verbatim — no sorted fallback, no filtering.
    pub fn snapshot(&self) -> Vec<u64> {
        if self.slots.tombstones == 0 {
            self.order.clone()
        } else {
            self.iter().collect()
        }
    }

    /// Iterate live ids in Logic order, skipping any deferred tombstones.
    #[inline]
    pub(crate) fn iter(&self) -> impl Iterator<Item = u64> + '_ {
        self.order
            .iter()
            .copied()
            .zip(self.slots.kinds.iter().copied())
            .filter_map(|(id, kind)| (kind != SlotKind::Tombstone).then_some(id))
    }

    /// Whether `id` is currently registered in the Logic vector.
    #[inline]
    pub(crate) fn contains(&self, id: u64) -> bool {
        self.slots.first.contains_key(&id)
    }

    /// Borrow the order for hashing / iteration. Callers must only read a dense
    /// slice outside an active deferred-removal pass.
    pub fn as_slice(&self) -> &[u64] {
        debug_assert_eq!(
            self.slots.tombstones, 0,
            "LogicVector::as_slice called with unflushed deferred removals"
        );
        &self.order
    }

    pub fn len(&self) -> usize {
        self.order.len() - self.slots.tombstones
    }

    /// Append number of `id`'s first currently-stored slot, or `None` if absent.
    /// Used with [`Self::append_watermark`] to distinguish a surviving pre-pass
    /// slot from an id that was removed and re-appended during the same pass.
    #[inline]
    pub(crate) fn first_append_number(&self, id: u64) -> Option<u64> {
        self.slots.first.get(&id).map(|first| first.number)
    }

    /// Map a sparse list of path timer changes back to the dense
    /// pre-movement pages before the first removal in this pass.
    pub(super) fn visit_positions(&self, id: u64, mut visit: impl FnMut(usize)) {
        debug_assert_eq!(self.slots.tombstones, 0);
        let Some(number) = self.first_append_number(id) else {
            return;
        };
        let Ok(first) = self.slots.appended.binary_search(&number) else {
            return;
        };
        debug_assert_eq!(self.order[first], id);
        visit(first);
        if self.slots.repeats != 0 {
            for i in first + 1..self.order.len() {
                if self.order[i] == id {
                    visit(i);
                }
            }
        }
    }

    /// Revalidate a snapshot position without hashing every object after the
    /// first deletion. Tombstones preserve positions during the pass. On a
    /// compacted or repeated entry use the first registration still present.
    #[inline]
    pub(super) fn survives_at(&self, index: usize, id: u64, before: u64) -> bool {
        (self.order.get(index) == Some(&id)
            && self.slots.kinds[index] != SlotKind::Tombstone
            && self.slots.appended[index] < before)
            || self.first_append_number(id).is_some_and(|n| n < before)
    }

    /// During the object pass, removals mark slots without shifting them.
    /// The ID in each original slot stays valid until the final compaction.
    #[inline]
    pub(super) fn turn_at(&self, index: usize, before: u64) -> Option<u64> {
        debug_assert!(self.slots.deferred_removals && self.slots.appended[index] < before);
        let id = self.order[index];
        self.survives_at(index, id, before).then_some(id)
    }

    #[inline]
    pub(super) fn prefetch(&self, index: usize) -> (Option<EntitySlot>, u64) {
        (self.slots.entity_slots[index], self.order[index])
    }

    /// Only a live registration can direct a phase. An unresolved slot falls
    /// back to the stores, just as it does immediately after loading.
    #[inline]
    pub(super) fn kind_at(&self, index: usize, id: u64) -> Option<ObjectKind> {
        if self.order.get(index) == Some(&id)
            && let SlotKind::Live(kind) = self.slots.kinds[index]
        {
            return Some(kind);
        }
        self.kind_of(id)
    }

    /// Monotonic removal counter for skipping membership probes when no
    /// object was removed since a snapshot of [`Self::as_slice`].
    #[inline]
    pub(crate) fn removals(&self) -> u64 {
        self.slots.removals
    }

    /// Monotonic watermark of the next append slot number (`SlotIndex::next`).
    /// Passing it to [`Self::next_appended_entry_at`] walks objects appended after
    /// this point in exact append order, even as earlier slots are removed.
    #[inline]
    pub(crate) fn append_watermark(&self) -> u64 {
        self.slots.next
    }

    /// Next surviving id whose append number is at least `*mark`.
    #[cfg(test)]
    pub(crate) fn next_appended_since(&self, mark: &mut u64) -> Option<u64> {
        self.next_appended_at(mark, &mut 0)
    }

    /// A removal may compact slots between visits. The cursor is still the
    /// lower bound exactly when its two neighbors bracket the watermark.
    #[cfg(test)]
    pub(super) fn next_appended_at(&self, mark: &mut u64, cursor: &mut usize) -> Option<u64> {
        self.next_appended_entry_at(mark, cursor).map(|(id, _)| id)
    }

    /// Next surviving `(id, append_number)` whose append number is at least `*mark`.
    pub(super) fn next_appended_entry_at(
        &self,
        mark: &mut u64,
        cursor: &mut usize,
    ) -> Option<(u64, u64)> {
        let numbers = &self.slots.appended;
        let mut index = *cursor;
        if index > numbers.len()
            || (index != 0 && numbers[index - 1] >= *mark)
            || (index < numbers.len() && numbers[index] < *mark)
        {
            index = numbers.partition_point(|&num| num < *mark);
        }
        while let Some(&num) = self.slots.appended.get(index) {
            *mark = num.wrapping_add(1);
            *cursor = index + 1;
            if self.slots.kinds[index] != SlotKind::Tombstone {
                return Some((self.order[index], num));
            }
            index += 1;
        }
        None
    }

    /// Collect live slots appended at or after `since_mark` that hold a
    /// projectile into `bullet_ids`, and record their strictly-ascending append
    /// numbers in `appended_numbers` so the tail pass can skip them.
    pub(super) fn collect_appended_projectiles(
        &self,
        since_mark: u64,
        start_cursor: usize,
        mut is_projectile: impl FnMut(u64) -> bool,
        bullet_ids: &mut Vec<u64>,
        appended_numbers: &mut Vec<u64>,
    ) {
        let numbers = &self.slots.appended;
        let mut index = start_cursor;
        if index > numbers.len()
            || (index != 0 && numbers[index - 1] >= since_mark)
            || (index < numbers.len() && numbers[index] < since_mark)
        {
            index = numbers.partition_point(|&num| num < since_mark);
        }
        while index < self.order.len() {
            let id = self.order[index];
            let is_bullet = match self.slots.kinds[index] {
                SlotKind::Live(ObjectKind::Projectile) => true,
                SlotKind::Unknown => is_projectile(id),
                SlotKind::Tombstone | SlotKind::Live(_) => false,
            };
            if is_bullet {
                bullet_ids.push(id);
                appended_numbers.push(numbers[index]);
            }
            index += 1;
        }
    }

    /// Test-only: force a specific order (e.g. opposite stable-id order).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_order_for_test(&mut self, order: Vec<u64>) {
        let fail_next_insert = self.fail_next_insert;
        *self = Self::from_order(order);
        self.fail_next_insert = fail_next_insert;
    }

    /// Test-only: make exactly the next append fail before reserving or mutating.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn force_next_insert_failure_for_test(&mut self) {
        self.fail_next_insert = true;
    }
}

impl serde::Serialize for LogicVector {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.slots.tombstones == 0 {
            self.order.serialize(serializer)
        } else {
            use serde::ser::SerializeSeq;
            let mut seq = serializer.serialize_seq(Some(self.len()))?;
            for id in self.iter() {
                seq.serialize_element(&id)?;
            }
            seq.end()
        }
    }
}

impl<'de> serde::Deserialize<'de> for LogicVector {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_order(Vec::<u64>::deserialize(deserializer)?))
    }
}

impl SlotIndex {
    /// Number a slot appended for `id`.
    fn append(&mut self, id: u64, kind: Option<ObjectKind>, entity_slot: Option<EntitySlot>) {
        self.appended.push(self.next);
        self.entity_slots.push(entity_slot);
        self.kinds.push(match kind {
            Some(kind) => SlotKind::Live(kind),
            None => SlotKind::Unknown,
        });
        if entity_slot.is_none() && matches!(kind, None | Some(ObjectKind::Entity)) {
            self.has_unresolved_slots = true;
        }
        match self.first.entry(id) {
            std::collections::hash_map::Entry::Vacant(first) => {
                first.insert(FirstSlot {
                    number: self.next,
                    kind,
                });
            }
            std::collections::hash_map::Entry::Occupied(_) => self.repeats += 1,
        }
        self.next += 1;
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;

    /// An id's kind lasts while the id is in the order, moves to its repeat,
    /// and is unknown after a load until noted.
    #[test]
    fn the_kind_follows_the_id_through_removal_and_load() {
        let mut v = LogicVector::new();
        v.try_push(1, ObjectKind::Projectile).unwrap();
        v.try_push(2, ObjectKind::Anim).unwrap();
        assert_eq!(v.kind_of(1), Some(ObjectKind::Projectile));
        assert!(v.remove_first(1));
        assert_eq!(v.kind_of(1), None);
        assert_eq!(v.kind_of(2), Some(ObjectKind::Anim));

        let mut loaded: LogicVector = serde_json::from_str("[7, 7]").unwrap();
        assert_eq!(loaded.kind_of(7), None);
        loaded.note_kind(7, ObjectKind::Wave);
        assert!(loaded.remove_first(7));
        assert_eq!(loaded.kind_of(7), Some(ObjectKind::Wave));
    }

    #[test]
    fn snapshot_and_append_cursor_handle_replacement_compaction_and_repeats() {
        let mut v = LogicVector::new();
        for id in [1, 2, 3, 3, 4] {
            v.try_push(id, ObjectKind::Entity).unwrap();
        }
        let start = v.append_watermark();
        let mut mark = start;
        let mut cursor = v.len();
        v.begin_deferred_removals();
        assert!(v.remove_first(2));
        assert!(v.remove_first(3));
        v.try_push(2, ObjectKind::Projectile).unwrap();
        v.try_push(5, ObjectKind::Anim).unwrap();
        v.try_push(6, ObjectKind::Wave).unwrap();
        assert_eq!(v.turn_at(2, start), Some(3));
        assert_eq!(v.turn_at(1, start), None);
        assert_eq!(v.turn_at(4, start), Some(4));
        assert_eq!(v.next_appended_at(&mut mark, &mut cursor), Some(2));
        assert!(v.remove_first(5));
        v.compact_deferred();
        assert!(v.survives_at(4, 4, start));
        assert!(!v.survives_at(1, 2, start));
        assert_eq!(v.kind_at(4, 4), Some(ObjectKind::Entity));
        assert_eq!(v.next_appended_at(&mut mark, &mut cursor), Some(6));
        assert_eq!(v.next_appended_at(&mut mark, &mut cursor), None);
        v.try_push(7, ObjectKind::Anim).unwrap();
        assert_eq!(v.next_appended_at(&mut mark, &mut cursor), Some(7));
        v.flush_deferred_removals();
    }

    #[test]
    fn unregister_removes_only_first_matching_slot() {
        let mut v = LogicVector::new();
        v.set_order_for_test(vec![10, 20, 20, 30]);
        assert!(v.remove_first(20));
        assert_eq!(v.snapshot(), vec![10, 20, 30]);
    }

    /// The slot index finds each id's first slot after re-registration at the
    /// tail, removals ahead of it, a load and a repeated id.
    #[test]
    fn remove_first_finds_the_first_slot_through_appends_removals_and_loads() {
        let mut v = LogicVector::new();
        for id in 1..=5 {
            v.try_push(id, ObjectKind::Entity).unwrap();
        }
        assert!(v.remove_first(3));
        v.try_push(3, ObjectKind::Entity).unwrap();
        assert!(v.remove_first(1));
        assert!(!v.remove_first(1));
        assert!(v.remove_first(4));
        assert_eq!(v.snapshot(), [2, 5, 3]);

        let mut loaded: LogicVector = serde_json::from_str("[7, 2, 7, 3, 7]").unwrap();
        assert!(loaded.remove_first(7));
        assert!(loaded.remove_first(3));
        assert!(loaded.remove_first(7));
        assert_eq!(loaded.snapshot(), [2, 7]);
        loaded.try_push(7, ObjectKind::Entity).unwrap();
        assert!(loaded.remove_first(7));
        assert_eq!(loaded.snapshot(), [2, 7]);
    }

    #[test]
    fn path_receipts_find_live_and_repeated_positions_across_a_removal() {
        let mut live: LogicVector = serde_json::from_str("[7, 2, 7, 3, 7]").unwrap();
        assert!(live.remove_first(2));
        let mut slots = Vec::new();
        live.visit_positions(7, |index| slots.push(index));
        live.visit_positions(2, |index| slots.push(index));
        live.visit_positions(3, |index| slots.push(index));
        assert_eq!(slots, [0, 1, 3, 2]);
    }

    #[test]
    fn entity_slots_stay_in_lockstep_across_push_remove_load_and_compaction() {
        let mut store = EntityStore::new();
        let mut v = LogicVector::new();
        for id in 1..=100u64 {
            let entity = crate::sim::game_entity::GameEntity::test_default(
                id,
                "MTNK",
                "Americans",
                10,
                10,
            );
            store.insert(entity);
            let slot = store.slot_of(id);
            v.try_push_with_slot(id, ObjectKind::Entity, slot).unwrap();
        }
        v.try_push_with_slot(999, ObjectKind::Projectile, None)
            .unwrap();
        v.sync_entity_slots(&store);
        assert_eq!(v.entity_slots().len(), v.len());
        assert_eq!(v.entity_slots()[0], store.slot_of(1));
        assert_eq!(v.entity_slots()[100], None);

        // Remove 65 entities to trigger EntityStore compaction and verify
        // sync_entity_slots refreshes shifted generational slots.
        let version_before = store.slot_layout_version();
        for id in 1..=65u64 {
            assert!(v.remove_first(id));
            assert!(store.remove(id).is_some());
        }
        assert_ne!(store.slot_layout_version(), version_before);
        v.sync_entity_slots(&store);
        for (&id, &slot) in v.as_slice().iter().zip(v.entity_slots().iter()) {
            assert_eq!(slot, store.slot_of(id), "slot mismatch for id {id}");
        }

        // Loaded vector resolves slots on first sync.
        let mut loaded: LogicVector = serde_json::from_str("[66, 999, 100]").unwrap();
        loaded.sync_entity_slots(&store);
        assert_eq!(loaded.entity_slots()[0], store.slot_of(66));
        assert_eq!(loaded.entity_slots()[1], None);
        assert_eq!(loaded.entity_slots()[2], store.slot_of(100));
    }

    #[test]
    fn deferred_removals_preserve_order_repeats_appends_and_flush_cleanly() {
        let mut v = LogicVector::new();
        for id in [10, 20, 30, 20, 40] {
            v.try_push(id, ObjectKind::Entity).unwrap();
        }
        let mut mark = v.append_watermark();
        v.begin_deferred_removals();
        assert!(v.remove_first(20));
        assert!(v.remove_first(40));
        v.try_push(50, ObjectKind::Anim).unwrap();
        v.try_push(60, ObjectKind::Anim).unwrap();
        assert!(v.remove_first(50));
        assert_eq!(v.len(), 4);
        assert_eq!(v.iter().collect::<Vec<_>>(), vec![10, 30, 20, 60]);
        assert_eq!(v.snapshot(), vec![10, 30, 20, 60]);
        assert_eq!(v.next_appended_since(&mut mark), Some(60));
        assert_eq!(v.next_appended_since(&mut mark), None);
        assert!(v.remove_first(20));
        assert!(!v.contains(20));
        assert_eq!(v.len(), 3);
        let json = serde_json::to_string(&v).unwrap();
        assert_eq!(json, "[10,30,60]");
        v.flush_deferred_removals();
        assert_eq!(v.as_slice(), &[10, 30, 60]);
        assert_eq!(v.entity_slots().len(), 3);
    }

    #[test]
    fn deferred_tombstones_do_not_collide_with_u64_max() {
        // Removing an absent u64::MAX while deferred tombstones are pending
        // must not trip the slot-index check.
        let mut v = LogicVector::new();
        v.try_push(1, ObjectKind::Entity).unwrap();
        v.try_push(2, ObjectKind::Entity).unwrap();
        v.begin_deferred_removals();
        assert!(v.remove_first(1));
        assert!(!v.remove_first(u64::MAX));

        // Storing u64::MAX directly must remain visible to iter/snapshot/serde,
        // survive compaction of other tombstones, and remove cleanly.
        v.try_push(u64::MAX, ObjectKind::Entity).unwrap();
        assert_eq!(v.iter().collect::<Vec<_>>(), vec![2, u64::MAX]);
        assert_eq!(v.snapshot(), vec![2, u64::MAX]);
        v.flush_deferred_removals();
        assert_eq!(v.as_slice(), &[2, u64::MAX]);
        assert_eq!(v.iter().collect::<Vec<_>>(), vec![2, u64::MAX]);

        v.begin_deferred_removals();
        assert!(v.remove_first(u64::MAX));
        assert!(!v.contains(u64::MAX));
        assert_eq!(v.iter().collect::<Vec<_>>(), vec![2]);
        v.flush_deferred_removals();
        assert_eq!(v.as_slice(), &[2]);

        // Deserializing a malformed snapshot containing u64::MAX preserves it
        // in `iter()` so restore validation catches invalid ids.
        let loaded: LogicVector =
            serde_json::from_str(&format!("[{}, {}]", u64::MAX, u64::MAX)).unwrap();
        assert_eq!(loaded.iter().collect::<Vec<_>>(), vec![u64::MAX, u64::MAX]);
    }
}
