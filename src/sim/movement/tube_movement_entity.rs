//! The GameEntity methods of `movement::tube_movement`.

use super::GameEntity;
use crate::sim::movement::state::LowBridgeTubeMovementState;

impl GameEntity {
    /// Unit AI 7363A4 and Infantry AI 51BAB8 require a nonnegative signed
    /// byte to run TubeMovement. GetDestinationCoords 4DBDF7 and
    /// ShouldBeOnBridge 4DDC40 use the same gate.
    pub fn active_tube(&self) -> Option<&LowBridgeTubeMovementState> {
        self.low_bridge_tube_state()
            .filter(|state| state.tube_id().0 <= i8::MAX as u16)
    }
}
