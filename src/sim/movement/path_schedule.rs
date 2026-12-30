//! One scheduler for the three round-robin path queues. The input stays
//! in registration order for saves and checksums. The last request for an
//! actor wins. Entity slots are already in ascending ID order. Validate
//! their hints after a layout change and merge missing IDs in order.
//!
//! Only the denied requests' urgencies survive here, saved and hashed as
//! an ascending ID map. Check every slot hint against the ID it serves.
//! When the store moves, a binary search gives the same answer.

use super::{FRESH, LANES, PathBatch};
use crate::sim::entity_store::EntitySlot;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

type Registration = (u64, WaitingRequest);

/// A fresh route or the exact interrupted movement request to resume.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum WaitingRequest {
    NoQueue,
    Code2Ladder { urgency: u8 },
    RetryRecursion,
    StraightReentry { allow_retry: bool },
}

impl WaitingRequest {
    /// The re-path turn this registration takes, in the order a pass starts
    /// them: 0 for a code-2 re-path at urgency 2, which routes round every
    /// moving friendly, 1 for one at urgency 1; none for the rest.
    pub(super) fn repath_turn(self) -> Option<usize> {
        match self {
            Self::Code2Ladder { urgency: 2 } => Some(0),
            Self::Code2Ladder { .. } => Some(1),
            Self::NoQueue | Self::RetryRecursion | Self::StraightReentry { .. } => None,
        }
    }

    /// Whether this is a recursion's no-queue request, which the request
    /// that takes its answer resumes as.
    pub(super) fn is_recursion(self) -> bool {
        matches!(self, Self::RetryRecursion | Self::StraightReentry { .. })
    }

    /// Which request this is: 0 no-queue (a recursion's included), 1 code-2
    /// re-path.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn kind(self) -> usize {
        match self {
            Self::NoQueue | Self::RetryRecursion | Self::StraightReentry { .. } => 0,
            Self::Code2Ladder { .. } => 1,
        }
    }

    /// The bytes the batch's hash folds.
    fn hash_bytes(self) -> [u8; 2] {
        match self {
            Self::NoQueue => [0, 0],
            Self::Code2Ladder { urgency } => [1, urgency],
            Self::RetryRecursion => [2, 0],
            Self::StraightReentry { allow_retry } => [3, u8::from(allow_retry)],
        }
    }
}

/// The urgency of a code-2 re-path; `None` for a no-queue request.
pub(super) fn code2_urgency(&(id, request): &(u64, WaitingRequest)) -> Option<(u64, u8)> {
    match request {
        WaitingRequest::Code2Ladder { urgency } => Some((id, urgency)),
        WaitingRequest::NoQueue
        | WaitingRequest::RetryRecursion
        | WaitingRequest::StraightReentry { .. } => None,
    }
}

/// A stored hint is valid only for the store that supplied it.
#[derive(Debug, Default)]
pub(super) struct Layout(Option<u64>);

impl Clone for Layout {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::hash::Hash for PathBatch {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        (self.pending.len() as u64).hash(hasher);
        for (id, request) in self.pending() {
            id.hash(hasher);
            request.hash_bytes().hash(hasher);
        }
        if self.dispatch.len() != 0 {
            (self.dispatch.len() as u64).hash(hasher);
            for (id, urgency) in self.dispatch.iter() {
                id.hash(hasher);
                urgency.hash(hasher);
            }
        }
        if !self.left_out_recursions.is_empty() {
            (self.left_out_recursions.len() as u64).hash(hasher);
            for (&id, &request) in &self.left_out_recursions {
                id.hash(hasher);
                request.hash_bytes().hash(hasher);
            }
        }
        if self.next_turn != 0 {
            self.next_turn.hash(hasher);
        }
        if self.next_repath != [0; 2] {
            self.next_repath.hash(hasher);
        }
        if !self.files.is_empty() {
            b"vehicle-files".hash(hasher);
            self.files.hash(hasher);
        }
        if !self.paced.is_empty() {
            b"move-together".hash(hasher);
            self.paced.hash(hasher);
        }
        if !self.arrivals.is_empty() {
            b"formation-arrivals".hash(hasher);
            self.arrivals.hash(hasher);
        }
        if !self.trips.is_empty() {
            b"head-on-trips".hash(hasher);
            self.trips.hash(hasher);
            self.standing.hash(hasher);
        }
    }
}

