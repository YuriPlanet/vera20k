//! The GameEntity methods of `building_power`.

use super::GameEntity;
use crate::sim::building_power_state::OnlineLatch;

impl GameEntity {
    /// Building+660, read by4555D0/44E88F/508EA3/50B020 and factory queries.
    pub fn building_online(&self) -> bool {
        self.building.building_online.online() == OnlineLatch::Online
    }

    /// Whether the building online latch is the irreversible `Derelict` state.
    pub fn building_derelict(&self) -> bool {
        self.building.building_online.is_derelict()
    }

    /// Ares BuildingExt `TogglePower_HasPower` (`+0x51`) clear: the last
    /// GoOffline is still in force. TechnoClass_DrawExtras_PowerOff
    /// (10049FE0, hook `0x6F526C`) draws the power-off marker from it.
    pub fn ares_toggled_off(&self) -> bool {
        self.building.building_online.ares_toggled_off()
    }

    /// Phobos `TechnoExt::IsActive` (`src/Ext/Techno/Body.cpp`) plus the power
    /// plant enhancer loops' `HasPower` (Building+660) gate. Phobos tests
    /// TemporalTargetingMe and IsBeingWarpedOut independently.
    pub fn is_power_plant_enhancer_active(
        &self,
        status: crate::sim::entity_store::HotStatus,
        health: crate::sim::combat::Health,
        chain_head: Option<u64>,
    ) -> bool {
        status.is_active()
            && health.is_alive()
            && !status.in_limbo()
            && chain_head.is_none()
            && !status.is_warped_out()
            && !status.is_offline()
            && self.emp_remaining() <= 0
            && self.building_online()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_online_for_test(&mut self, online: bool) {
        self.building.building_online.set_online(online);
    }
}
