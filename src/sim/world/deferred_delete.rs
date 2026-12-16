// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! One ordered queue for all deferred deletions. The drain removes every
//! occurrence of the chosen ticket before its destructor runs, then visits
//! the same logical index. Destructors can append and remove more work.

use crate::util::lookup_hash::LookupMap;
use serde::{Deserialize, Serialize};
use std::hash::Hash;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DeferredDeleteTicket {
    Object(u64),
    Overlay(u64),
    Tag(usize),
    Trigger(usize),
    DiskLaser(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    ticket: DeferredDeleteTicket,
    // Duplicate tickets form a backward chain in storage order.
    previous: Option<usize>,
}

/// Number of live entries strictly before the next physical position.
/// Removing an earlier ticket changes the rank without moving the cursor.
#[derive(Clone, Copy, Debug, Default)]
struct Cursor {
    position: usize,
    rank: usize,
}

#[derive(Debug, Clone, Default)]
pub struct DeferredDeleteQueue {
    entries: Vec<Option<Pending>>,
    last: LookupMap<DeferredDeleteTicket, usize>,
    live: usize,
    cursor: Cursor,
}

impl DeferredDeleteQueue {
    pub(crate) fn queue_object(&mut self, id: u64) {
        self.append(DeferredDeleteTicket::Object(id));
    }
    pub(crate) fn queue_tag(&mut self, id: usize) {
        self.append(DeferredDeleteTicket::Tag(id));
    }
    pub(crate) fn queue_trigger(&mut self, id: usize) {
        self.append(DeferredDeleteTicket::Trigger(id));
    }
    pub(super) fn queue_disk_laser(&mut self, id: u64) {
        self.append(DeferredDeleteTicket::DiskLaser(id));
    }
    pub(crate) fn queue_overlay(&mut self, id: u64) -> Result<(), ()> {
        self.entries.try_reserve(1).map_err(|_| ())?;
        self.last.try_reserve(1).map_err(|_| ())?;
        self.append(DeferredDeleteTicket::Overlay(id));
        Ok(())
    }
    pub fn contains_object(&self, id: &u64) -> bool {
        self.last.contains_key(&DeferredDeleteTicket::Object(*id))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn contains_overlay(&self, id: u64) -> bool {
        self.last.contains_key(&DeferredDeleteTicket::Overlay(id))
    }
    pub(crate) fn remove_object(&mut self, id: u64) {
        self.remove(DeferredDeleteTicket::Object(id));
    }
    pub(super) fn remove(&mut self, ticket: DeferredDeleteTicket) {
        let mut at = self.last.remove(&ticket);
        while let Some(i) = at {
            let removed = self.entries[i].take().expect("a queued ticket is present");
            debug_assert_eq!(removed.ticket, ticket);
            at = removed.previous;
            self.live -= 1;
            if i < self.cursor.position {
                self.cursor.rank -= 1;
            }
        }
    }

    /// The drain advances monotonically. A saved continuation can instead
    /// start at any live index, as can a new scan after an interruption.
    pub(super) fn ticket(&mut self, index: usize) -> Option<DeferredDeleteTicket> {
        if index < self.cursor.rank {
            self.cursor = Cursor::default();
        }
        while let Some(entry) = self.entries.get(self.cursor.position) {
            if let Some(item) = entry {
                if self.cursor.rank == index {
                    return Some(item.ticket);
                }
                self.cursor.rank += 1;
            }
            self.cursor.position += 1;
        }
        None
    }

    pub fn len(&self) -> usize {
        self.live
    }
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }
    pub fn retained_tickets(&self) -> impl Iterator<Item = DeferredDeleteTicket> + '_ {
        self.entries.iter().flatten().map(|item| item.ticket)
    }
    pub fn object_tickets(&self) -> impl Iterator<Item = u64> + '_ {
        self.retained_tickets().filter_map(|ticket| match ticket {
            DeferredDeleteTicket::Object(id) => Some(id),
            _ => None,
        })
    }
    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        self.live.hash(hasher);
        for ticket in self.retained_tickets() {
            // Preserve the established object-only fold. Non-Object tickets
            // carry an explicit family marker before their retained identity.
            match ticket {
                DeferredDeleteTicket::Object(id) => id.hash(hasher),
                _ => {
                    "AbstractDeferredTicket".hash(hasher);
                    ticket.hash(hasher);
                }
            }
        }
    }
    fn append(&mut self, ticket: DeferredDeleteTicket) {
        let previous = self.last.insert(ticket, self.entries.len());
        self.entries.push(Some(Pending { ticket, previous }));
        self.live += 1;
    }

    /// Compact only after callbacks can no longer observe the drain cursor.
    pub(super) fn finish_drain(&mut self) {
        self.cursor = Cursor::default();
        if self.entries.len() != self.live {
            self.entries.retain(Option::is_some);
            self.reindex();
        }
    }

    fn reindex(&mut self) {
        self.last.clear();
        for (i, pending) in self.entries.iter_mut().enumerate() {
            if let Some(item) = pending {
                item.previous = self.last.insert(item.ticket, i);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn tickets_for_test(&self) -> Vec<DeferredDeleteTicket> {
        self.retained_tickets().collect()
    }
    /// Check every derived index against the sole serialized order source.
    /// Native history tests call this before and after every saved boundary.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn assert_consistent_for_test(&self) {
        let mut check = self.clone();
        check.reindex();
        assert_eq!(self.last, check.last);
        assert_eq!(self.entries, check.entries);
        assert_eq!(self.live, self.retained_tickets().count());
        assert_eq!(
            self.cursor.rank,
            self.entries[..self.cursor.position]
                .iter()
                .flatten()
                .count()
        );
        for (index, ticket) in self.retained_tickets().enumerate() {
            assert_eq!(check.ticket(index), Some(ticket));
        }
        assert_eq!(check.ticket(self.live), None);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn object_ids(&self) -> Vec<u64> {
        self.object_tickets().collect()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn overlay_count(&self) -> usize {
        self.retained_tickets()
            .filter(|ticket| matches!(ticket, DeferredDeleteTicket::Overlay(_)))
            .count()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn clear_for_test(&mut self) {
        *self = Self::default();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn remove_ticket_for_test(&mut self, ticket: DeferredDeleteTicket) {
        self.remove(ticket);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn swap_for_test(&mut self, a: usize, b: usize) {
        self.finish_drain();
        self.entries.swap(a, b);
        self.reindex();
    }
}

impl PartialEq for DeferredDeleteQueue {
    fn eq(&self, other: &Self) -> bool {
        self.retained_tickets().eq(other.retained_tickets())
    }
}
impl Eq for DeferredDeleteQueue {}

impl Serialize for DeferredDeleteQueue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.live))?;
        for ticket in self.retained_tickets() {
            seq.serialize_element(&ticket)?;
        }
        seq.end()
    }
}
impl<'de> Deserialize<'de> for DeferredDeleteQueue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let tickets = Vec::<DeferredDeleteTicket>::deserialize(deserializer)?;
        let mut queue = Self::default();
        queue.entries.reserve(tickets.len());
        for ticket in tickets {
            queue.append(ticket);
        }
        Ok(queue)
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::util::save_codec;
    use DeferredDeleteTicket::*;

    #[test]
    fn cursor_tracks_earlier_removals_repeated_tickets_and_resume() {
        let mut queue = DeferredDeleteQueue::default();
        let initial = [
            Object(9),
            Tag(1),
            Object(9),
            Overlay(2),
            Trigger(1),
            Tag(1),
            DiskLaser(7),
        ];
        for ticket in initial {
            queue.append(ticket);
        }
        assert_eq!(queue.ticket(3), Some(Overlay(2)));
        queue.remove(Overlay(2));
        // A callback clears two earlier objects and adds a different one.
        queue.remove(Object(9));
        queue.append(Object(8));
        assert_eq!(queue.ticket(3), Some(DiskLaser(7)));
        queue.remove(Tag(1));
        assert_eq!(queue.ticket(3), None);
        queue.assert_consistent_for_test();
        queue.append(Object(9));
        assert_eq!(queue.ticket(3), Some(Object(9)));
        assert_eq!(queue.ticket(0), Some(Trigger(1)));

        let retained = [Trigger(1), DiskLaser(7), Object(8), Object(9)];
        let saved = save_codec::serialize(&queue).unwrap();
        assert_eq!(saved, save_codec::serialize(&retained.to_vec()).unwrap());
        let mut loaded: DeferredDeleteQueue = save_codec::deserialize(&saved).unwrap();
        assert_eq!(loaded.ticket(2), Some(Object(8)));
        queue.finish_drain();
        assert_eq!(queue.ticket(2), loaded.ticket(2));
        assert_eq!(queue, loaded);
    }

    #[test]
    fn mixed_operations_observe_the_same_live_indices_as_a_dense_vector() {
        let mut queue = DeferredDeleteQueue::default();
        let mut expected = Vec::new();
        let mut seed = 907u32;
        for i in 0..4096 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let id = u64::from((seed >> 14) % 97);
            let ticket = if id % 3 == 0 {
                DiskLaser(id)
            } else {
                Object(id)
            };
            if seed >> 31 == 0 {
                queue.append(ticket);
                expected.push(ticket);
            } else {
                queue.remove(ticket);
                expected.retain(|&t| t != ticket);
            }
            if i % 127 == 0 {
                queue.finish_drain();
            }
            if i % 397 == 0 {
                queue.assert_consistent_for_test();
                let bytes = save_codec::serialize(&queue).unwrap();
                queue = save_codec::deserialize(&bytes).unwrap();
            }
            let at = (seed as usize) % (expected.len() + 1);
            assert_eq!(queue.ticket(at), expected.get(at).copied());
            assert_eq!(queue.len(), expected.len());
        }
    }
}
