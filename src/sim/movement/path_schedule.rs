//! Private dispatch state for the three round-robin path queues. The input
//! stays in registration order for saves and checksums. Only the last request
//! for each actor participates.
//!
//! A pass sorts its registrations by entity slot. The store keeps one id per
//! slot in ascending order, so slot order is id order and the pass neither
//! hashes nor sorts them. Each registration carries the slot its actor held
//! when it registered, and [`locate`] checks every one against the store's
//! ids before the pass, finding the slot again after a compaction, a reload
//! or a clone. Ids the store does not hold, such as a scheduling test's,
//! merge in by id.
//!
//! The only state that survives dispatch here is the urgency of each denied
//! re-path. That still encodes and hashes as an ascending ID map. Workers find
//! it by slot, or by id through ranges of the held ids, with no hashing or
//! tree walk. The tables indexed by slot are rebuilt by each pass and never
//! saved or hashed, and every slot read from them is checked against the id
//! it serves.

use super::{BTreeMap, WaitingRequest};
use crate::sim::entity_store::EntitySlot;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

type Registration = (u64, WaitingRequest);
const ORDINARY: usize = 2;

/// The slot of a registration that came without one, or whose id the store
/// does not hold.
pub(super) const NO_SLOT: u32 = u32::MAX;

/// `slot` as the registrations keep it.
pub(super) fn slot_number(slot: EntitySlot) -> u32 {
    u32::try_from(slot.index()).unwrap_or(NO_SLOT)
}

/// Checks each registration's slot against `ids`, the store's id of each
/// slot, and finds the slot of each one registered without one or since
/// moved by the store. Ids the store does not hold get [`NO_SLOT`].
pub(super) fn locate(pending: &[Registration], slots: &mut Vec<u32>, ids: &[u64]) {
    slots.resize(pending.len(), NO_SLOT);
    for (&(id, _), slot) in pending.iter().zip(slots.iter_mut()) {
        if ids.get(*slot as usize) != Some(&id) {
            *slot = ids
                .binary_search(&id)
                .map_or(NO_SLOT, |found| found as u32);
        }
    }
}

/// The last registration of one id this pass, in its lane.
#[derive(Clone, Copy, Debug)]
struct Entry {
    id: u64,
    request: WaitingRequest,
}

/// The re-paths the last pass held, with tables to find them, and the
/// buffers the next pass sorts in.
#[derive(Clone, Default)]
pub(super) struct Dispatch {
    /// The last pass's re-paths, held or released, in ascending id order.
    held_ids: Vec<u64>,
    /// Each one's urgency while the pass still holds it; `None` once
    /// released.
    held_urgency: Vec<Option<u8>>,
    /// Each one's slot at the pass, or [`NO_SLOT`]: its mark in `by_slot`.
    held_slots: Vec<u32>,
    /// How many are still held.
    held: usize,
    /// Ranges of `held_ids` by id.
    index: IdBuckets,
    /// One past each held re-path's place in `held_ids`, by its slot at the
    /// pass; 0 for none. A slot the store has since moved may point at
    /// another id, so a reader checks the id there.
    by_slot: Vec<u32>,
    work: Work,
}

impl std::fmt::Debug for Dispatch {
    /// The held urgencies, as a save writes them.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

pub(super) struct Turn {
    pub(super) requests: Vec<Registration>,
    pub(super) repaths: [usize; 2],
    pub(super) waiting: usize,
}

impl Dispatch {
    /// Sorts this frame's registrations and takes the pass's turn: up to
    /// `limit` from each lane, urgency-2 re-paths, then urgency-1 re-paths,
    /// then fresh requests, each from its cursor on ([`select`]). Every
    /// re-path stays held until the pass releases it, and the recursions the
    /// turn leaves out wait in `retries`. `slots` holds each registration's
    /// slot, checked by [`locate`]; a missing one counts as [`NO_SLOT`].
    /// Both inputs are left empty.
    pub(super) fn take(
        &mut self,
        pending: &mut Vec<Registration>,
        slots: &mut Vec<u32>,
        next_repath: &mut [u64; 2],
        next_turn: &mut u64,
        retries: &mut BTreeMap<u64, WaitingRequest>,
        limit: usize,
    ) -> Turn {
        self.sort(pending, slots);
        pending.clear();
        slots.clear();
        self.held = self.held_ids.len();
        self.index = IdBuckets::build(&self.held_ids);
        let [urgent, normal, fresh] = &self.work.lanes;
        let waiting = urgent.len() + normal.len() + fresh.len();
        let mut requests = Vec::with_capacity(waiting.min(3 * limit));
        let repaths = [
            select(urgent, &mut next_repath[0], limit, &mut requests).1,
            select(normal, &mut next_repath[1], limit, &mut requests).1,
        ];
        let (first, taken) = select(fresh, next_turn, limit, &mut requests);
        let len = fresh.len();
        *retries = fresh
            .iter()
            .enumerate()
            .filter(|&(at, entry)| {
                entry.request.is_recursion() && (at + len - first) % len >= taken
            })
            .map(|(_, entry)| (entry.id, entry.request))
            .collect();
        Turn {
            requests,
            repaths,
            waiting,
        }
    }

