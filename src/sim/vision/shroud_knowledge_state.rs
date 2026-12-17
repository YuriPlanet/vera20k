//! State that `vision::shroud_knowledge` owns.

use serde::{Deserialize, Serialize};

/// One retained native Type Sight integer, initialized by the existing
/// production type reader. Exact zero and effective/clamped range are queries
/// of this authority, never independently stored facts. Re-entry and
/// snapshots retain the raw value (`InfantryUnlimbo51E0EF`,70AF87).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightFacts {
    range: i32,
}

impl SightFacts {
    /// Synthetic constructor prior; production stamps the actual type value.
    pub const fn new(range: u16) -> Self {
        Self {
            range: range as i32,
        }
    }

    /// The raw signed type Sight value in cells.
    pub const fn range(self) -> i32 {
        self.range
    }

    /// The type's `Sight=` is exactly 0.
    pub const fn is_zero(self) -> bool {
        self.range == 0
    }

    /// Construction's existing native-reader Type Sight value.
    pub fn stamp_type_sight(&mut self, sight: i32) {
        self.range = sight;
    }

    /// Install a fixture's range.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_vision_range_for_test(&mut self, range: u16) {
        self.range = i32::from(range);
    }
}
