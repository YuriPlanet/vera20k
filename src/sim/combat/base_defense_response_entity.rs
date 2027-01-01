//! The GameEntity methods of `combat::base_defense_response`.

use super::GameEntity;

impl GameEntity {
    /// `Techno+0x421`, RecruitableA.
    pub fn recruitable_a(&self) -> bool {
        self.seldom.base_defense_response.recruitable_a()
    }

    /// `Techno+0x422`, RecruitableB.
    pub fn recruitable_b(&self) -> bool {
        self.seldom.base_defense_response.recruitable_b()
    }
}