impl PathBatch {
    pub(super) fn pending(&self) -> impl Iterator<Item = Registration> + '_ {
        self.pending.iter().map(Entry::order)
    }

    pub(super) fn detours(&self) -> usize {
        self.dispatch.len()
    }

    /// Record one pending order and its current storage hint. The last
    /// order for this actor wins when the next search turn begins.
    #[inline]
    pub(crate) fn register(&mut self, slot: Option<EntitySlot>, id: u64, request: WaitingRequest) {
        if slot.is_none() {
            self.layout.0 = None;
        }
        self.pending
            .push(Entry::at(id, request, slot.map_or(NO_SLOT, slot_number)));
    }

    /// [`Self::register`] for a caller that already resolved the live slot
    /// from the current store layout; the existing layout hint stays valid.
    #[inline]
    pub(crate) fn register_at_slot(&mut self, slot: EntitySlot, id: u64, request: WaitingRequest) {
        self.pending.push(Entry::at(id, request, slot_number(slot)));
    }

    /// Reserve room for `additional` pending orders before registering a
    /// batch of waiting actors.
    #[inline]
    pub(crate) fn reserve_pending(&mut self, additional: usize) {
        self.pending.reserve(additional);
    }

    pub(super) fn align(&mut self, version: u64, ids: &[u64]) {
        if self.layout.0 != Some(version) {
            locate(&mut self.pending, ids);
        } else {
            debug_assert!(
                self.pending
                    .iter()
                    .all(|entry| ids.get(entry.slot as usize) == Some(&entry.id))
            );
        }
        self.layout.0 = Some(version);
    }

    /// The route picks and cell reads use separate fields. They can run
    /// together even though the saved batch keeps its original flat layout.
    pub(super) fn take(
        &mut self,
        limits: [usize; LANES],
        prepare: impl FnOnce(&mut super::EntryFacts),
    ) -> Turn {
        debug_assert!(self.layout.0.is_some());
        let split = self.pending.len() >= 1024;
        let mut choose = || {
            self.dispatch.take(
                &mut self.pending,
                &mut self.next_repath,
                &mut self.next_turn,
                &mut self.left_out_recursions,
                limits,
            )
        };
        let sync = || prepare(&mut self.entry_facts);
        if split {
            crate::sim::parallel::alongside(choose, sync).0
        } else {
            let selected = choose();
            sync();
            selected
        }
    }

    /// Release urgency only when the selected request is committed.
    pub(super) fn resolve(&mut self, entry: Entry) {
        if let Some(lane) = entry.request.repath_turn() {
            self.dispatch.release(entry.slot, entry.id, lane);
        }
    }

    /// Keep a denied detour's urgency and resume a refused step with
    /// exactly the retries it still had.
    pub(super) fn continuation(
        &self,
        hint: Option<EntitySlot>,
        id: u64,
        request: WaitingRequest,
    ) -> WaitingRequest {
        match request {
            WaitingRequest::Code2Ladder { .. } => self
                .dispatch
                .urgency(hint, id)
                .map_or(request, |urgency| WaitingRequest::Code2Ladder { urgency }),
            WaitingRequest::NoQueue => self
                .left_out_recursions
                .get(&id)
                .copied()
                .unwrap_or(request),
            _ => request,
        }
    }

    #[cfg(test)]
    pub(super) fn held(&self) -> &Dispatch {
        &self.dispatch
    }

    #[cfg(test)]
    pub(super) fn cursor(&self) -> u64 {
        self.next_turn
    }
}

