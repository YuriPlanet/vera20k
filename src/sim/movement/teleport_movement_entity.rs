//! The GameEntity methods of `movement::teleport_movement`.

use super::GameEntity;
use crate::sim::movement::teleport_state::ChronoWarp;
use crate::sim::movement::teleport_state::TeleportState;

impl GameEntity {
    #[cfg(any(test, feature = "test-support"))]
    pub fn chrono_warp_for_test(&self) -> Option<&ChronoWarp> {
        self.chrono_warp()
    }

    /// The Chronosphere warp, on the active Teleport or one a Drive suspended:
    /// it holds the owner's `+0x271` and `+0x27C` whichever locomotor is active.
    pub fn chrono_warp(&self) -> Option<&ChronoWarp> {
        self.locomotor.as_ref()?.warp_teleport()?.chrono()
    }

    pub fn chrono_warp_mut(&mut self) -> Option<&mut ChronoWarp> {
        self.locomotor.as_mut()?.warp_teleport_mut()?.chrono_mut()
    }

    /// The warp on the active Teleport, whose Process runs its states: this
    /// Teleport's own state (`+0x38`, `0x0071935F`) or the owner's latch
    /// (`0x00719351`), which only the active warp Teleport holds.
    pub fn active_chrono_warp(&self) -> Option<&ChronoWarp> {
        self.locomotor.as_ref()?.teleport_runtime()?.chrono()
    }

    /// Techno `+0x27C`, the Chronosphere's warp latch.
    pub fn chrono_warp_latch(&self) -> bool {
        self.chrono_warp().is_some_and(ChronoWarp::latched)
    }

    /// View of the owned Teleport effect, including a suspended instance.
    /// Active locomotor queries and Process use only the active payload.
    pub fn teleport_state(&self) -> Option<&TeleportState> {
        self.locomotor.as_ref()?.teleport_effect_state()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn teleport_state_for_test_mut(&mut self) -> Option<&mut TeleportState> {
        self.locomotor
            .as_mut()?
            .teleport_instance_for_test_mut()?
            .warp_mut_for_test()
    }
}
