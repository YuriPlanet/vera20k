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
    pub const fn for_test(
        turn_index: i32,
        cursor: i32,
        reversed: bool,
        residual: i32,
    ) -> Self {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackFamily {
    Drive,
    Ship,
}

impl TrackFamily {
    pub fn from_kind(kind: crate::rules::locomotor_type::LocomotorKind) -> Option<Self> {
        match kind {
            crate::rules::locomotor_type::LocomotorKind::Drive => Some(Self::Drive),
            crate::rules::locomotor_type::LocomotorKind::Ship => Some(Self::Ship),
            _ => None,
        }
    }
}

/// Owned admission handoff to track processing.
#[derive(Debug, Clone, Copy)]
pub struct TrackInvocation {
    pub entity_id: u64,
    pub family: TrackFamily,
    pub active_gate: bool,
    pub retry: bool,
}

pub fn invocation_budget(current_speed: i32, residual: i32, retry: bool) -> i32 {
    residual.wrapping_add(if retry { 0 } else { current_speed })
}

impl TrackInvocation {
    pub fn after_process_movement(entity_id: u64, family: TrackFamily) -> Self {
        Self {
            entity_id,
            family,
            active_gate: false,
            retry: false,
        }
    }
}
