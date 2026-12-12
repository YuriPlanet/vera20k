//! Narrow mutable SoA column views over [`EntityStore`].
//!
//! Keeps multi-column mutable hand-outs out of `entity_store.rs` so adding hot
//! SoA columns does not turn `EntityStore` into a combinatorial monolith of
//! `get_mut_with_X_and_Y` methods. All fields stay private so column ownership
//! remains closed.
//!
//! ## Dependency rules
//! - Part of `sim/`; depends only on `sim/` component owner types.
//! - `sim/` NEVER depends on `render/`, `ui/`, `audio/`, `net/`.

use crate::sim::combat::TarCom;
use crate::sim::combat::rof::RearmTimer;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::FacingClass;
use crate::sim::stage::StageClass;

use super::hot_status::HotStatus;
use super::{EntityStore, EntryMut};

/// Disjoint mutable view of one entity's hot SoA columns.
///
/// Returned alongside `&mut GameEntity` from [`EntityStore::hot_slot_mut`].
/// All fields remain private so column ownership stays closed.
pub struct HotMut<'a> {
    status: &'a mut HotStatus,
    body_facing: &'a mut FacingClass,
    attack_target: &'a mut TarCom,
    rearm_timer: &'a mut RearmTimer,
    stage: &'a mut StageClass,
}

impl<'a> HotMut<'a> {
    #[inline]
    pub(super) fn from_parts(
        status: &'a mut HotStatus,
        body_facing: &'a mut FacingClass,
        attack_target: &'a mut TarCom,
        rearm_timer: &'a mut RearmTimer,
        stage: &'a mut StageClass,
    ) -> Self {
        Self {
            status,
            body_facing,
            attack_target,
            rearm_timer,
            stage,
        }
    }

    #[inline]
    pub fn status(&self) -> HotStatus {
        *self.status
    }

    #[inline]
    pub fn status_mut(&mut self) -> &mut HotStatus {
        self.status
    }

    #[inline]
    pub fn body_facing(&self) -> FacingClass {
        *self.body_facing
    }

    #[inline]
    pub fn body_facing_mut(&mut self) -> &mut FacingClass {
        self.body_facing
    }

    #[inline]
    pub fn attack_target(&self) -> TarCom {
        *self.attack_target
    }

    #[inline]
    pub fn attack_target_mut(&mut self) -> &mut TarCom {
        self.attack_target
    }

    #[inline]
    pub fn rearm_timer(&self) -> RearmTimer {
        *self.rearm_timer
    }

    #[inline]
    pub fn rearm_timer_mut(&mut self) -> &mut RearmTimer {
        self.rearm_timer
    }

    #[inline]
    pub fn stage(&self) -> StageClass {
        *self.stage
    }

    #[inline]
    pub fn stage_mut(&mut self) -> &mut StageClass {
        self.stage
    }
}

/// Narrow non-expiry mutable view of movement-owned hot columns for pure
/// ground movement commits (`EntityStore::with_steady_preserving_mut_hot_at_slot`).
///
/// Deliberately excludes `attack_target` and any other pointer-expiry name
/// holder so steady-preserving movement commits cannot mutate expiry names.
pub(crate) struct MovementHotMut<'a> {
    status: &'a mut HotStatus,
    body_facing: &'a mut FacingClass,
}

impl<'a> MovementHotMut<'a> {
    #[inline]
    pub(super) fn from_parts(
        status: &'a mut HotStatus,
        body_facing: &'a mut FacingClass,
    ) -> Self {
        Self {
            status,
            body_facing,
        }
    }

    #[inline]
    pub(crate) fn status(&self) -> HotStatus {
        *self.status
    }

    #[inline]
    pub(crate) fn status_mut(&mut self) -> &mut HotStatus {
        self.status
    }

    #[inline]
    pub(crate) fn body_facing_mut(&mut self) -> &mut FacingClass {
        self.body_facing
    }
}

impl EntityStore {
    /// Mutate `stable_id`'s packed [`HotStatus`] column directly without
    /// loading the cold `GameEntity` record unless waking owed sleep visits.
    #[inline]
    pub(crate) fn status_mut(&mut self, stable_id: u64) -> Option<&mut HotStatus> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out_without_expiry(stable_id, slot);
        self.wake_slot(slot);
        Some(self.cols.hot.status_mut(slot))
    }

    /// Borrow both the cold `GameEntity` and its packed [`HotStatus`] column
    /// disjointly in a single lookup.
    #[inline]
    pub(crate) fn get_mut_with_status(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut HotStatus)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_deref_mut()?;
        Some((entity, self.cols.hot.status_mut(slot)))
    }

    /// Conditional dual entity + [`HotStatus`] hand-out: entities `admit`
    /// refuses stay out of the touch logs and keep their resting marks.
    #[inline]
    pub(crate) fn get_mut_if_with_status(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(&GameEntity, HotStatus) -> bool,
    ) -> Option<(&mut GameEntity, &mut HotStatus)> {
        let slot = self.slot(stable_id)? as usize;
        let entity = self.cols.entities[slot].as_deref()?;
        let status = self.cols.hot.status(slot);
        if !admit(entity, status) {
            return None;
        }
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_deref_mut()?;
        Some((entity, self.cols.hot.status_mut(slot)))
    }

    /// Borrow `stable_id`'s cold `GameEntity` alongside a disjoint [`HotMut`]
    /// view over its hot SoA columns in a single lookup.
    #[inline]
    pub(crate) fn hot_slot_mut(&mut self, stable_id: u64) -> Option<(&mut GameEntity, HotMut<'_>)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_deref_mut()?;
        Some((entity, self.cols.hot.hot_mut(slot)))
    }

    /// Begin an Ares building chronoshift: sets both the shared warp-out flag
    /// in the dense status column and the Ares building-chronoshift latch.
    #[inline]
    pub(crate) fn begin_ares_chronoshift(&mut self, stable_id: u64) {
        if let Some((entity, status)) = self.get_mut_with_status(stable_id) {
            status.enter_warp_out();
            entity.begin_ares_chronoshift_flag();
        }
    }

    /// End an Ares building chronoshift: clears both the shared warp-out flag
    /// in the dense status column and the Ares building-chronoshift latch.
    #[inline]
    pub(crate) fn end_ares_chronoshift(&mut self, stable_id: u64) {
        if let Some((entity, status)) = self.get_mut_with_status(stable_id) {
            status.exit_warp_out();
            entity.end_ares_chronoshift_flag();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn status_mut_for_test(&mut self, stable_id: u64) -> Option<&mut HotStatus> {
        self.status_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn get_mut_with_status_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut HotStatus)> {
        let (entity, status) = self.get_mut_with_status(stable_id)?;
        let _ = entity.note_names();
        Some((entity, status))
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn hot_slot_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, HotMut<'_>)> {
        let (entity, hot) = self.hot_slot_mut(stable_id)?;
        let _ = entity.note_names();
        Some((entity, hot))
    }
}

impl<'a> EntryMut<'a> {
    /// Read the entry's packed [`HotStatus`] without handing the entity out.
    #[inline]
    pub(in crate::sim) fn status(&self) -> HotStatus {
        self.store.cols.hot.status(self.slot)
    }
}
