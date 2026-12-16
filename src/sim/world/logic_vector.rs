//! Active objects take turns in registration order. Only the ordered IDs
//! are saved. Append numbers survive removals and distinguish a returning
//! object from the registration it replaced during a turn.

use super::substrate::ObjectKind;
use crate::util::lookup_hash::LookupMap;
use vera20k_sim_storage::sim::slots::EntitySlot;

/// Registration commits this object-local flag after insertion succeeds.
/// Loading reconstructs it from the saved turn order. It is independent of
/// placement, life and deletion state.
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
    /// The other three columns follow the same positions, including any
    /// tombstones until the current pass finishes.
    appended: Vec<u64>,
    entity_slots: Vec<Option<EntitySlot>>,
    kinds: Vec<SlotKind>,
    /// A physical position can move, so index the first surviving append
    /// number. Its kind and entity hint live only in the columns above.
    first: LookupMap<u64, u64>,
    /// None means an entity slot needs resolving, including after load.
    synced_layout: Option<u64>,
    next: u64,
    deferred_removals: bool,
    tombstones: usize,
    #[cfg(any(test, feature = "test-support"))]
    fail_next_insert: bool,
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

    #[cfg(any(test, feature = "test-support"))]
    pub fn try_push_for_test(&mut self, id: u64, kind: ObjectKind) -> Result<(), LogicInsertError> {
        self.try_push_with_slot(id, kind, None)
    }

    #[cfg(test)]
    pub(crate) fn try_push(&mut self, id: u64, kind: ObjectKind) -> Result<(), LogicInsertError> {
        self.try_push_with_slot(id, kind, None)
    }

    /// Reserve every column before changing the order. The caller commits
    /// object-local membership only after this succeeds.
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
        self.appended.try_reserve(1).map_err(capacity)?;
        self.entity_slots.try_reserve(1).map_err(capacity)?;
        self.kinds.try_reserve(1).map_err(capacity)?;
        self.first.try_reserve(1).map_err(capacity)?;
        self.order.push(id);
        self.record(id, SlotKind::Live(kind), slot);
        Ok(())
    }

    fn record(&mut self, id: u64, kind: SlotKind, slot: Option<EntitySlot>) {
        if slot.is_none() && matches!(kind, SlotKind::Unknown | SlotKind::Live(ObjectKind::Entity))
        {
            self.synced_layout = None;
        }
        self.first.entry(id).or_insert(self.next);
        self.appended.push(self.next);
        debug_assert!(slot.is_none() || kind == SlotKind::Live(ObjectKind::Entity));
        self.entity_slots.push(slot);
        self.kinds.push(kind);
        self.next += 1;
    }

    fn position(&self, number: u64) -> usize {
        self.appended
            .binary_search(&number)
            .expect("a registered ID has a position")
    }

    fn first_position(&self, id: u64) -> Option<usize> {
        self.first_append_number(id)
            .map(|number| self.position(number))
    }

    /// Erase just the first occurrence. Normal registrations are unique.
    /// A repeated ID in a fixture takes over the first position on removal.
    pub(crate) fn remove_first(&mut self, id: u64) -> bool {
        let repeated = self.len() > self.first.len();
        let index = self.first.remove(&id).map(|n| self.position(n));
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || self
                    .order
                    .iter()
                    .zip(&self.kinds)
                    .position(|(&other, &kind)| kind != SlotKind::Tombstone && other == id)
                    == index,
            "turn order index disagrees with the order for {id}"
        );
        let Some(index) = index else {
            return false;
        };
        if repeated
            && let Some(next) = (index + 1..self.order.len())
                .find(|&i| self.order[i] == id && self.kinds[i] != SlotKind::Tombstone)
        {
            self.first.insert(id, self.appended[next]);
            // A loaded duplicate may still be waiting for classification.
            if self.kinds[next] == SlotKind::Unknown {
                self.kinds[next] = self.kinds[index];
            }
        }
        if self.deferred_removals {
            self.entity_slots[index] = None;
            self.kinds[index] = SlotKind::Tombstone;
            self.tombstones += 1;
        } else {
            self.order.remove(index);
            self.appended.remove(index);
            self.entity_slots.remove(index);
            self.kinds.remove(index);
        }
        true
    }

    /// Whether deferred tombstoned removals are currently active.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub(crate) fn is_deferred_removals(&self) -> bool {
        self.deferred_removals
    }

    /// Keep snapshot positions stable throughout the object pass.
    pub(crate) fn begin_deferred_removals(&mut self) {
        self.deferred_removals = true;
    }

    /// Compact any deferred tombstones in one linear pass and restore eager
    /// compaction so `&[u64]` slice readers see a dense vector.
    pub(crate) fn flush_deferred_removals(&mut self) {
        self.deferred_removals = false;
        self.compact_deferred();
    }

    /// Compact any pending tombstones in place without changing the deferred mode.
    fn compact_deferred(&mut self) {
        if self.tombstones == 0 {
            return;
        }
        let mut write = 0usize;
        let len = self.order.len();
        for read in 0..len {
            let kind = self.kinds[read];
            if kind != SlotKind::Tombstone {
                if write != read {
                    self.order[write] = self.order[read];
                    self.appended[write] = self.appended[read];
                    self.entity_slots[write] = self.entity_slots[read];
                    self.kinds[write] = kind;
                }
                write += 1;
            }
        }
        self.order.truncate(write);
        self.appended.truncate(write);
        self.entity_slots.truncate(write);
        self.kinds.truncate(write);
        self.tombstones = 0;
    }

    /// The order verbatim, with its slot index rebuilt.
    fn from_order(order: Vec<u64>) -> Self {
        let n = order.len();
        let mut turns = Self {
            order,
            appended: Vec::with_capacity(n),
            entity_slots: Vec::with_capacity(n),
            kinds: Vec::with_capacity(n),
            first: LookupMap::with_capacity_and_hasher(n, Default::default()),
            ..Self::default()
        };
        for i in 0..n {
            turns.record(turns.order[i], SlotKind::Unknown, None);
        }
        turns
    }

    /// Ensure the parallel `entity_slots` column matches `entities`'s current
    /// layout version. O(1) no-op on ticks without compaction or unresolved
    /// entries.
    pub(crate) fn sync_entity_slots(
        &mut self,
        layout: u64,
        resolve: impl Fn(u64) -> Option<EntitySlot>,
    ) {
        self.compact_deferred();
        if self.synced_layout == Some(layout) {
            return;
        }
        for ((&id, slot), kind) in self
            .order
            .iter()
            .zip(&mut self.entity_slots)
            .zip(&mut self.kinds)
        {
            if matches!(*kind, SlotKind::Live(k) if k != ObjectKind::Entity) {
                continue;
            }
            *slot = resolve(id);
            if slot.is_some() {
                *kind = SlotKind::Live(ObjectKind::Entity);
            }
        }
        self.synced_layout = Some(layout);
    }

    /// Cached generational `EntitySlot`s parallel to [`Self::as_slice`].
    #[inline]
    pub(crate) fn entity_slots(&self) -> &[Option<EntitySlot>] {
        debug_assert_eq!(
            self.tombstones, 0,
            "LogicVector::entity_slots called with unflushed deferred removals"
        );
        &self.entity_slots
    }

    /// The kind `id`'s registration named, if `id` is in the order and that
    /// is known. VERA-only: a hint that spares
    /// [`Simulation::classify_object`](super::Simulation::classify_object)
    /// probing every store; it confirms the hint with that kind's store.
    pub(crate) fn kind_of(&self, id: u64) -> Option<ObjectKind> {
        match self.kinds[self.first_position(id)?] {
            SlotKind::Live(kind) => Some(kind),
            _ => None,
        }
    }

    /// Record the kind of `id`, which the order holds since a load or a test
    /// order ([`Self::from_order`] knows no kinds).
    pub(crate) fn note_kind(&mut self, id: u64, kind: ObjectKind) {
        if let Some(i) = self.first_position(id) {
            self.kinds[i] = SlotKind::Live(kind);
            if kind != ObjectKind::Entity {
                self.entity_slots[i] = None;
            }
        }
    }

    /// The order verbatim — no sorted fallback, no filtering.
    pub fn snapshot(&self) -> Vec<u64> {
        if self.tombstones == 0 {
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
            .zip(self.kinds.iter().copied())
            .filter_map(|(id, kind)| (kind != SlotKind::Tombstone).then_some(id))
    }

    /// Whether `id` is currently registered in the Logic vector.
    #[inline]
    pub(crate) fn contains(&self, id: u64) -> bool {
        self.first.contains_key(&id)
    }

    /// Borrow the order for hashing / iteration. Callers must only read a dense
    /// slice outside an active deferred-removal pass.
    pub fn as_slice(&self) -> &[u64] {
        debug_assert_eq!(
            self.tombstones, 0,
            "LogicVector::as_slice called with unflushed deferred removals"
        );
        &self.order
    }

    pub fn len(&self) -> usize {
        self.order.len() - self.tombstones
    }

    /// Append number of `id`'s first currently-stored slot, or `None` if absent.
    /// Used with [`Self::append_watermark`] to distinguish a surviving pre-pass
    /// slot from an id that was removed and re-appended during the same pass.
    #[inline]
    pub(crate) fn first_append_number(&self, id: u64) -> Option<u64> {
        self.first.get(&id).copied()
    }

    /// Map a sparse list of path timer changes back to the dense
    /// pre-movement pages before the first removal in this pass.
    pub(super) fn visit_positions(&self, id: u64, mut visit: impl FnMut(usize)) {
        debug_assert_eq!(self.tombstones, 0);
        let Some(first) = self.first_position(id) else {
            return;
        };
        debug_assert_eq!(self.order[first], id);
        visit(first);
        if self.len() > self.first.len() {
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
            && self.kinds[index] != SlotKind::Tombstone
            && self.appended[index] < before)
            || self.first_append_number(id).is_some_and(|n| n < before)
    }

    /// During the object pass, removals mark slots without shifting them.
    /// The ID in each original slot stays valid until the final compaction.
    #[inline]
    pub(super) fn turn_at(&self, index: usize, before: u64) -> Option<u64> {
        debug_assert!(self.deferred_removals && self.appended[index] < before);
        let id = self.order[index];
        self.survives_at(index, id, before).then_some(id)
    }

    #[inline]
    pub(super) fn prefetch(&self, index: usize) -> (Option<EntitySlot>, u64) {
        (self.entity_slots[index], self.order[index])
    }

    /// Only a live registration can direct a phase. An unresolved slot falls
    /// back to the stores, just as it does immediately after loading.
    #[inline]
    pub(super) fn kind_at(&self, index: usize, id: u64) -> Option<ObjectKind> {
        if self.order.get(index) == Some(&id)
            && let SlotKind::Live(kind) = self.kinds[index]
        {
            return Some(kind);
        }
        self.kind_of(id)
    }

    /// Monotonic removal counter for skipping membership probes when no
    /// object was removed since a snapshot of [`Self::as_slice`].
    #[inline]
    pub(crate) fn removals(&self) -> u64 {
        // Every append either still has a live position or has been removed.
        self.next - self.len() as u64
    }

    /// Monotonic watermark of the next append slot number.
    /// Passing it to [`Self::next_appended_entry_at`] walks objects appended after
    /// this point in exact append order, even as earlier slots are removed.
    #[inline]
    pub(crate) fn append_watermark(&self) -> u64 {
        self.next
    }

    /// Next surviving id whose append number is at least `*mark`.
    #[cfg(test)]
    pub(crate) fn next_appended_since(&self, mark: &mut u64) -> Option<u64> {
        self.next_appended_at(mark, &mut 0)
    }

    /// Compaction can move a cursor. Its neighbors bracket the next append
    /// number precisely when it still points at the right position.
    fn appended_since(&self, mark: u64, cursor: usize) -> std::ops::Range<usize> {
        let numbers = &self.appended;
        let start = if cursor > numbers.len()
            || (cursor != 0 && numbers[cursor - 1] >= mark)
            || (cursor < numbers.len() && numbers[cursor] < mark)
        {
            numbers.partition_point(|&n| n < mark)
        } else {
            cursor
        };
        start..numbers.len()
    }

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
        for i in self.appended_since(*mark, *cursor) {
            let number = self.appended[i];
            *mark = number + 1;
            *cursor = i + 1;
            if self.kinds[i] != SlotKind::Tombstone {
                return Some((self.order[i], number));
            }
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
        for index in self.appended_since(since_mark, start_cursor) {
            let id = self.order[index];
            let is_bullet = match self.kinds[index] {
                SlotKind::Live(ObjectKind::Projectile) => true,
                SlotKind::Unknown => is_projectile(id),
                SlotKind::Tombstone | SlotKind::Live(_) => false,
            };
            if is_bullet {
                bullet_ids.push(id);
                appended_numbers.push(self.appended[index]);
            }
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
        if self.tombstones == 0 {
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
    fn both_removal_modes_follow_a_plain_order_across_reloads_and_repeated_ids() {
        let mut order = LogicVector::new();
        let mut expected = Vec::<(u64, u64)>::new();
        let mut next = 0;
        let mut seed = 49u32;
        let kind = |id: u64| {
            if id.is_multiple_of(3) {
                ObjectKind::Projectile
            } else {
                ObjectKind::Anim
            }
        };
        for round in 0..96 {
            let mark = next;
            let cursor = expected.len();
            if round % 2 == 0 {
                order.begin_deferred_removals();
            }
            for _ in 0..40 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let id = match (seed >> 14) % 31 {
                    30 => u64::MAX,
                    n => u64::from(n),
                };
                if seed >> 31 == 0 {
                    order.try_push(id, kind(id)).unwrap();
                    expected.push((id, next));
                    next += 1;
                } else {
                    let pos = expected.iter().position(|&(v, _)| v == id);
                    assert_eq!(order.remove_first(id), pos.is_some());
                    if let Some(i) = pos {
                        expected.remove(i);
                    }
                }
                let first = expected.iter().find(|&&(v, _)| v == id);
                assert_eq!(order.kind_of(id), first.map(|_| kind(id)));
                assert_eq!(order.first_append_number(id), first.map(|&(_, n)| n));
                assert_eq!(order.removals(), next - expected.len() as u64);
            }
            let mut ids = Vec::new();
            let mut numbers = Vec::new();
            order.collect_appended_projectiles(
                mark,
                cursor,
                |_| unreachable!(),
                &mut ids,
                &mut numbers,
            );
            assert!(
                ids.into_iter().zip(numbers).eq(expected
                    .iter()
                    .copied()
                    .filter(|&(id, n)| n >= mark && kind(id) == ObjectKind::Projectile))
            );
            let ids = expected.iter().map(|&(id, _)| id).collect::<Vec<_>>();
            assert_eq!(order.snapshot(), ids);
            let saved = serde_json::to_string(&order).unwrap();
            assert_eq!(saved, serde_json::to_string(&ids).unwrap());
            order.flush_deferred_removals();
            assert_eq!(order.as_slice(), ids);
            if round % 7 == 0 {
                order = serde_json::from_str(&saved).unwrap();
                for (n, (id, number)) in expected.iter_mut().enumerate() {
                    order.note_kind(*id, kind(*id));
                    *number = n as u64;
                }
                next = expected.len() as u64;
            }
        }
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
        let mut store = crate::sim::entity_store::EntityStore::new();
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
        v.sync_entity_slots(store.slot_layout_version(), |id| store.slot_of(id));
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
        v.sync_entity_slots(store.slot_layout_version(), |id| store.slot_of(id));
        for (&id, &slot) in v.as_slice().iter().zip(v.entity_slots().iter()) {
            assert_eq!(slot, store.slot_of(id), "slot mismatch for id {id}");
        }

        // Loaded vector resolves slots on first sync.
        let mut loaded: LogicVector = serde_json::from_str("[66, 999, 100]").unwrap();
        loaded.sync_entity_slots(store.slot_layout_version(), |id| store.slot_of(id));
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
