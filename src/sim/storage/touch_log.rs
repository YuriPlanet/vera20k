// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Touch logs: which stored objects were handed out mutably since a reader
//! last looked.
//!
//! A store that routes every `&mut` to its objects through itself notes each
//! hand-out, so a product derived from those objects (the movement pass's
//! blocker plane, the pointer-expiry listener index) re-derives only what was
//! noted instead of walking the world. A log records the hand-out, not a
//! change, so it over-reports, which is harmless. Transient: never saved,
//! never hashed, and no simulation result reads it.
//!
//! A store may also keep a narrower log of the same kind, noted only where
//! one kind of fact is written: the entity and anim stores' look logs, which
//! the presentation's atlas check reads (`Simulation::take_looks`). A reader
//! whose product reads only some objects may narrow its own log to them
//! (`TouchLogs::set_narrow`): the blocker plane, while only buildings are its
//! sources.

/// What a reader takes from a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touched {
    /// Anything may have changed: rebuild from the store.
    All,
    /// Only these ids (unsorted, repeats possible).
    Ids(Vec<u64>),
}

impl Touched {
    /// Fold a later take into this one, as if both had been one take.
    #[inline]
    pub fn absorb(&mut self, later: Touched) {
        match (&mut *self, later) {
            (Touched::All, _) => {}
            (this, Touched::All) => *this = Touched::All,
            (Touched::Ids(ids), Touched::Ids(more)) => ids.extend(more),
        }
    }
}

/// One reader's log.
#[derive(Debug)]
struct TouchLog {
    /// Only a reader that has taken a full rebuild can use incremental IDs.
    pending: Touched,
    /// Suppress broad hand-outs for readers that derive nothing from them.
    narrow: bool,
    /// For a store that notes by slot ([`TouchLogs::note_kind_at`]): each
    /// slot's last id logged from it and the take that was in, so a
    /// slot's repeated hand-outs of one id are logged once per take. An
    /// insert, a removal or a slot move can log the id again, which readers
    /// take as they took repeats. Slots may move, so an entry speaks only for
    /// its own id.
    logged_at: Vec<(u64, u32)>,
    /// The take the log is filling, from 1; entries of earlier ones are
    /// stale.
    take: u32,
}

impl TouchLog {
    /// A log that reports everything, for a store nothing has been derived
    /// from yet.
    fn everything() -> Self {
        Self {
            pending: Touched::All,
            narrow: false,
            logged_at: Vec::new(),
            take: 1,
        }
    }

    fn note(&mut self, id: u64, slot: Option<usize>, broad: bool, stored: usize) {
        let Touched::Ids(ids) = &mut self.pending else {
            return;
        };
        if (broad && self.narrow) || ids.last() == Some(&id) {
            return;
        }
        if let Some(slot) = slot {
            if self.logged_at.len() <= slot {
                self.logged_at.resize(slot + 1, (0, 0));
            }
            let stamp = &mut self.logged_at[slot];
            if *stamp == (id, self.take) {
                return;
            }
            *stamp = (id, self.take);
        }
        // Bound memory if a reader stops taking the log for a long time.
        if ids.len() > stored.saturating_mul(4).saturating_add(4096) {
            self.pending = Touched::All;
        } else {
            ids.push(id);
        }
    }

    fn take(&mut self) -> Touched {
        // A new take, which no entry has logged in yet.
        self.take = self.take.wrapping_add(1);
        if self.take == 0 {
            self.logged_at.clear();
            self.take = 1;
        }
        std::mem::replace(&mut self.pending, Touched::Ids(Vec::new()))
    }
}

/// A store's touch logs, one per reader, noted together. The store holds it
/// as a field it can derive through: a default, cloned or deserialized copy
/// reports everything (whatever was derived from the original says nothing
/// certain about the copy's future), and two copies compare equal (a log is
/// no simulation state).
#[derive(Debug)]
pub struct TouchLogs<const N: usize> {
    logs: [TouchLog; N],
    /// Every hand-out so far, for test checks that a pass handed nothing out.
    #[cfg(any(test, feature = "test-support"))]
    hand_outs: u64,
}

impl<const N: usize> TouchLogs<N> {
    /// Logs that report everything, for a store nothing has been derived
    /// from yet.
    #[inline]
    pub fn everything() -> Self {
        Self {
            logs: std::array::from_fn(|_| TouchLog::everything()),
            #[cfg(any(test, feature = "test-support"))]
            hand_outs: 0,
        }
    }