/// The slot of a registration that came without one, or whose id the store
/// does not hold.
pub(super) const NO_SLOT: u32 = u32::MAX;

/// `slot` as the registrations keep it.
#[inline]
pub(super) fn slot_number(slot: EntitySlot) -> u32 {
    u32::try_from(slot.index()).unwrap_or(NO_SLOT)
}

/// Checks each registration's slot against `ids`, the store's id of each
/// slot, and finds the slot of each one registered without one or since
/// moved by the store. Ids the store does not hold get [`NO_SLOT`].
pub(super) fn locate(pending: &mut [Entry], ids: &[u64]) {
    for entry in pending {
        if ids.get(entry.slot as usize) != Some(&entry.id) {
            entry.slot = ids
                .binary_search(&entry.id)
                .map_or(NO_SLOT, |found| found as u32);
        }
    }
}

pub(super) struct Turn {
    pub(super) requests: Vec<Entry>,
    #[cfg(test)]
    pub(super) repaths: [usize; 2],
    pub(super) waiting: usize,
}

/// Entries on either side of one round-robin cursor. The first entry
/// beyond the limit is enough to resume service next turn.
#[derive(Default)]
struct Lane {
    before: Vec<usize>,
    after: Vec<usize>,
}

/// One row from registration through the selected search. Only the ID
/// and request belong to the save. Resolve the slot again after a load.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(from = "Registration", into = "Registration")]
pub(super) struct Entry {
    id: u64,
    slot: u32,
    request: WaitingRequest,
    selected: bool,
}

const _: () = assert!(size_of::<Entry>() <= 16);

impl Entry {
    #[inline]
    pub(super) fn at(id: u64, request: WaitingRequest, slot: u32) -> Self {
        Self {
            id,
            slot,
            request,
            selected: false,
        }
    }

    pub(super) fn order(&self) -> Registration {
        (self.id, self.request)
    }

    pub(super) fn slot(&self) -> u32 {
        self.slot
    }
}

impl From<Registration> for Entry {
    fn from((id, request): Registration) -> Self {
        Self::at(id, request, NO_SLOT)
    }
}

impl From<Entry> for Registration {
    fn from(entry: Entry) -> Self {
        entry.order()
    }
}

/// Smaller passes and passes with missing slots stay on the caller.
const PARALLEL_ENLIST_MIN: usize = 4096;

/// One contiguous range of slots, or the whole pass when running serially.
#[derive(Default)]
struct Enlistment {
    lanes: [Lane; LANES],
    detours: Vec<u32>,
    recursions: Vec<u32>,
    waiting: usize,
}

impl Enlistment {
    fn clear(&mut self) {
        self.waiting = 0;
        self.detours.clear();
        self.recursions.clear();
        for lane in &mut self.lanes {
            lane.before.clear();
            lane.after.clear();
        }
    }

    fn enlist(
        &mut self,
        at: usize,
        entry: &Entry,
        cursors: &[u64; LANES],
        limits: &[usize; LANES],
    ) {
        self.waiting += 1;
        let lane = entry.request.repath_turn().unwrap_or(FRESH);
        if lane != FRESH {
            self.detours.push(at as u32);
        } else if entry.request.is_recursion() {
            self.recursions.push(at as u32);
        }
        let side = if entry.id < cursors[lane] {
            &mut self.lanes[lane].before
        } else {
            &mut self.lanes[lane].after
        };
        if side.len() <= limits[lane] {
            side.push(at);
        }
    }
}

