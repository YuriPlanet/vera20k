//! The GameEntity methods of `temporal`.

use super::GameEntity;
use crate::map::entities::EntityCategory;

impl GameEntity {
    /// The frozen branch of every class's AI while the object is warped
    /// out: the leaf returns (Unit `0x0073635A`, Infantry `0x0051BC17`,
    /// Aircraft `0x00414D2B`, Building `0x0043FD14` -> `0x0044057A`) before
    /// FootClass::AI (`0x0073647B`, `0x0051BC9F`, `0x00414DA3`) or
    /// TechnoClass::AI_Update (`0x0043FE56`), so none of its missions,
    /// managers, repair, stance, deploy or animation work runs. VERA runs
    /// parts of that AI in their own frame phases; each consults this. The
    /// Unit (7362FB) and Aircraft (414CCC) also hold while warping in under
    /// an erase head. Infantry (51BBD1) tests only the shared +270 byte.
    /// `chain_head` is captured from the store before any `&mut` borrow
    /// of this entity.
    #[inline]
    pub fn ai_frozen(
        &self,
        status: crate::sim::entity_store::HotStatus,
        chain_head: Option<u64>,
    ) -> bool {
        status.is_warped_out()
            || self.seldom.warp_in_extra_delay.get() > 0
            || (matches!(
                self.category(),
                EntityCategory::Unit | EntityCategory::Aircraft
            ) && chain_head.is_some()
                && self.is_warping_in())
    }

    /// The native class visits the erase head even after +270 clears. A quiet
    /// turn may skip this prologue only when it has no warp work at all.
    /// `chain_head` is captured from the store before any `&mut` borrow
    /// of this entity.
    #[inline]
    pub fn needs_warp_ai(
        &self,
        status: crate::sim::entity_store::HotStatus,
        chain_head: Option<u64>,
    ) -> bool {
        chain_head.is_some()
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
