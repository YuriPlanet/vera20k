//! Private dispatch state for the three round-robin path queues. The input
//! stays in registration order for saves and checksums. Only the last request
//! for each actor participates. Sort occupied pages, then extract the capped
//! turns from their bits without sorting or copying every waiting actor.
//!
//! The only state that survives dispatch here is the urgency of each denied
//! re-path. That still encodes and hashes as an ascending ID map. Workers
//! query an immutable page with no tree walk or per-actor allocation.

use super::{BTreeMap, LookupMap, WaitingRequest};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

type Registration = (u64, WaitingRequest);
const ORDINARY: usize = 2;

#[derive(Clone, Debug)]
struct Page {
    lanes: [u64; 3],
    retries: u64,
    requests: [WaitingRequest; 64],
}

impl Page {
    fn new() -> Self {
        Self {
            lanes: [0; 3],
            retries: 0,
            requests: [WaitingRequest::NoQueue; 64],
        }
    }

    fn register(&mut self, bit: usize, request: WaitingRequest) -> bool {
        let mask = 1u64 << bit;
        let new = (self.lanes[0] | self.lanes[1] | self.lanes[2]) & mask == 0;
        if !new {
            for lane in &mut self.lanes {
                *lane &= !mask;
            }
            self.retries &= !mask;
        }
        self.requests[bit] = request;
        self.lanes[request.repath_turn().unwrap_or(ORDINARY)] |= mask;
        if request.is_recursion() {
            self.retries |= mask;
        }
        new
    }

    fn bits(&self, base: u64, mut mask: u64) -> impl Iterator<Item = Registration> + '_ {
        std::iter::from_fn(move || {
            if mask == 0 {
                return None;
            }
            let bit = mask.trailing_zeros();
            mask &= mask - 1;
            Some((base | u64::from(bit), self.requests[bit as usize]))
        })
    }
}

/// A page is present only for a block with at least one registration.
/// Arbitrarily high IDs have the same cost as low ones.
#[derive(Clone, Debug, Default)]
pub(super) struct Dispatch {
    index: LookupMap<u64, usize>,
    ordered: Vec<(u64, usize)>,
    pages: Vec<Page>,
    held: usize,
}

pub(super) struct Turn {
    pub(super) requests: Vec<Registration>,
    pub(super) repaths: [usize; 2],
    pub(super) waiting: usize,
}

impl Dispatch {
    fn page_mut(&mut self, base: u64) -> &mut Page {
        let slot = self.index.entry(base).or_insert_with(|| {
            let slot = self.pages.len();
            self.pages.push(Page::new());
            self.ordered.push((base, slot));
            slot
        });
        &mut self.pages[*slot]
    }

    fn select(
        &self,
        lane: usize,
        next: &mut u64,
        limit: usize,
        turn: &mut Vec<Registration>,
    ) -> usize {
        let start = turn.len();
        let base = *next & !63;
        let first = u64::MAX << (*next & 63);
        let at = self.ordered.partition_point(|&(page, _)| page < base);
        // Only the starting page can straddle the cursor. Visit its
        // lower bits after wrapping through pages with smaller IDs.
        let (low, high) = self.ordered.split_at(at);
        let end = high.first().filter(|&&(key, _)| key == base);
        let pages = high
            .iter()
            .map(|&(key, i)| (key, i, if key == base { first } else { u64::MAX }))
            .chain(low.iter().map(|&(key, i)| (key, i, u64::MAX)))
            .chain(end.map(|&(key, i)| (key, i, !first)));
        for (page, i, mask) in pages {
            let data = &self.pages[i];
            for registration in data.bits(page, mask & data.lanes[lane]) {
                if turn.len() - start == limit {
                    *next = registration.0;
                    return limit;
                }
                turn.push(registration);
            }
        }
        turn.len() - start
    }

    pub(super) fn take(
        &mut self,
        pending: &mut Vec<Registration>,
        next_repath: &mut [u64; 2],
        next_turn: &mut u64,
        retries: &mut BTreeMap<u64, WaitingRequest>,
        limit: usize,
    ) -> Turn {
        self.index.clear();
        self.ordered.clear();
        self.pages.clear();
        retries.clear();
        let mut waiting = 0;
        for (id, request) in pending.drain(..) {
            let page = self.page_mut(id & !63);
            waiting += usize::from(page.register((id & 63) as usize, request));
        }
        self.ordered.sort_unstable_by_key(|&(key, _)| key);
        let mut requests = Vec::with_capacity(waiting.min(3 * limit));
        let repaths = std::array::from_fn(|lane| {
            self.select(lane, &mut next_repath[lane], limit, &mut requests)
        });
        let used = repaths[0] + repaths[1];
        self.select(ORDINARY, next_turn, limit, &mut requests);
        for &(id, request) in &requests[used..] {
            if request.is_recursion() {
                let i = self.index[&(id & !63)];
                self.pages[i].retries &= !(1 << (id & 63));
            }
        }
        self.held = 0;
        for &(base, i) in &self.ordered {
            let page = &self.pages[i];
            self.held += (page.lanes[0] | page.lanes[1]).count_ones() as usize;
            retries.extend(page.bits(base, page.retries));
        }
        Turn {
            requests,
            repaths,
            waiting,
        }
    }

    /// A capped request restarts its delay. An answered one consumed its
    /// turn. Only unselected or over-budget requests keep their old urgency.
    pub(super) fn release(&mut self, id: u64, lane: usize) {
        let i = self.index[&(id & !63)];
        let mask = 1u64 << (id & 63);
        debug_assert_ne!(self.pages[i].lanes[lane] & mask, 0);
        self.pages[i].lanes[lane] &= !mask;
        self.held -= 1;
    }

    pub(super) fn urgency(&self, id: u64) -> Option<u8> {
        if self.held == 0 {
            return None;
        }
        let page = &self.pages[*self.index.get(&(id & !63))?];
        let bit = id & 63;
        if (page.lanes[0] | page.lanes[1]) & (1u64 << bit) == 0 {
            return None;
        }
        let WaitingRequest::Code2Ladder { urgency } = page.requests[bit as usize] else {
            unreachable!("only re-paths enter the first two lanes");
        };
        Some(urgency)
    }

    pub(super) fn len(&self) -> usize {
        self.held
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u64, u8)> + '_ {
        self.ordered.iter().flat_map(|&(base, i)| {
            let page = &self.pages[i];
            page.bits(base, page.lanes[0] | page.lanes[1])
                .filter_map(|pair| super::code2_urgency(&pair))
        })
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
        let mut dispatch = Self::default();
        for (id, urgency) in BTreeMap::<u64, u8>::deserialize(deserializer)? {
            dispatch
                .page_mut(id & !63)
                .register((id & 63) as usize, WaitingRequest::Code2Ladder { urgency });
            dispatch.held += 1;
        }
        Ok(dispatch)
    }
}
