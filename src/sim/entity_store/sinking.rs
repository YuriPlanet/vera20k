// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The sinking column: the retained sinking lifetime and sound edge of
//! `SinkingState`, kept in `Columns.sinking` beside the records, not in
//! `Attachments`.
//!
//! It is a dense value column. `AFLOAT` (inactive, no edge seen, not ice)
//! is a real value, and a state with only the sound edge seen is distinct
//! from `AFLOAT`: storage never gates on `is_active()`. Reads never wake,
//! allocate or touch the logs.
//!
//! `begin_ship_sinking` is the fatal receiver's composite: exactly one
//! `prepare_actor_edit`, then the hot health/status writes and the sinking
//! `start()` on the same row. `start_sinking` and `start_ice_sinking` go
//! through `prepare_actor_edit` unconditionally, like the old `get_mut`
//! hand-outs. `note_sinking_sound_edge` is peek-gated: it reads
//! `sound_edge_pending()` first, and only a pending edge wakes once and
//! writes the captured `active`.

use super::{EntitySlot, EntityStore};
use crate::sim::world::sinking_state::SinkingState;

impl EntityStore {
    /// `stable_id`'s sinking state, `AFLOAT` when the id is absent. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn sinking(&self, id: u64) -> SinkingState {
        let Some(index) = self.slot(id) else {
            return SinkingState::AFLOAT;
        };
        self.cols.sinking[index]
    }

    /// The sinking state at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn sinking_at(&self, slot: EntitySlot) -> SinkingState {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.sinking[slot.index()]
    }

    /// Whether `stable_id` is sinking. `AFLOAT` when absent. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn sinking_is_active(&self, id: u64) -> bool {
        self.sinking(id).is_active()
    }

    /// Whether the actor at a live `slot` is sinking. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn sinking_is_active_at(&self, slot: EntitySlot) -> bool {
        self.sinking_at(slot).is_active()
    }

    /// Whether `stable_id` has an unobserved sinking sound edge. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn sinking_sound_edge_pending(&self, id: u64) -> bool {
        self.sinking(id).sound_edge_pending()
    }

    /// Whether the actor at a live `slot` has an unobserved sinking sound
    /// edge. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn sinking_sound_edge_pending_at(&self, slot: EntitySlot) -> bool {
        self.sinking_at(slot).sound_edge_pending()
    }

    /// Fatal-receiver sinking (`Unit737E43..737E58`): restore Health 1 and
    /// Alive, then raise the sinking latch, through exactly one
    /// `prepare_actor_edit`. `false` when the id is absent (no wake).
    pub fn begin_ship_sinking(&mut self, id: u64) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.hot.health_mut(slot).set(1);
        self.cols.hot.status_mut(slot).lifecycle_mut().restore_alive();
        self.cols.sinking[slot].start();
        true
    }

    /// Living, still-marked sinking (`PostWarpValidation`, Squid culling):
    /// raise the sinking latch through `prepare_actor_edit`
    /// unconditionally. `false` when the id is absent (no wake).
    pub fn start_sinking(&mut self, id: u64) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.sinking[slot].start();
        true
    }

    /// Sinking through broken ice: raise the sinking latch with the ice
    /// flag through `prepare_actor_edit` unconditionally. `false` when
    /// the id is absent (no wake).
    pub fn start_ice_sinking(&mut self, id: u64) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.sinking[slot].start_on_ice();
        true
    }

    /// Latch the sinking sound edge for `id` with the captured `active`
    /// value. Peek-gated: a row with no pending edge wakes nothing and
    /// returns `false`. A pending edge wakes once, writes the captured
    /// value, and returns `true`. Absent ids return `false` and wake
    /// nothing.
    pub fn note_sinking_sound_edge(&mut self, id: u64, active: bool) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        if !self.cols.sinking[slot].sound_edge_pending() {
            return false;
        }
        self.prepare_actor_edit(id, slot);
        self.cols.sinking[slot].note_sound_edge(active);
        true
    }

    /// Replace `id`'s sinking row with `state` (fixtures only; no
    /// production analogue). `false` when the id is absent. Does not
    /// wake or touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sinking_for_test(&mut self, id: u64, state: SinkingState) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.sinking[slot] = state;
        true
    }
}
