// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Turn-local edits. Each operation applies the actor's clock, movement
//! or presentation change together with the required wake and dirty marks.

use super::{EntitySlot, EntityStore, TouchReader};
use crate::map::entities::EntityCategory;

impl EntityStore {
    /// Advance the body animation once, resolving a stale hint by identity.
    #[inline]
    pub(crate) fn advance_body_frame_at(&mut self, slot: EntitySlot, id: u64) {
        if let Some(slot) = self.resolve_slot(Some(slot), id) {
            let idx = slot.index();
            self.cols.rest.wake_preserving_steady(idx);
            crate::sim::animation::tick_foot_body_frame_counter(
                self.cols.hot.body_frame_counter_mut(idx),
                true,
            );
        }
    }

    #[inline]
    pub(crate) fn update_move_sound_countdown_at(&mut self, slot: EntitySlot, id: u64, count: i32) {
        if let Some(slot) = self.resolve_slot(Some(slot), id) {
            let idx = slot.index();
            self.cols.rest.wake_preserving_steady(idx);
            self.cols.hot.move_sound_mut(idx).update_countdown(count);
        }
    }

    /// Recover against the live health after resolving any stale slot.
    /// The estimate affects later target scoring. It cannot invalidate a
    /// turn that another actor has already planned against this one.
    #[inline]
    pub(crate) fn recover_estimated_health(
        &mut self,
        stable_id: u64,
        hint: Option<EntitySlot>,
        frame: u32,
    ) -> bool {
        let Some(slot) = self.resolve_slot(hint, stable_id) else {
            return false;
        };
        let index = slot.index();
        let health = self.cols.hot.health(index).current();
        let estimate = self.cols.hot.estimated_health_mut(index);
        if !estimate.recovers(health, frame) {
            return false;
        }
        estimate.recover(health, frame);
        self.cols.rest.invalidate_clock(index);
        true
    }

