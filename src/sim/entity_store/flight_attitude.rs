// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The flight-attitude column: the approach pitch of `FlightAttitude`,
//! kept in `Columns.flight_attitude` beside the records, not in
//! `Attachments`.
//!
//! It is a dense value column. `LEVEL` (pitch 0) is a real value, not
//! absence: storage never gates on `blocks_landing()` / `is_level()`.
//! `insert` installs `LEVEL` and a load transfers the wire's value by
//! move. Reads clone the 4-byte value (`FlightAttitude` is not `Copy`)
//! and never wake, allocate or touch the logs.
//!
//! `approach_flight_attitude` and `settle_flight_attitude` go through
//! `prepare_actor_edit` unconditionally, like the old `hot_slot_mut` /
//! `get_mut` hand-outs, then lend the row to the pure `approach` /
//! `settle` — a write that leaves the pitch unchanged still wakes.
//! There is deliberately no `flight_attitude_mut` hand-out: a generic
//! `&mut FlightAttitude` would let a caller write pitch without
//! `prepare_actor_edit`.

use super::{EntitySlot, EntityStore};
use crate::sim::movement::fly_height::FlightAttitude;
use crate::util::fixed_math::SimFixed;

impl EntityStore {
    /// `stable_id`'s flight attitude, `LEVEL` when the id is absent.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn flight_attitude(&self, id: u64) -> FlightAttitude {
        let Some(index) = self.slot(id) else {
            return FlightAttitude::LEVEL;
        };
        self.cols.flight_attitude[index].clone()
    }

    /// The flight attitude at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn flight_attitude_at(&self, slot: EntitySlot) -> FlightAttitude {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.flight_attitude[slot.index()].clone()
    }

    /// Fly approach. `prepare_actor_edit` unconditionally (absent id:
    /// no wake, returns `false`), then the pure `approach` on the row.
    /// Wakes even when `approach` early-returns (`distance >= slowdown`
    /// or `slowdown <= 0`) or leaves the pitch unchanged.
    pub fn approach_flight_attitude(
        &mut self,
        id: u64,
        distance: i32,
        slowdown: i32,
        angle: SimFixed,
    ) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.flight_attitude[slot].approach(distance, slowdown, angle);
        true
    }

    /// Landing settle. `prepare_actor_edit` unconditionally (absent
    /// id: no wake, returns `false`), then the pure `settle` on the
    /// row. Wakes even when the row is at `LEVEL` (settle is a no-op).
    /// Returns `true` iff the id was present.
    pub fn settle_flight_attitude(&mut self, id: u64) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.flight_attitude[slot].settle();
        true
    }

    /// Replace `id`'s flight-attitude row (fixtures only; no production
    /// analogue). `false` when the id is absent. Does not wake or touch
    /// the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_flight_attitude_for_test(&mut self, id: u64, attitude: FlightAttitude) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.flight_attitude[slot] = attitude;
        true
    }
}