    /// Sorts `pending` into the lanes, the last registration of each id in
    /// ascending id order, and holds the re-paths among them in place of the
    /// last pass's. Registrations with a slot come out in slot order, the
    /// others merge in by id.
    fn sort(&mut self, pending: &[Registration], slots: &[u32]) {
        let Self {
            held_ids,
            held_urgency,
            held_slots,
            by_slot,
            work,
            ..
        } = self;
        let Work {
            seen,
            last,
            strays,
            lanes,
        } = work;
        for &slot in held_slots.iter() {
            if let Some(mark) = by_slot.get_mut(slot as usize) {
                *mark = 0;
            }
        }
        held_ids.clear();
        held_urgency.clear();
        held_slots.clear();
        for lane in lanes.iter_mut() {
            lane.clear();
        }
        for (at, &(id, _)) in pending.iter().enumerate() {
            let slot = slots.get(at).copied().unwrap_or(NO_SLOT);
            if slot == NO_SLOT {
                strays.insert(id, at as u32);
                continue;
            }
            let slot = slot as usize;
            let (word, bit) = (slot / 64, 1u64 << (slot % 64));
            if seen.len() <= word {
                seen.resize(word + 1, 0);
            }
            if last.len() <= slot {
                last.resize(slot + 1, 0);
            }
            debug_assert!(
                seen[word] & bit == 0 || pending[last[slot] as usize].0 == id,
                "two ids registered at slot {slot}"
            );
            seen[word] |= bit;
            last[slot] = at as u32;
        }
        let mut previous = None;
        let mut emit = |id: u64, request: WaitingRequest, slot: u32| {
            debug_assert!(previous < Some(id), "slot order is ascending id order");
            previous = Some(id);
            let lane = request.repath_turn().unwrap_or(ORDINARY);
            lanes[lane].push(Entry { id, request });
            if lane == ORDINARY {
                return;
            }
            let Some((_, urgency)) = super::code2_urgency(&(id, request)) else {
                unreachable!("only re-paths enter the first two lanes");
            };
            if slot != NO_SLOT {
                let index = slot as usize;
                if by_slot.len() <= index {
                    by_slot.resize(index + 1, 0);
                }
                by_slot[index] = held_ids.len() as u32 + 1;
            }
            held_ids.push(id);
            held_urgency.push(Some(urgency));
            held_slots.push(slot);
        };
        let mut by_id = std::mem::take(strays).into_iter().peekable();
        for (word, bits) in seen.iter_mut().enumerate() {
            let mut bits = std::mem::take(bits);
            while bits != 0 {
                let slot = word * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let mut at = last[slot];
                let id = pending[at as usize].0;
                while let Some((stray, stray_at)) = by_id.next_if(|&(stray, _)| stray <= id) {
                    if stray == id {
                        at = at.max(stray_at);
                    } else {
                        emit(stray, pending[stray_at as usize].1, NO_SLOT);
                    }
                }
                emit(id, pending[at as usize].1, slot as u32);
            }
        }
        for (stray, at) in by_id {
            emit(stray, pending[at as usize].1, NO_SLOT);
        }
    }

    /// A capped request restarts its delay. An answered one consumed its
    /// turn. Only unselected or over-budget requests keep their old urgency.
    pub(super) fn release(&mut self, id: u64, lane: usize) {
        let at = self
            .index
            .find(&self.held_ids, id)
            .expect("the pass holds each re-path it takes");
        let urgency = self.held_urgency[at].take();
        debug_assert_eq!(
            urgency.and_then(|urgency| WaitingRequest::Code2Ladder { urgency }.repath_turn()),
            Some(lane),
            "{id} is held in lane {lane}"
        );
        if urgency.is_some() {
            self.held -= 1;
        }
    }