/// A missing hint can refer to an actor already placed by slot. Merge in ID
/// order, restoring the slot even when a later unslotted registration wins.
fn merge_strays(
    turn: &mut [Entry],
    by_slot: &mut [u32],
    strays: BTreeMap<u64, usize>,
    mut enlist: impl FnMut(usize, &Entry),
) {
    let mut others = strays.into_iter().peekable();
    for (slot, index) in by_slot.iter_mut().enumerate() {
        if *index == 0 {
            continue;
        }
        let mut last = *index as usize - 1;
        let id = turn[last].id;
        while let Some((other, i)) = others.next_if(|&(other, _)| other <= id) {
            if other == id {
                last = last.max(i);
            } else {
                enlist(i, &turn[i]);
            }
        }
        *index = (last + 1) as u32;
        turn[last].slot = slot as u32;
        enlist(last, &turn[last]);
    }
    for (_, i) in others {
        enlist(i, &turn[i]);
    }
}

#[derive(Default)]
pub(super) struct Dispatch {
    /// The previous registration buffer becomes the live turn. Slots
    /// point into it by one-based index. Only detours need an ID search
    /// after a slot moves, so retain their indices in ascending ID order.
    turn: Vec<Entry>,
    detours: Vec<u32>,
    held: usize,
    by_slot: Vec<u32>,
    /// Retain the buffers across passes, including changes in worker count.
    parts: Vec<Enlistment>,
}

impl Clone for Dispatch {
    fn clone(&self) -> Self {
        Self::from_held(self.iter())
    }
}

impl std::fmt::Debug for Dispatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl Dispatch {
    fn from_held(saved: impl Iterator<Item = (u64, u8)>) -> Self {
        let turn: Vec<_> = saved
            .map(|(id, urgency)| Entry::from((id, WaitingRequest::Code2Ladder { urgency })))
            .collect();
        Self {
            detours: (0..turn.len() as u32).collect(),
            held: turn.len(),
            turn,
            ..Self::default()
        }
    }

    pub(super) fn take(
        &mut self,
        pending: &mut Vec<Entry>,
        next_repath: &mut [u64; 2],
        next_turn: &mut u64,
        retries: &mut BTreeMap<u64, WaitingRequest>,
        limits: [usize; LANES],
    ) -> Turn {
        let Self {
            turn,
            detours,
            held,
            by_slot,
            parts,
        } = self;
        // Clear only the slots the previous turn occupied, then publish the
        // registrations of the new turn. The table keeps its high-water
        // length, so idle slots stay zero without a per-turn memset.
        for entry in turn.iter() {
            if entry.slot != NO_SLOT
                && let Some(slot) = by_slot.get_mut(entry.slot as usize)
            {
                *slot = 0;
            }
        }
        turn.clear();
        std::mem::swap(turn, pending);
        let mut strays = BTreeMap::new();
        let mut extent = 0usize;
        for (i, &Entry { id, slot, .. }) in turn.iter().enumerate() {
            if slot == NO_SLOT {
                strays.insert(id, i);
            } else {
                let index = slot as usize;
                if index >= by_slot.len() {
                    let grown = by_slot.len().saturating_mul(2).max(256).max(index + 1);
                    by_slot.resize(grown, 0);
                }
                by_slot[index] = (i + 1) as u32;
                extent = extent.max(index + 1);
            }
        }
        let active = &mut by_slot[..extent];
        let cursors = [next_repath[0], next_repath[1], *next_turn];
        let workers = if turn.len() >= PARALLEL_ENLIST_MIN && strays.is_empty() {
            crate::sim::parallel::pool_threads()
        } else {
            1
        };
        let chunks = active.chunks(active.len().div_ceil(workers).max(1));
        let count = chunks.len().max(1);
        if parts.len() < count {
            parts.resize_with(count, Enlistment::default);
        }
        let parts = &mut parts[..count];
        for part in parts.iter_mut() {
            part.clear();
        }
        if strays.is_empty() {
            // Each occupied slot already points at its last registration.
            let enlist_slots = |slots: &[u32], part: &mut Enlistment| {
                for &index in slots {
                    if index != 0 {
                        let at = index as usize - 1;
                        part.enlist(at, &turn[at], &cursors, &limits);
                    }
                }
            };
            if count == 1 {
                enlist_slots(active, &mut parts[0]);
            } else {
                let mut jobs: smallvec::SmallVec<[_; 16]> = chunks.zip(parts.iter_mut()).collect();
                crate::sim::parallel::for_each_mut(&mut jobs, |(slots, part)| {
                    enlist_slots(slots, part);
                });
            }
        } else {
            merge_strays(turn, active, strays, |at, entry| {
                parts[0].enlist(at, entry, &cursors, &limits);
            });
        }

        let mut waiting = 0usize;
        detours.clear();
        for part in parts.iter() {
            waiting += part.waiting;
            detours.extend_from_slice(&part.detours);
        }
        *held = detours.len();
        let mut requests =
            Vec::with_capacity(waiting.min(limits.iter().copied().fold(0, usize::saturating_add)));
        #[cfg(test)]
        let mut repaths = [0; 2];
        for (i, &limit) in limits.iter().enumerate() {
            #[cfg(test)]
            let start = requests.len();
            // Visit every range at or above the cursor before wrapping to lower IDs.
            let mut order = parts
                .iter()
                .flat_map(|part| &part.lanes[i].after)
                .chain(parts.iter().flat_map(|part| &part.lanes[i].before));
            for &at in order.by_ref().take(limit) {
                let entry = &mut turn[at];
                entry.selected = true;
                requests.push(*entry);
            }
            #[cfg(test)]
            if i != FRESH {
                repaths[i] = requests.len() - start;
            }
            if let Some(&at) = order.next() {
                let id = turn[at].id;
                if i == FRESH {
                    *next_turn = id;
                } else {
                    next_repath[i] = id;
                }
            }
        }
        // The winners are known now. Only unserved recursions carry over.
        *retries = parts
            .iter()
            .flat_map(|part| &part.recursions)
            .map(|&at| &turn[at as usize])
            .filter(|entry| !entry.selected)
            .map(Entry::order)
            .collect();
        Turn {
            requests,
            #[cfg(test)]
            repaths,
            waiting,
        }
    }

