// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Touch logs: which stored objects were handed out mutably since a reader
//! last looked.
//!
//! Each derived view owns one independent log. Mutable access can
//! over-report. It may never omit a changed object. An empty or cloned
//! store starts with a full refresh. Logs are neither saved nor hashed.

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

/// The IDs a single reader must refresh. Taking them starts a new list.
#[derive(Debug)]
pub struct TouchLog {
    pending: Touched,
    /// Last position of a slot's ID in the pending list. A hint can outlive
    /// its list or its occupant. It only suppresses an ID proven to be in
    /// the current list, so no generation or table clear is needed.
    positions: Vec<u32>,
}

impl TouchLog {
    #[inline]
    pub fn note(&mut self, id: u64, stored: usize) {
        self.record(id, None, stored);
    }

    #[inline]
    pub fn note_at(&mut self, id: u64, slot: usize, stored: usize) {
        self.record(id, Some(slot), stored);
    }

    #[inline]
    fn record(&mut self, id: u64, slot: Option<usize>, stored: usize) {
        let Touched::Ids(ids) = &mut self.pending else {
            return;
        };
        if ids.last() == Some(&id) {
            return;
        }
        if let Some(slot) = slot {
            if self.positions.len() <= slot {
                self.positions.resize(slot + 1, 0);
            }
            let position = &mut self.positions[slot];
            if ids.get(*position as usize) == Some(&id) {
                return;
            }
            *position = ids.len() as u32;
        }
        // Repeated churn between reads must not grow the log without bound.
        if ids.len() > stored.saturating_mul(4).saturating_add(4096) {
            self.note_all();
        } else {
            ids.push(id);
        }
    }

    #[inline]
    pub fn note_all(&mut self) {
        self.pending = Touched::All;
    }

    #[inline]
    pub fn take(&mut self) -> Touched {
        std::mem::replace(&mut self.pending, Touched::Ids(Vec::new()))
    }
}

impl Default for TouchLog {
    fn default() -> Self {
        Self {
            pending: Touched::All,
            positions: Vec::new(),
        }
    }
}

impl Clone for TouchLog {
    fn clone(&self) -> Self {
        Self::default()
    }
}

// Derived work never affects equality of the owning stores.
impl PartialEq for TouchLog {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for TouchLog {}

#[cfg(all(test, tests_sim_storage))]
mod tests {
    use super::*;

    #[test]
    fn stale_positions_never_hide_writes_after_take_or_slot_reuse() {
        let mut log = TouchLog::default();
        assert_eq!(log.take(), Touched::All);
        for id in [9, 0, u64::MAX] {
            log.note_at(id, 12, 4);
            log.note_at(3, 5, 4);
            log.note_at(id, 12, 4);
            assert_eq!(log.take(), Touched::Ids(vec![id, 3]));
            log.note_at(3, 5, 4);
            log.note_at(8, 12, 4);
            log.note_at(id, 12, 4);
            assert_eq!(log.take(), Touched::Ids(vec![3, 8, id]));
        }
        log.note_at(9, 12, 4);
        assert_eq!(log.clone().take(), Touched::All);
        assert_eq!(log.take(), Touched::Ids(vec![9]));
    }

    #[test]
    fn full_rebuild_discards_ids_and_incremental_logging_resumes_after_take() {
        let mut logs = TouchLog::default();
        logs.take();
        for id in 0..5000 {
            logs.note(id, 1);
        }
        assert_eq!(logs.take(), Touched::All);
        logs.note(9, 1);
        logs.note(9, 1);
        assert_eq!(logs.take(), Touched::Ids(vec![9]));
        logs.note(4, 1);
        logs.note_all();
        logs.note(8, 1);
        assert_eq!(logs.take(), Touched::All);
    }
}