    #[inline]
    fn on_hand_out(&mut self) -> &mut [TouchLog; N] {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.hand_outs += 1;
        }
        &mut self.logs
    }

    /// Note a mutable hand-out from a store with no stable slots.
    #[inline]
    pub fn note(&mut self, id: u64, stored: usize) {
        for log in self.on_hand_out() {
            log.note(id, None, false, stored);
        }
    }

    /// A slot lets each reader skip repeated hand-outs of the same object.
    /// Narrow readers also skip broad objects, such as mobile entities for a
    /// building-only index.
    #[inline]
    pub fn note_kind_at(&mut self, id: u64, slot: usize, broad: bool, stored: usize) {
        for log in self.on_hand_out() {
            log.note(id, Some(slot), broad, stored);
        }
    }

    /// [`Self::note_kind_at`] for a single reader, when the caller guarantees
    /// no other reader's derived state changes (for example pure movement or
    /// facing commits that never write any pointer-expiry id).
    #[inline]
    pub fn note_reader_kind_at(
        &mut self,
        reader: usize,
        id: u64,
        slot: usize,
        broad: bool,
        stored: usize,
    ) {
        self.on_hand_out()[reader].note(id, Some(slot), broad, stored);
    }

    /// Whether reader `reader`'s log leaves out broad ids from now on. Only
    /// a reader whose product reads no broad object may narrow its log, and
    /// it must widen it before deriving from one again: the ids noted while
    /// narrow name no broad object.
    #[inline]
    pub fn set_narrow(&mut self, reader: usize, narrow: bool) {
        self.logs[reader].narrow = narrow;
    }

    /// Note that every object may have changed.
    #[inline]
    pub fn note_all(&mut self) {
        for log in self.on_hand_out() {
            log.pending = Touched::All;
        }
    }

    /// Take reader `reader`'s log, leaving it empty.
    #[inline]
    pub fn take(&mut self, reader: usize) -> Touched {
        self.logs[reader].take()
    }

    /// How many mutable hand-outs the store has made (test builds only).
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn hand_outs(&self) -> u64 {
        self.hand_outs
    }
}

impl<const N: usize> Default for TouchLogs<N> {
    fn default() -> Self {
        Self::everything()
    }
}

impl<const N: usize> Clone for TouchLogs<N> {
    fn clone(&self) -> Self {
        Self::everything()
    }
}

impl<const N: usize> PartialEq for TouchLogs<N> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<const N: usize> Eq for TouchLogs<N> {}

#[cfg(all(test, tests_sim_storage))]
mod tests {
    use super::*;

    #[test]
    fn readers_take_independently_and_reused_slots_record_the_new_id() {
        let mut logs = TouchLogs::<2>::default();
        for reader in 0..2 {
            assert_eq!(logs.take(reader), Touched::All);
        }
        logs.set_narrow(0, true);
        logs.note_kind_at(3, 0, true, 2);
        logs.note_kind_at(5, 1, false, 2);
        logs.note_kind_at(3, 0, true, 2);
        assert_eq!(logs.take(0), Touched::Ids(vec![5]));
        logs.set_narrow(0, false);
        logs.note_kind_at(3, 0, false, 2);
        logs.note_kind_at(9, 0, false, 2);
        logs.note_reader_kind_at(1, 7, 1, false, 2);
        assert_eq!(logs.take(0), Touched::Ids(vec![3, 9]));
        assert_eq!(logs.take(1), Touched::Ids(vec![3, 5, 9, 7]));
        assert_eq!(logs.hand_outs(), 6);
    }

    #[test]
    fn wraparound_cannot_hide_a_write_and_clones_start_with_a_rebuild() {
        let mut logs = TouchLogs::<1>::default();
        logs.take(0);
        logs.logs[0].take = u32::MAX;
        logs.logs[0].logged_at.push((9, 1));
        assert_eq!(logs.take(0), Touched::Ids(vec![]));
        logs.note_kind_at(9, 0, false, 1);
        assert_eq!(logs.clone().take(0), Touched::All);
        assert_eq!(logs.take(0), Touched::Ids(vec![9]));
    }

    #[test]
    fn full_rebuild_discards_ids_and_incremental_logging_resumes_after_take() {
        let mut logs = TouchLogs::<1>::default();
        logs.take(0);
        for id in 0..5000 {
            logs.note(id, 1);
        }
        assert_eq!(logs.take(0), Touched::All);
        logs.note(9, 1);
        logs.note(9, 1);
        assert_eq!(logs.take(0), Touched::Ids(vec![9]));
        logs.note(4, 1);
        logs.note_all();
        logs.note(8, 1);
        assert_eq!(logs.take(0), Touched::All);
    }
}