    /// The slot is only a hint. Load, compaction and deletion can invalidate it.
    fn queued(&self, slot: usize, id: u64) -> Option<usize> {
        let at = (*self.by_slot.get(slot)? as usize).checked_sub(1)?;
        (self.turn[at].id == id).then_some(at)
    }

    pub(super) fn waiting(&self, slot: EntitySlot, id: u64) -> Option<WaitingRequest> {
        let entry = self.turn[self.queued(slot.index(), id)?];
        (!entry.selected).then_some(entry.request)
    }

    pub(super) fn release(&mut self, slot: u32, id: u64, lane: usize) {
        let i = self
            .position(slot as usize, id)
            .expect("each selected detour belongs to this turn");
        debug_assert_eq!(self.turn[i].request.repath_turn(), Some(lane));
        self.turn[i].request = WaitingRequest::NoQueue;
        self.held -= 1;
    }

    #[inline]
    fn position(&self, slot: usize, id: u64) -> Option<usize> {
        self.queued(slot, id).or_else(|| {
            self.detours
                .binary_search_by_key(&id, |&i| self.turn[i as usize].id)
                .ok()
                .map(|pos| self.detours[pos] as usize)
        })
    }

    #[inline]
    pub(super) fn urgency(&self, hint: Option<EntitySlot>, id: u64) -> Option<u8> {
        if self.held == 0 {
            return None;
        }
        let at = self.position(hint.map_or(usize::MAX, EntitySlot::index), id)?;
        code2_urgency(&(id, self.turn[at].request)).map(|(_, urgency)| urgency)
    }

    pub(super) fn len(&self) -> usize {
        self.held
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u64, u8)> + '_ {
        self.detours
            .iter()
            .filter_map(|&i| code2_urgency(&self.turn[i as usize].order()))
    }
}