    /// The urgency `id`'s re-path keeps while the last pass holds it. `hint`,
    /// the slot of `id`'s actor if the caller has it, finds it without the id
    /// ranges.
    pub(super) fn urgency(&self, hint: Option<EntitySlot>, id: u64) -> Option<u8> {
        if self.held == 0 {
            return None;
        }
        let at = hint
            .and_then(|slot| self.by_slot.get(slot.index()))
            .and_then(|&mark| (mark as usize).checked_sub(1))
            .filter(|&at| self.held_ids.get(at) == Some(&id))
            .or_else(|| self.index.find(&self.held_ids, id))?;
        self.held_urgency[at]
    }

    pub(super) fn len(&self) -> usize {
        self.held
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u64, u8)> + '_ {
        self.held_ids
            .iter()
            .zip(&self.held_urgency)
            .filter_map(|(&id, &urgency)| Some((id, urgency?)))
    }
}

/// Takes up to `limit` of `lane`'s registrations into `turn`: from the
/// lowest id at or after `next` upward, then round from the lowest id. A
/// pass that leaves one out moves `next` to the first it left out. Returns
/// where in `lane` the turn started and how many it took.
fn select(
    lane: &[Entry],
    next: &mut u64,
    limit: usize,
    turn: &mut Vec<Registration>,
) -> (usize, usize) {
    let first = lane.partition_point(|entry| entry.id < *next);
    let (low, high) = lane.split_at(first);
    let mut order = high.iter().chain(low);
    let start = turn.len();
    turn.extend(
        order
            .by_ref()
            .take(limit)
            .map(|entry| (entry.id, entry.request)),
    );
    if let Some(entry) = order.next() {
        *next = entry.id;
    }
    (first, turn.len() - start)
}

/// Ranges of an ascending id list by id, so finding an id searches one
/// range rather than the list. Evenly spread ids fill about one range each.
#[derive(Clone, Debug, Default)]
struct IdBuckets {
    /// The lowest id.
    base: u64,
    /// An id's range is its distance from `base` shifted right this far.
    shift: u32,
    /// Where each range starts in the list, then the list's length.
    starts: Vec<u32>,
}

impl IdBuckets {
    fn build(ids: &[u64]) -> Self {
        let (Some(&base), Some(&last)) = (ids.first(), ids.last()) else {
            return Self::default();
        };
        let span = last - base;
        // One id spans nothing, and two or more make at least two ranges,
        // so the shift stays under 64.
        let ranges = ids.len().next_power_of_two().trailing_zeros();
        let shift = (u64::BITS - span.leading_zeros()).saturating_sub(ranges);
        let mut starts = Vec::with_capacity((span >> shift) as usize + 2);
        for (at, &id) in ids.iter().enumerate() {
            let range = ((id - base) >> shift) as usize;
            while starts.len() <= range {
                starts.push(at as u32);
            }
        }
        starts.push(ids.len() as u32);
        Self { base, shift, starts }
    }

    /// Where `id` is in `ids`, the list the ranges were built from.
    fn find(&self, ids: &[u64], id: u64) -> Option<usize> {
        let range = usize::try_from(id.checked_sub(self.base)? >> self.shift).ok()?;
        let start = *self.starts.get(range)? as usize;
        let end = *self.starts.get(range + 1)? as usize;
        let at = ids.get(start..end)?.binary_search(&id).ok()?;
        Some(start + at)
    }
}

/// The buffers a pass sorts in, kept for the next pass.
#[derive(Default)]
struct Work {
    /// One bit per slot with a registration this pass.
    seen: Vec<u64>,
    /// Where in the input each seen slot's last registration is.
    last: Vec<u32>,
    /// Where in the input the last registration of each id without a slot
    /// is.
    strays: BTreeMap<u64, u32>,
    /// Each lane's registrations, one per id, in ascending id order.
    lanes: [Vec<Entry>; 3],
}

impl Clone for Work {
    /// Nothing in the buffers outlives the pass that filled them.
    fn clone(&self) -> Self {
        Self::default()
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
        let held_ids: Vec<u64> = held.keys().copied().collect();
        Ok(Self {
            index: IdBuckets::build(&held_ids),
            held_urgency: held.values().map(|&urgency| Some(urgency)).collect(),
            held_slots: vec![NO_SLOT; held_ids.len()],
            held: held_ids.len(),
            held_ids,
            ..Self::default()
        })
    }
}
