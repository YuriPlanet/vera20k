//! State that `house_tracking` owns.

use serde::{Deserialize, Serialize};

/// The two object-owned latches that gate an Infantry's `HouseClass+0x2F4`
/// total. Add_Tracking sets `counted_infantry_total` only when both bytes are
/// clear; Remove_Tracking tests and clears it. InfantryAbsorb entry can clear
/// the count latch while the passenger remains in its per-type `+0x5528`
/// count; any successful reveal from an absorber, SpawnSurvivors or Selling
/// may restore it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InfantryTrackingLatches {
    /// Techno `+0x438`: Add/Remove_Tracking's once-counted total latch.
    counted_infantry_total: bool,
    /// Techno `+0x439`: Add_Tracking skips the total arm while set.
    skip_infantry_total_on_add: bool,
}

impl InfantryTrackingLatches {
    /// Add_Tracking `0x004FF81A..0x004FF83B` increments the house total and
    /// sets `+0x438` only when both latches are clear.
    pub fn add_total(&mut self) -> bool {
        if self.counted_infantry_total || self.skip_infantry_total_on_add {
            return false;
        }
        self.counted_infantry_total = true;
        true
    }

    /// Remove_Tracking `0x004FF636..0x004FF64D` subtracts only when `+0x438`
    /// is set, then clears it.
    pub fn remove_total(&mut self) -> bool {
        let counted = self.counted_infantry_total;
        self.counted_infantry_total = false;
        counted
    }

    /// Infantry::PerCellProcess stores `+0x439` immediately before the
    /// absorber's Limbo (`0x0051A2ED..0x0051A316`).
    pub fn enter_absorber(&mut self, absorbed: bool) {
        self.skip_infantry_total_on_add = absorbed;
    }

    pub fn restore_absorbed(&mut self) -> bool {
        self.skip_infantry_total_on_add = false;
        if self.counted_infantry_total {
            false
        } else {
            self.counted_infantry_total = true;
            true
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_counted(&self) -> bool {
        self.counted_infantry_total
    }

    /// Techno `+0x439`: `Add_Tracking` skips the total arm while set.
    pub fn is_absorbed(&self) -> bool {
        self.skip_infantry_total_on_add
    }
}