impl Serialize for Dispatch {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.held))?;
        for (id, urgency) in self.iter() {
            map.serialize_entry(&id, &urgency)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Dispatch {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let held = BTreeMap::<u64, u8>::deserialize(deserializer)?;
        Ok(Self::from_held(held.into_iter()))
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::sim::entity_store::EntityStore;
    use crate::sim::game_entity::GameEntity;

    #[test]
    fn queued_retries_and_cursors_have_the_previous_binary_layout() {
        use crate::util::save_codec::{deserialize, serialize};
        use WaitingRequest::*;
        let urgent = Code2Ladder { urgency: 2 };
        let reentry = StraightReentry { allow_retry: true };
        // The layout digest includes field names and nesting even when
        // the encoded bytes of a nested tuple would be identical.
        #[derive(Serialize, Deserialize)]
        #[serde(rename = "PathBatch")]
        struct SavedBatch {
            arrivals: BTreeMap<u64, super::super::formation_arrival::Arrival>,
            paced: BTreeMap<u64, super::super::group_pace::PaceMember>,
            files: BTreeMap<u64, super::super::vehicle_files::Entry>,
            trips: BTreeMap<u64, super::super::back_out::Trip>,
            standing: BTreeMap<u64, super::super::back_out::Stand>,
            pending: Vec<(u64, WaitingRequest)>,
            left_out_code2: BTreeMap<u64, u8>,
            left_out_recursions: BTreeMap<u64, WaitingRequest>,
            next_turn: u64,
            next_repath: [u64; 2],
        }
        use crate::util::save_codec::layout::describe;
        assert_eq!(
            describe::<PathBatch>().unwrap(),
            describe::<SavedBatch>().unwrap()
        );
        let prior = SavedBatch {
            arrivals: Default::default(),
            paced: Default::default(),
            files: Default::default(),
            trips: Default::default(),
            standing: Default::default(),
            pending: vec![(3u64, urgent), (6, reentry), (4, NoQueue)],
            left_out_code2: BTreeMap::from([(3u64, 2u8)]),
            left_out_recursions: BTreeMap::from([(6u64, reentry)]),
            next_turn: 6u64,
            next_repath: [3u64, 0],
        };
        let bytes = serialize(&prior).unwrap();
        let mut orders: PathBatch = deserialize(&bytes).unwrap();
        assert_eq!(serialize(&orders).unwrap(), bytes);
        assert_eq!(orders.continuation(None, 6, NoQueue), reentry);
        orders.register(None, 12, NoQueue);
        orders.align(77, &[1, 3, 4, 6, 12]);
        let turn = orders.take([1, 0, 0], |_| {});
        assert_eq!(turn.requests.len(), 1);
        assert_eq!(turn.requests[0].order(), (3, urgent));
        assert_eq!(turn.requests[0].slot(), 1);
        orders.resolve(turn.requests[0]);
        assert_eq!(orders.detours(), 0);
        assert_eq!(orders.continuation(None, 6, NoQueue), reentry);
    }

    #[test]
    fn only_unselected_live_registrations_wait_for_a_later_search() {
        let mut store = EntityStore::new();
        let mut pending = Vec::new();
        for id in 1..=140 {
            store.insert(GameEntity::test_default(id, "MTNK", "Americans", 2, 2));
            pending.push(Entry::at(
                id,
                WaitingRequest::Code2Ladder { urgency: 1 },
                slot_number(store.slot_of(id).unwrap()),
            ));
        }
        // The last registration wins, even across a slotless override.
        pending.push(Entry::from((128, WaitingRequest::NoQueue)));
        let mut batch = Dispatch::default();
        let mut cursors = [0, 0];
        let mut fresh = 0;
        let mut retries = BTreeMap::new();
        batch.take(
            &mut pending,
            &mut cursors,
            &mut fresh,
            &mut retries,
            [2; LANES],
        );
        let slot = store.slot_of(129).unwrap();
        assert_eq!(batch.waiting(store.slot_of(1).unwrap(), 1), None);
        assert_eq!(batch.waiting(store.slot_of(128).unwrap(), 128), None);
        assert_eq!(batch.waiting(slot, 128), None);
        assert_eq!(
            batch.waiting(slot, 129),
            Some(WaitingRequest::Code2Ladder { urgency: 1 })
        );
        batch.take(
            &mut pending,
            &mut cursors,
            &mut fresh,
            &mut retries,
            [2; LANES],
        );
        assert_eq!(batch.waiting(slot, 129), None);
    }

    #[test]
    fn reused_dispatch_table_clears_slots_of_earlier_turns() {
        let mut pending = vec![
            Entry::at(1, WaitingRequest::NoQueue, 2),
            Entry::at(2, WaitingRequest::NoQueue, 9),
        ];
        let mut batch = Dispatch::default();
        let mut cursors = [0, 0];
        let mut fresh = 0;
        let mut retries = BTreeMap::new();
        batch.take(
            &mut pending,
            &mut cursors,
            &mut fresh,
            &mut retries,
            [1; LANES],
        );
        assert_eq!(batch.by_slot[2], 1);
        assert_eq!(batch.by_slot[9], 2);
        pending.push(Entry::at(3, WaitingRequest::NoQueue, 1));
        batch.take(
            &mut pending,
            &mut cursors,
            &mut fresh,
            &mut retries,
            [1; LANES],
        );
        assert_eq!(batch.by_slot[1], 1);
        assert_eq!(batch.by_slot[2], 0);
        assert_eq!(batch.by_slot[9], 0);

        // Growth past the initial 256-slot floor, stray override, and an empty
        // turn all leave stale slots cleared without shrinking the buffer.
        pending.push(Entry::at(4, WaitingRequest::NoQueue, 300));
        pending.push(Entry::from((4, WaitingRequest::Code2Ladder { urgency: 2 })));
        let turn = batch.take(
            &mut pending,
            &mut cursors,
            &mut fresh,
            &mut retries,
            [1; LANES],
        );
        assert!(batch.by_slot.len() >= 301);
        assert_eq!(batch.by_slot[1], 0);
        assert_eq!(batch.by_slot[300], 2);
        assert_eq!(
            turn.requests[0].order(),
            (4, WaitingRequest::Code2Ladder { urgency: 2 })
        );

        let empty = batch.take(
            &mut pending,
            &mut cursors,
            &mut fresh,
            &mut retries,
            [1; LANES],
        );
        assert_eq!(empty.waiting, 0);
        assert!(empty.requests.is_empty());
        assert_eq!(batch.by_slot[300], 0);
    }

    #[test]
    fn register_at_slot_and_reserve_pending_keep_hints_and_order() {
        use WaitingRequest::*;
        let mut store = EntityStore::new();
        for id in 1..=4 {
            store.insert(GameEntity::test_default(id, "MTNK", "Americans", 2, 2));
        }
        let requests = [
            NoQueue,
            Code2Ladder { urgency: 2 },
            RetryRecursion,
            StraightReentry { allow_retry: true },
        ];
        let expected: Vec<_> = requests
            .into_iter()
            .enumerate()
            .map(|(i, request)| (i as u64 + 1, request))
            .collect();
        let mut batch = PathBatch::default();
        batch.reserve_pending(expected.len());
        assert!(batch.pending.capacity() >= expected.len());
        for &(id, request) in &expected {
            batch.register_at_slot(store.slot_of(id).unwrap(), id, request);
        }
        assert_eq!(batch.pending().collect::<Vec<_>>(), expected);
        let ids = [1, 2, 3, 4];
        batch.align(store.slot_layout_version(), &ids);
        let turn = batch.take([4; LANES], |_| {});
        assert_eq!(turn.requests.len(), expected.len());
        for entry in turn.requests {
            let (id, request) = entry.order();
            assert_eq!(
                Some(request),
                requests.get(id as usize - 1).copied(),
                "order changed for {id}"
            );
            assert_eq!(
                entry.slot() as usize,
                store.slot_of(id).unwrap().index(),
                "hint changed for {id}"
            );
        }
    }
}
