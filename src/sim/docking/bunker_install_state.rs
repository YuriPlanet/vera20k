//! State that `docking::bunker_install` owns.

use serde::{Deserialize, Serialize};

/// Install progress for a tank bunker: UpdateBunker's `+0x718`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BunkerState {
    /// State 0: wait for contact zero to stop in a bunker cell.
    #[default]
    Idle,
    /// State 1: waiting for the occupy cells to clear, then face the building.
    ClearWait,
    /// State 2: turning the unit to face the building.
    TurnToBuilding,
    /// State 3: force-track sub-cell step onto the foundation centre in
    /// progress, until the unit stops in a bunker cell (`arrived_and_stopped`).
    TrackStep,
    /// State 4: turning the unit to South (desired body facing 0x8000).
    TurnSouth,
    /// State 5: walls raised; the next visit installs the unit.
    WallsUp,
    /// State 6: installed.
    Occupied,
}

/// Building-side bunker runtime. `Some(..)` on `Bunker=yes` buildings from spawn;
/// its presence is what marks an entity as a tank bunker (the radio bus routes on
/// `bunker_runtime.is_some()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct BunkerRuntime {
    state: BunkerState,
}

impl BunkerRuntime {
    /// UpdateBunker's install machine moves to `state` (`+0x718`).
    pub fn enter(&mut self, state: BunkerState) {
        self.state = state;
    }

    /// The install machine's state; production reads only the transitions.
    pub fn state(&self) -> BunkerState {
        self.state
    }

    /// Install state 5's end (`0x00459301..0x00459337`): the links are made,
    /// so the bunker is occupied and installs no one.
    pub fn occupy(&mut self) {
        self.state = BunkerState::Occupied;
    }

    /// Install a fixture's state.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_state_for_test(&mut self, state: BunkerState) {
        self.state = state;
    }

    /// An empty, idle bunker (seeded at spawn for `Bunker=yes` buildings).
    pub fn idle() -> Self {
        Self {
            state: BunkerState::Idle,
        }
    }
}
