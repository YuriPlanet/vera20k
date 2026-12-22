//! State that `house_tracking::phobos` owns.

use serde::{Deserialize, Serialize};

/// TechnoExt::HasBeenPlacedOnMap, written by the Unlimbo hook at 0x006F6D85.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PhobosPlacement {
    has_been_placed: bool,
}

impl PhobosPlacement {
    /// The Unlimbo hook (`0x006F6D85`) marks the object placed.
    pub fn place(&mut self) {
        self.has_been_placed = true;
    }

    /// `has_been_placed`.
    pub fn has_been_placed(&self) -> bool {
        self.has_been_placed
    }
}