    /// Take `estimate` off `stable_id`'s estimated health for a shot fired
    /// at it (`TechnoClass::FireAt`'s debit), waking it as every write does
    /// but leaving its stamp for the pass ([`Self::written_this_pass_at`]). Only
    /// target choice reads the estimate, never a fire decision against the
    /// object, so a shot leaves standing the decisions other shooters are
    /// offered against it (`combat::parallel_fire::FireAnswers`).
    pub(in crate::sim) fn debit_estimated_health(&mut self, stable_id: u64, estimate: i32) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        self.cols.rest.wake_without_stamp(slot);
        self.cols.hot.estimated_health_mut(slot).debit(estimate);
    }

    /// A planned scan changes only its own timer and the pending retarget
    /// latch. Neither changes mission eligibility or the steady summary.
    #[inline]
    pub(crate) fn complete_steady_scan(
        &mut self,
        slot: EntitySlot,
        id: u64,
        frame: u32,
        duration: u32,
        clear_retarget: bool,
    ) {
        let Some(slot) = self.resolve_slot(Some(slot), id) else {
            return;
        };
        let idx = slot.index();
        self.cols.rest.wake_preserving_steady(idx);
        self.cols
            .hot
            .passive_scan_mut(idx)
            .complete(frame, duration);
        if clear_retarget {
            self.note_hand_out(id, idx);
            if let Some(actor) = self.cols.entities[idx].as_mut() {
                actor.seldom.foot_retarget_after_stop.finish_scan(false);
            }
        }
    }

    /// Direct-slot `+0x148` turret animation counter advance (`0x007370D5`).
    #[inline]
    pub(crate) fn advance_turret_anim_frame_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.slots.ids()[idx], stable_id);
            self.cols.rest.wake_preserving_steady(idx);
            self.cols.hot.turret_anim_frame_mut(idx).advance();
            return;
        }
        if let Some(counter) = self.turret_anim_frame_mut(stable_id) {
            counter.advance();
        }
    }

    /// Apply a precomputed Unit facing delta directly at `slot`, preserving
    /// exact wake and touch-log semantics of [`crate::sim::world::unit_post::apply_unit_facing`]
    /// while retaining the resting marks, which are independent of facing.
    #[inline]
    pub(crate) fn apply_pure_unit_facing_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        write: crate::sim::world::unit_post::PureFacingWrite,
    ) {
        let Some(slot) = self.resolve_slot(Some(slot), stable_id) else {
            return;
        };
        let idx = slot.index();
        if write.facing_changed() {
            self.note_hand_out_without_expiry(stable_id, idx);
            self.cols.rest.wake_preserving_steady(idx);
            *self.cols.hot.body_facing_mut(idx) = write.hull();
            if write.barrel().is_some()
                && let Some(entity) = self.cols.entities[idx].as_mut()
            {
                entity.barrel_facing = write.barrel();
            }
        }
        if write.latch_changed() {
            self.cols.rest.wake_preserving_steady(idx);
            self.cols
                .hot
                .turret_rotation_latch_mut(idx)
                .record_arc_latch(write.latch());
        }
    }

    /// Apply pure Phase 3 infantry deltas (fear decay, firing-latch clear,
    /// optional sequencer completion facing snap, and pure `Do_Action` doing +
    /// stage restart) directly at `slot` in one cold-record touch, preserving
    /// the resting marks, which are independent of these fields.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_pure_infantry_turn_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        binary_frame: u32,
        decrement_fear: bool,
        clear_firing_latch: bool,
        snap_facing: Option<u8>,
        action: Option<(i32, i32)>,
    ) {
        if !decrement_fear && !clear_firing_latch && snap_facing.is_none() && action.is_none() {
            return;
        }
        let Some(slot) = self.resolve_slot(Some(slot), stable_id) else {
            return;
        };
        let idx = slot.index();
        self.note_hand_out_without_expiry(stable_id, idx);
        self.cols.rest.wake_preserving_steady(idx);
        let Some(entity) = self.cols.entities[idx].as_mut() else {
            return;
        };
        if decrement_fear && let Some(infantry) = entity.infantry.as_mut() {
            infantry.decrement_fear_level();
        }
        if clear_firing_latch {
            entity.mission_leaf.set_foot_firing_sequence(0);
        }
        if let Some(facing) = snap_facing {
            crate::sim::animation::snap_completion_facing(
                self.cols.hot.body_facing_mut(idx),
                facing,
                binary_frame,
            );
        }
        if let Some((new_doing, rate)) = action {
            let ok = entity
                .mission_leaf
                .set_infantry_doing_verified(new_doing)
                .is_ok();
            debug_assert!(ok, "a pure infantry action wrote invalid Doing {new_doing}");
            self.cols
                .hot
                .stage_mut(idx)
                .restart(0, binary_frame as i32, rate);
        }
    }

    /// `TechnoClass::Flash @ 0x006F9DD0` for a building or aircraft: starts the
    /// flash countdown unless disguised.
    pub(crate) fn flash_base(&mut self, stable_id: u64, frames: i32) {
        let hidden = self
            .get(stable_id)
            .is_none_or(|entity| entity.active_disguise().is_some());
        if !hidden && let Some(flashing) = self.flashing_mut(stable_id) {
            flashing.start(frames);
        }
    }

    /// Start a class action/control stage without altering independent FC/110 state.
    #[inline]
    pub(crate) fn restart_native_stage(&mut self, stable_id: u64, value: i32, now: i32, rate: i32) {
        if let Some(stage) = self.stage_mut(stable_id) {
            stage.restart(value, now, rate);
        }
    }

    /// Set the current `StageClass` value (`+0xF8`) without restarting its clock.
    #[inline]
    pub(crate) fn set_native_stage_value(&mut self, stable_id: u64, value: i32) {
        if let Some(stage) = self.stage_mut(stable_id) {
            stage.set_value(value);
        }
    }

    /// Advance `stable_id`'s `StageClass` clock directly in the dense column.
    #[cfg(test)]
    #[inline]
    pub(crate) fn tick_native_stage(&mut self, stable_id: u64, now: i32) -> bool {
        let Some(idx) = self.slot(stable_id) else {
            return false;
        };
        self.cols.rest.wake_preserving_steady(idx);
        self.cols.hot.stage_mut(idx).advance(now)
    }

    /// Advance `stable_id`'s `StageClass` clock only when `advances(now)` holds
    /// and it is not a Structure, preserving `stage_step` wake semantics
    /// without touching the cold `GameEntity` or stamping `written`.
    #[inline]
    pub(crate) fn tick_non_building_stage_if_due(&mut self, stable_id: u64, now: i32) {
        let Some(idx) = self.slot(stable_id) else {
            return;
        };
        if self.cols.classes.live(idx) == EntityCategory::Structure
            || !self.cols.hot.stage(idx).advances(now)
        {
            return;
        }
        self.cols.rest.invalidate_clock(idx);
        self.cols.hot.stage_mut(idx).advance(now);
    }

    /// Begin a building body animation mode directly against `stable_id`'s
    /// `BuildingBody` and dense `StageClass`/`MissionCom` columns.
    pub(crate) fn begin_building_body(
        &mut self,
        stable_id: u64,
        mode: crate::sim::building_construction::BuildingBodyMode,
        now: i32,
    ) {
        if let Some((entity, mut hot)) = self.hot_slot_mut(stable_id) {
            let mission = hot.mission();
            entity.begin_building_body(hot.stage_mut(), mission, mode, now);
        }
    }

    /// Initialize a building's idle body directly against `stable_id`'s
    /// `BuildingBody` and dense `StageClass`.
    pub(crate) fn initialize_building_idle_body(&mut self, stable_id: u64, now: i32) {
        if let Some((entity, stage)) = self.get_mut_with_stage(stable_id) {
            entity.initialize_building_idle_body(stage, now);
        }
    }

    /// A steady dispatch updates the mission without invalidating the resting marks.
    #[inline]
    pub(crate) fn write_steady_dispatch_epilogue_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        now: i32,
        delay: i32,
    ) {
        let Some(slot) = self.resolve_slot(Some(slot), stable_id) else {
            return;
        };
        let idx = slot.index();
        let broad = self.cols.classes.live(idx) != EntityCategory::Structure;
        self.touched.note_reader_kind_at(
            TouchReader::BlockerPlane as usize,
            stable_id,
            idx,
            broad,
            self.cols.slots.len(),
        );
        self.cols.rest.wake_preserving_steady(idx);
        self.cols
            .hot
            .mission_mut(idx)
            .write_dispatch_epilogue(now, delay);
    }

    pub(crate) fn undo_probe_visit(&mut self, stable_id: u64) {
        if let Some(slot) = self.slot(stable_id) {
            self.cols.hot.mission_mut(slot).undo_probe_visit();
        }
    }

    #[inline]
    pub fn mission_ai_counter(&self, stable_id: u64) -> Option<u32> {
        Some(self.mission(stable_id)?.ai_counter())
    }

    /// Count each visit in its mission, including those of sleeping actors.
    /// No other actor reads this clock. Updating it leaves sleep, write
    /// stamps and the changed-entity lists alone.
    #[inline]
    pub(crate) fn count_mission_ai_visit(&mut self, stable_id: u64) {
        if let Some(slot) = self.slot(stable_id) {
            self.cols.hot.mission_mut(slot).count_ai_visit();
        }
    }

    #[inline]
    pub(crate) fn count_mission_ai_visit_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        self.count_visit_and_tick_stage_at_slot(slot, stable_id, None);
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn tick_native_stage_at_slot(&mut self, slot: EntitySlot, stable_id: u64, now: i32) {
        let Some(actual) = self.resolve_slot(Some(slot), stable_id) else {
            return;
        };
        let idx = actual.index();
        self.cols.rest.invalidate_clock(idx);
        self.cols.hot.stage_mut(idx).advance(now);
    }

    /// Count one AI visit in the mission column, then, at `stage_now`,
    /// advances the dense `StageClass` column, touching only dense SoA columns
    /// (zero cold `GameEntity` loads or writes). Leaves `written` untouched so
    /// a steady Foot targeting another steady Foot does not fall back to a
    /// serial Phase 1 visit solely because its target counted a visit or
    /// ticked its own stage clock.
    #[inline]
    pub(crate) fn count_visit_and_tick_stage_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        stage_now: Option<i32>,
    ) {
        let Some(actual) = self.resolve_slot(Some(slot), stable_id) else {
            return;
        };
        let idx = actual.index();
        self.cols.hot.mission_mut(idx).count_ai_visit();
        if let Some(now) = stage_now {
            self.cols.rest.invalidate_clock(idx);
            self.cols.hot.stage_mut(idx).advance(now);
        }
    }

    /// Keep a building's relight light at `frame` for the draw
    /// ([`crate::sim::building_art::BuildingArt::capture_tint_sample`]),
    /// unless the kept one is current
    /// ([`crate::sim::building_art::BuildingArt::tint_sample_is_current`]),
    /// without a note in the touch logs: every building relights every
    /// frame, and no product derived from the logs reads the sample. No-op
    /// for an absent entity or one that is not a building.
    pub(crate) fn capture_building_tint_sample(
        &mut self,
        stable_id: u64,
        frame: u32,
        airstrike_active: bool,
    ) {
        // Read first: a building whose sample already says what the draw
        // would read is not handed out.
        let Some((slot, entity)) = self.get_in_hot_slot(stable_id) else {
            return;
        };
        if entity.category() != EntityCategory::Structure {
            return;
        }
        let airstrike_tint = self.airstrike_tint_at(slot);
        let flashed = self.flashing_at(slot).flashed();
        if entity.building_art.tint_sample_is_current(
            flashed,
            entity.invulnerability(),
            &airstrike_tint,
            airstrike_active,
        ) {
            return;
        }
        let idx = slot.index();
        self.cols.rest.wake(idx);
        if let Some(entity) = self.cols.entities[idx].as_mut() {
            let invulnerability = entity.invulnerability().copied();
            entity.building_art.capture_tint_sample(
                frame,
                flashed,
                invulnerability.as_ref(),
                &airstrike_tint,
                airstrike_active,
            );
        }
    }
}
