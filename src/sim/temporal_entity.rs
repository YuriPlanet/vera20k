//! The GameEntity methods of `temporal`.

use super::GameEntity;
use crate::map::entities::EntityCategory;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::temporal_state::TemporalState;

impl GameEntity {
    /// Stamp the coherent normal Temporal fixture through both state owners.
    /// Native ClearLinkedList's exceptional still-offline state is configured
    /// independently with the building power owner's fixture hook.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_temporal_for_test(
        &mut self,
        status: &mut crate::sim::entity_store::HotStatus,
        state: TemporalState,
    ) {
        let _ = self.note_names();
        self.set_temporal(state);
        status.set_warped_out_for_test(self.temporal().is_warped());
        self.set_building_online_for_test(!self.temporal().is_warped());
    }

    /// The frozen branch of every class's AI while the object is warped
    /// out: the leaf returns (Unit `0x0073635A`, Infantry `0x0051BC17`,
    /// Aircraft `0x00414D2B`, Building `0x0043FD14` -> `0x0044057A`) before
    /// FootClass::AI (`0x0073647B`, `0x0051BC9F`, `0x00414DA3`) or
    /// TechnoClass::AI_Update (`0x0043FE56`), so none of its missions,
    /// managers, repair, stance, deploy or animation work runs. VERA runs
    /// parts of that AI in their own frame phases; each consults this. The
    /// Unit (7362FB) and Aircraft (414CCC) also hold while warping in under
    /// an erase head. Infantry (51BBD1) tests only the shared +270 byte.
    #[inline]
    pub fn ai_frozen(&self, status: crate::sim::entity_store::HotStatus) -> bool {
        status.is_warped_out()
            || self.seldom.warp_in_extra_delay.get() > 0
            || (matches!(
                self.category(),
                EntityCategory::Unit | EntityCategory::Aircraft
            ) && self.temporal().chain_head().is_some()
                && self.is_warping_in())
    }

    /// Native `TechnoClass+0x270` `WarpingOut`: the Chrono/Temporal warp-out
    /// byte plus Phobos `ChronoSphereDelay`, which re-sets the byte in state
    /// 7 and clears it when the extra delay reaches zero.
    #[inline]
    pub fn is_warping_out(&self, status: crate::sim::entity_store::HotStatus) -> bool {
        status.is_warped_out() || self.seldom.warp_in_extra_delay.get() > 0
    }

    /// The native class visits the erase head even after +270 clears. A quiet
    /// turn may skip this prologue only when it has no warp work at all.
    #[inline]
    pub fn needs_warp_ai(&self, status: crate::sim::entity_store::HotStatus) -> bool {
        self.temporal().chain_head().is_some()
            || status.is_warped_out()
            || self.seldom.warp_in_extra_delay.get() > 0
            || self.is_warping_in()
    }

    /// `TechnoClass+0x271` (vtable `+0x1D8`, `0x0070C5C0`): the teleport's
    /// warp-in.
    #[inline]
    pub fn is_warping_in(&self) -> bool {
        self.teleport_state()
            .is_some_and(|teleport| teleport.warp_in_active())
            || self.chrono_warp().is_some_and(|warp| warp.warping_in())
    }
}
