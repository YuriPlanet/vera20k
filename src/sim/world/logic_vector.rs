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
    pub(crate) fn set_for_test(&mut self, member: bool) {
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
    /// VERA-only cached [`ObjectKind`] beside `order`, so refreshes skip
    /// probing `EntityStore` for known Bullets/Anims/Waves. Never saved/hashed.
    kinds: Vec<Option<ObjectKind>>,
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
}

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
pub(crate) enum LogicInsertError {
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
                !crate::sim::touch_log::live_read_check_enabled() || !self.order.contains(&id),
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
                || self.order.iter().position(|&candidate| candidate == id) == Some(index),
            "the Logic slot index disagrees with the order for {id}"
        );
        self.order.remove(index);
        self.slots.appended.remove(index);
        self.slots.entity_slots.remove(index);
        self.slots.kinds.remove(index);
        self.slots.removals = self.slots.removals.wrapping_add(1);
        if self.slots.repeats > 0
            && let Some(offset) = self.order[index..].iter().position(|&other| other == id)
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
            if matches!(*kind_cell, Some(k) if k != ObjectKind::Entity) {
                *slot_cell = None;
                continue;
            }
            if !refresh_all && slot_cell.is_some() {
                continue;
            }
            let resolved = entities.slot_of(id);
            *slot_cell = resolved;
            if resolved.is_some() {
                *kind_cell = Some(ObjectKind::Entity);
            }
        }
        self.slots.synced_layout = version;
        self.slots.has_unresolved_slots = false;
    }

    /// Cached generational `EntitySlot`s parallel to [`Self::as_slice`].
    #[inline]
    pub(crate) fn entity_slots(&self) -> &[Option<EntitySlot>] {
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
                self.slots.kinds[index] = Some(kind);
                if kind != ObjectKind::Entity {
                    self.slots.entity_slots[index] = None;
                }
            }
        }
    }

    /// The order verbatim — no sorted fallback, no filtering.
    pub fn snapshot(&self) -> Vec<u64> {
        self.order.clone()
    }

    /// Borrow the order for hashing / iteration.
    pub fn as_slice(&self) -> &[u64] {
        &self.order
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Append number of `id`'s first currently-stored slot, or `None` if absent.
    /// Used with [`Self::append_watermark`] to distinguish a surviving pre-pass
    /// slot from an id that was removed and re-appended during the same pass.
    #[inline]
    pub(crate) fn first_append_number(&self, id: u64) -> Option<u64> {
        self.slots.first.get(&id).map(|first| first.number)
    }

    /// Monotonic removal counter for skipping membership probes when no
    /// object was removed since a snapshot of [`Self::as_slice`].
    #[inline]
    pub(crate) fn removals(&self) -> u64 {
        self.slots.removals
    }

    /// Monotonic watermark of the next append slot number (`SlotIndex::next`).
    /// Passing it to [`Self::next_appended_since`] walks objects appended after
    /// this point in exact append order, even as earlier slots are removed.
    #[inline]
    pub(crate) fn append_watermark(&self) -> u64 {
        self.slots.next
    }

    /// Next surviving id whose append number is at least `*mark`, advancing
    /// `*mark` past it.
    pub(crate) fn next_appended_since(&self, mark: &mut u64) -> Option<u64> {
        let index = self.slots.appended.partition_point(|&num| num < *mark);
        let &num = self.slots.appended.get(index)?;
        *mark = num.wrapping_add(1);
        Some(self.order[index])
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
        self.order.serialize(serializer)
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
        self.kinds.push(kind);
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
}
