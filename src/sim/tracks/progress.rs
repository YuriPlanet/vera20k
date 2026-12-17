// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Retained Drive/Ship track selector, cursor, short-track flag, and residual state.

/// Retained per-locomotor track selector, cursor, short-track choice, and residual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TrackProgress {
    turn_index: i32,
    cursor: i32,
    reversed: bool,
    residual: i32,
}

impl TrackProgress {
    #[cfg(any(test, feature = "test-support"))]
    pub const fn for_test(turn_index: i32, cursor: i32, reversed: bool, residual: i32) -> Self {
        Self {
            turn_index,
            cursor,
            reversed,
            residual,
        }
    }

    pub const fn turn_index(&self) -> i32 {
        self.turn_index
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_turn_index(&mut self, turn_index: i32) {
        self.turn_index = turn_index;
    }

    pub const fn cursor(&self) -> i32 {
        self.cursor
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cursor(&mut self, cursor: i32) {
        self.cursor = cursor;
    }

    pub const fn reversed(&self) -> bool {
        self.reversed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_reversed(&mut self, reversed: bool) {
        self.reversed = reversed;
    }

    pub const fn residual(&self) -> i32 {
        self.residual
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_residual(&mut self, residual: i32) {
        self.residual = residual;
    }

    /// Publish a fresh selector with the short-track flag cleared.
    pub fn select_fresh(&mut self, turn_index: usize) {
        assert!(
            turn_index < 64,
            "a fresh selector is one of the 64 from/to entries"
        );
        self.turn_index = turn_index as i32;
        self.reversed = false;
    }

    /// Zero the cursor on fresh track acceptance.
    pub fn accept_fresh(&mut self) {
        self.cursor = 0;
    }

    /// Install a forced track selector and zero cursor while keeping short-track and residual.
    pub fn select_forced(&mut self, turn_index: i32) {
        self.turn_index = turn_index;
        self.cursor = 0;
    }

    /// Install a chained track selector and entry cursor with short-track cleared.
    pub fn install_chain_entry(&mut self, turn_index: i32, entry_index: u16) {
        self.turn_index = turn_index;
        self.cursor = i32::from(entry_index) - 1;
        self.reversed = false;
    }

    /// Clear selector to -1 and cursor to 0 while preserving short-track and residual.
    pub fn clear_selector(&mut self) {
        self.turn_index = -1;
        self.cursor = 0;
    }

    /// Set selector to -1 while keeping cursor.
    pub fn retire_selector(&mut self) {
        self.turn_index = -1;
    }

    /// Zero residual when track gates refuse before consuming budget.
    pub fn clear_residual(&mut self) {
        self.residual = 0;
    }

    /// Store the remaining budget as residual after consuming track points.
    pub fn store_residual(&mut self, residual: i32) {
        self.residual = residual;
    }

    /// Advance cursor by one step after paying a track point.
    pub fn advance_cursor(&mut self) {
        self.cursor = self.cursor.wrapping_add(1);
    }

    /// Mark whether the short track variant is active.
    pub fn mark_short_track(&mut self, reversed: bool) {
        self.reversed = reversed;
    }
}

impl Default for TrackProgress {
    fn default() -> Self {
        Self {
            turn_index: -1,
            cursor: -1,
            reversed: false,
            residual: 0,
        }
    }
}

#[cfg(all(test, tests_sim_tracks))]
mod tests {
    use super::*;

    #[test]
    fn cursor_transitions_preserve_short_choice_and_residual_until_their_own_reset() {
        let mut p = TrackProgress::for_test(1, 25, true, 6);
        p.select_forced(69);
        assert_eq!(p, TrackProgress::for_test(69, 0, true, 6));
        p.install_chain_entry(1, 12);
        assert_eq!(p, TrackProgress::for_test(1, 11, false, 6));
        p.advance_cursor();
        p.retire_selector();
        assert_eq!(p, TrackProgress::for_test(-1, 12, false, 6));
        p.select_fresh(3);
        assert_eq!(p.cursor(), 12);
        p.accept_fresh();
        let data = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<TrackProgress>(&data).unwrap(), p);
        assert_eq!(p, TrackProgress::for_test(3, 0, false, 6));
    }
}
