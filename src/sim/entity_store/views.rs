//! Narrow borrowed SoA column views over [`EntityStore`].
//!
//! Each subsystem borrows only the dense parallel column slices it reads so
//! hot passes index columns directly by slot without per-entity ID hashing and
//! without piling subsystem-specific query combinations onto [`EntityStore`].
//!
//! All view fields stay private so column ownership remains closed.
//!
//! ## Dependency rules
//! - Part of `sim/`; depends only on `sim/` component types.
//! - `sim/` NEVER depends on `render/`, `ui/`, `audio/`, `net/`.

use std::num::NonZeroU32;

use crate::map::entities::EntityCategory;
use crate::sim::animation::{BodyFrameCounter, UnitDeathCounter, UnitFiringCounter};
use crate::sim::combat::TarCom;
use crate::sim::combat::TargetKind;
use crate::sim::combat::gattling::TurretAnimCounter;
use crate::sim::combat::world_fire::LastFireFrame;
use crate::sim::flashing::Flashing;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::FacingClass;
use crate::sim::movement::foot_mark::OccupationEnable;
use crate::sim::stage::StageClass;
use crate::sim::superweapon::airstrike_tint::AirstrikeTintState;
use crate::sim::world::MoveSoundState;
use crate::sim::world::unit_post::TurretRotationLatch;

use super::EntityStore;
use super::components::EntitySlot;
use super::hot_status::HotStatus;

#[inline]
fn assert_live_slot(generations: &[Option<NonZeroU32>], slot: EntitySlot) -> usize {
    let idx = slot.index();
    debug_assert_eq!(
        generations.get(idx).copied().flatten(),
        Some(slot.generation()),
        "stale EntitySlot {slot:?} read through column view"
    );
    idx
}

/// Narrow read-only column view for multiplayer frame checksums.
///
/// Walks the dense columns in ascending stable-ID slot order so class-array
/// checksum passes read body facing directly by slot with zero ID-index
/// lookups while preserving exact checksum order.
#[derive(Clone, Copy)]
pub struct ChecksumColumns<'a> {
    categories: &'a [EntityCategory],
    body_facings: &'a [FacingClass],
    entities: &'a [Option<Box<GameEntity>>],
}

impl<'a> ChecksumColumns<'a> {
    /// Entities of `category` paired with their dense `FacingClass` column,
    /// yielded in exact ascending stable-ID order without hashing IDs.
    #[inline]
    pub fn iter_category(
        self,
        category: EntityCategory,
    ) -> impl Iterator<Item = (FacingClass, &'a GameEntity)> {
        self.categories
            .iter()
            .zip(self.body_facings)
            .zip(self.entities)
            .filter(move |&((&stored, _), _)| stored == category)
            .filter_map(|((_, &facing), entity)| Some((facing, entity.as_deref()?)))
    }

    /// Live entities in exact ascending stable-ID order.
    #[inline]
    pub fn values_sorted(self) -> impl Iterator<Item = &'a GameEntity> {
        self.entities.iter().filter_map(Option::as_deref)
    }
}

/// Narrow slot-indexed read view of combat hot columns.
#[derive(Clone, Copy)]
pub struct CombatColumns<'a> {
    generations: &'a [Option<NonZeroU32>],
    statuses: &'a [HotStatus],
    body_facings: &'a [FacingClass],
    attack_targets: &'a [TarCom],
    stages: &'a [StageClass],
    ion_blast_lifts: &'a [i8],
}

impl<'a> CombatColumns<'a> {
    #[inline]
    pub(crate) fn status(self, slot: EntitySlot) -> HotStatus {
        self.statuses[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn body_facing(self, slot: EntitySlot) -> FacingClass {
        self.body_facings[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn attack_target(self, slot: EntitySlot) -> TarCom {
        self.attack_targets[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn stage(self, slot: EntitySlot) -> StageClass {
        self.stages[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn ion_blast_lift(self, slot: EntitySlot) -> i8 {
        self.ion_blast_lifts[assert_live_slot(self.generations, slot)]
    }
}

/// Narrow slot-indexed read view of movement hot columns.
#[derive(Clone, Copy)]
pub struct MovementColumns<'a> {
    generations: &'a [Option<NonZeroU32>],
    statuses: &'a [HotStatus],
    body_facings: &'a [FacingClass],
    attack_targets: &'a [TarCom],
    body_frame_counters: &'a [BodyFrameCounter],
    move_sounds: &'a [MoveSoundState],
}

impl<'a> MovementColumns<'a> {
    #[inline]
    pub(crate) fn status(self, slot: EntitySlot) -> HotStatus {
        self.statuses[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn body_facing(self, slot: EntitySlot) -> FacingClass {
        self.body_facings[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn has_attack_target(self, slot: EntitySlot) -> bool {
        self.attack_targets[assert_live_slot(self.generations, slot)]
            .target()
            .is_some()
    }

    #[inline]
    pub(crate) fn body_frame_counter(self, slot: EntitySlot) -> BodyFrameCounter {
        self.body_frame_counters[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn move_sound(self, slot: EntitySlot) -> MoveSoundState {
        self.move_sounds[assert_live_slot(self.generations, slot)]
    }
}

/// Narrow slot-indexed read view of AI / steady / quiet-unit hot columns.
#[derive(Clone, Copy)]
pub struct AiColumns<'a> {
    generations: &'a [Option<NonZeroU32>],
    statuses: &'a [HotStatus],
    body_facings: &'a [FacingClass],
    attack_targets: &'a [TarCom],
    move_sounds: &'a [MoveSoundState],
    unit_death_counters: &'a [UnitDeathCounter],
    stages: &'a [StageClass],
    turret_rotation_latches: &'a [TurretRotationLatch],
}

impl<'a> AiColumns<'a> {
    #[inline]
    pub(crate) fn status(self, slot: EntitySlot) -> HotStatus {
        self.statuses[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn body_facing(self, slot: EntitySlot) -> FacingClass {
        self.body_facings[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn attack_target(self, slot: EntitySlot) -> TarCom {
        self.attack_targets[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn move_sound(self, slot: EntitySlot) -> MoveSoundState {
        self.move_sounds[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn unit_death_counter(self, slot: EntitySlot) -> UnitDeathCounter {
        self.unit_death_counters[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn stage(self, slot: EntitySlot) -> StageClass {
        self.stages[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn turret_rotation_latch(self, slot: EntitySlot) -> TurretRotationLatch {
        self.turret_rotation_latches[assert_live_slot(self.generations, slot)]
    }
}

/// One entity's narrow presentation-facing hot columns read directly by slot.
#[derive(Debug, Clone, Copy)]
pub struct PresentationHot {
    status: HotStatus,
    body_facing: FacingClass,
    attack_target: TarCom,
    body_frame_counter: BodyFrameCounter,
    unit_firing_counter: UnitFiringCounter,
    unit_death_counter: UnitDeathCounter,
    foot_occupation_enabled: OccupationEnable,
    last_fire_frame: LastFireFrame,
    stage: StageClass,
    flashing: Flashing,
    ion_blast_lift: i8,
    airstrike_tint: AirstrikeTintState,
    turret_anim_frame: TurretAnimCounter,
}

impl PresentationHot {
    #[inline]
    pub const fn status(self) -> HotStatus {
        self.status
    }

    #[inline]
    pub const fn body_facing(self) -> FacingClass {
        self.body_facing
    }

    #[inline]
    pub const fn attack_target(self) -> Option<TargetKind> {
        self.attack_target.target()
    }

    #[inline]
    pub const fn body_frame_counter(self) -> BodyFrameCounter {
        self.body_frame_counter
    }

    #[inline]
    pub const fn unit_firing_counter(self) -> UnitFiringCounter {
        self.unit_firing_counter
    }

    #[inline]
    pub const fn unit_death_counter(self) -> UnitDeathCounter {
        self.unit_death_counter
    }

    #[inline]
    pub const fn foot_occupation_enabled_flag(self) -> bool {
        self.foot_occupation_enabled.get()
    }

    #[inline]
    pub const fn last_fire_frame(self) -> LastFireFrame {
        self.last_fire_frame
    }

    #[inline]
    pub const fn stage(self) -> StageClass {
        self.stage
    }

    #[inline]
    pub const fn flashing(self) -> Flashing {
        self.flashing
    }

    #[inline]
    pub const fn ion_blast_lift_pixels(self) -> i8 {
        self.ion_blast_lift
    }

    #[inline]
    pub const fn airstrike_tint(self) -> AirstrikeTintState {
        self.airstrike_tint
    }

    #[inline]
    pub const fn turret_anim_frame(self) -> TurretAnimCounter {
        self.turret_anim_frame
    }
}

/// Narrow read-only column view for presentation frame capture.
///
/// Sweeps live entities alongside their presentation hot columns directly by
/// slot in ascending stable-ID order with zero ID-index lookups.
#[derive(Clone, Copy)]
pub struct PresentationColumns<'a> {
    ids: &'a [u64],
    entities: &'a [Option<Box<GameEntity>>],
    statuses: &'a [HotStatus],
    body_facings: &'a [FacingClass],
    attack_targets: &'a [TarCom],
    body_frame_counters: &'a [BodyFrameCounter],
    unit_firing_counters: &'a [UnitFiringCounter],
    unit_death_counters: &'a [UnitDeathCounter],
    foot_occupation_enableds: &'a [OccupationEnable],
    last_fire_frames: &'a [LastFireFrame],
    stages: &'a [StageClass],
    flashings: &'a [Flashing],
    ion_blast_lifts: &'a [i8],
    airstrike_tints: &'a [AirstrikeTintState],
    turret_anim_frames: &'a [TurretAnimCounter],
}

impl<'a> PresentationColumns<'a> {
    #[inline]
    fn hot_at(self, slot: usize) -> PresentationHot {
        PresentationHot {
            status: self.statuses[slot],
            body_facing: self.body_facings[slot],
            attack_target: self.attack_targets[slot],
            body_frame_counter: self.body_frame_counters[slot],
            unit_firing_counter: self.unit_firing_counters[slot],
            unit_death_counter: self.unit_death_counters[slot],
            foot_occupation_enabled: self.foot_occupation_enableds[slot],
            last_fire_frame: self.last_fire_frames[slot],
            stage: self.stages[slot],
            flashing: self.flashings[slot],
            ion_blast_lift: self.ion_blast_lifts[slot],
            airstrike_tint: self.airstrike_tints[slot],
            turret_anim_frame: self.turret_anim_frames[slot],
        }
    }

    /// Map live entities paired with their presentation hot fields across the
    /// worker pool in ascending stable-ID slot order without per-entity ID
    /// lookups.
    pub fn par_map<R: Send>(
        self,
        work: impl Fn(u64, &'a GameEntity, PresentationHot) -> R + Sync,
    ) -> Vec<R> {
        crate::sim::parallel::filter_map_indices(self.ids.len(), |slot| {
            let entity = self.entities[slot].as_deref()?;
            Some(work(self.ids[slot], entity, self.hot_at(slot)))
        })
    }
}

impl EntityStore {
    /// Narrow column view for multiplayer frame checksum folds (slot-indexed,
    /// ascending stable-ID order, zero per-entity ID lookups).
    #[inline]
    pub fn checksum_columns(&self) -> ChecksumColumns<'_> {
        self.check_attached();
        ChecksumColumns {
            categories: &self.cols.categories,
            body_facings: self.cols.hot.body_facings_slice(),
            entities: &self.cols.entities,
        }
    }

    /// Packed [`HotStatus`] for `stable_id` without touching its cold record.
    #[inline]
    pub fn status(&self, stable_id: u64) -> Option<HotStatus> {
        let slot = self.slot(stable_id)? as usize;
        Some(self.cols.hot.status(slot))
    }

    /// Packed [`HotStatus`] at a live [`EntitySlot`] without hashing `stable_id`.
    #[inline]
    pub(crate) fn status_at(&self, slot: EntitySlot) -> HotStatus {
        self.check_attached();
        debug_assert!(
            self.slot_matches(slot),
            "stale EntitySlot {slot:?} read from EntityStore::status_at"
        );
        self.cols.hot.status(slot.index())
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its packed [`HotStatus`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_status(&self, stable_id: u64) -> Option<(&GameEntity, HotStatus)> {
        let slot = self.slot(stable_id)? as usize;
        let entity = self.cols.entities[slot].as_deref()?;
        Some((entity, self.cols.hot.status(slot)))
    }

    #[inline]
    pub fn is_object_alive(&self, stable_id: u64) -> bool {
        self.status(stable_id)
            .is_some_and(HotStatus::is_object_alive)
    }

    #[inline]
    pub fn in_limbo(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::in_limbo)
    }

    #[inline]
    pub fn is_active(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::is_active)
    }

    #[inline]
    pub fn is_warped_out(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::is_warped_out)
    }

    #[inline]
    pub fn on_bridge(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::on_bridge)
    }

    #[inline]
    pub fn in_playfield(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::in_playfield)
    }

    #[inline]
    pub fn is_offline(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::is_offline)
    }

    #[inline]
    pub fn is_live_on_map(&self, stable_id: u64) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let idx = slot as usize;
        let status = self.cols.hot.status(idx);
        if !status.is_live_on_map(true) {
            return false;
        }
        self.cols.entities[idx]
            .as_deref()
            .is_some_and(GameEntity::is_alive)
    }

    #[inline]
    pub fn is_ai_alive(&self, stable_id: u64) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let idx = slot as usize;
        let status = self.cols.hot.status(idx);
        if !status.is_active() {
            return false;
        }
        self.cols.entities[idx]
            .as_deref()
            .is_some_and(|entity| entity.is_alive() || entity.crash.is_crashing())
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn mission_handler_due(&self, stable_id: u64, now: u32) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let idx = slot as usize;
        let status = self.cols.hot.status(idx);
        if !status.is_active() {
            return false;
        }
        self.cols.entities[idx]
            .as_deref()
            .is_some_and(|entity| entity.mission_handler_due_with(status, now))
    }

    /// Iterate live entities paired with their packed [`HotStatus`] in
    /// ascending stable-ID slot order with zero ID hashing.
    #[inline]
    pub fn iter_with_status(
        &self,
    ) -> impl DoubleEndedIterator<Item = (u64, &GameEntity, HotStatus)> {
        self.check_attached();
        self.cols
            .ids
            .iter()
            .zip(&self.cols.entities)
            .zip(self.cols.hot.statuses_slice())
            .filter_map(|((&id, entity), &status)| Some((id, entity.as_deref()?, status)))
    }

    /// Iterate live entity values paired with their packed [`HotStatus`] in
    /// ascending stable-ID slot order.
    #[inline]
    pub fn values_with_status(&self) -> impl Iterator<Item = (&GameEntity, HotStatus)> {
        self.iter_with_status().map(|(_, entity, status)| (entity, status))
    }

    /// Iterate live entities of `category` paired with their packed
    /// [`HotStatus`] in ascending stable-ID slot order.
    #[inline]
    pub fn values_of_category_with_status(
        &self,
        category: EntityCategory,
    ) -> impl Iterator<Item = (&GameEntity, HotStatus)> {
        self.check_attached();
        self.cols
            .categories
            .iter()
            .zip(&self.cols.entities)
            .zip(self.cols.hot.statuses_slice())
            .filter(move |&((&stored, _), _)| stored == category)
            .filter_map(|((_, entity), &status)| Some((entity.as_deref()?, status)))
    }

    /// Narrow slot-indexed column view for combat passes.
    #[inline]
    pub fn combat_columns(&self) -> CombatColumns<'_> {
        self.check_attached();
        CombatColumns {
            generations: &self.cols.generations,
            statuses: self.cols.hot.statuses_slice(),
            body_facings: self.cols.hot.body_facings_slice(),
            attack_targets: self.cols.hot.attack_targets_slice(),
            stages: self.cols.hot.stages_slice(),
            ion_blast_lifts: self.cols.hot.ion_blast_lifts_slice(),
        }
    }

    /// Narrow slot-indexed column view for movement passes.
    #[inline]
    pub fn movement_columns(&self) -> MovementColumns<'_> {
        self.check_attached();
        MovementColumns {
            generations: &self.cols.generations,
            statuses: self.cols.hot.statuses_slice(),
            body_facings: self.cols.hot.body_facings_slice(),
            attack_targets: self.cols.hot.attack_targets_slice(),
            body_frame_counters: self.cols.hot.body_frame_counters_slice(),
            move_sounds: self.cols.hot.move_sounds_slice(),
        }
    }

    /// Narrow slot-indexed column view for AI, steady, and quiet-unit passes.
    #[inline]
    pub fn ai_columns(&self) -> AiColumns<'_> {
        self.check_attached();
        AiColumns {
            generations: &self.cols.generations,
            statuses: self.cols.hot.statuses_slice(),
            body_facings: self.cols.hot.body_facings_slice(),
            attack_targets: self.cols.hot.attack_targets_slice(),
            move_sounds: self.cols.hot.move_sounds_slice(),
            unit_death_counters: self.cols.hot.unit_death_counters_slice(),
            stages: self.cols.hot.stages_slice(),
            turret_rotation_latches: self.cols.hot.turret_rotation_latches_slice(),
        }
    }

    /// Narrow column view for presentation frame capture.
    #[inline]
    pub fn presentation_columns(&self) -> PresentationColumns<'_> {
        self.check_attached();
        PresentationColumns {
            ids: &self.cols.ids,
            entities: &self.cols.entities,
            statuses: self.cols.hot.statuses_slice(),
            body_facings: self.cols.hot.body_facings_slice(),
            attack_targets: self.cols.hot.attack_targets_slice(),
            body_frame_counters: self.cols.hot.body_frame_counters_slice(),
            unit_firing_counters: self.cols.hot.unit_firing_counters_slice(),
            unit_death_counters: self.cols.hot.unit_death_counters_slice(),
            foot_occupation_enableds: self.cols.hot.foot_occupation_enableds_slice(),
            last_fire_frames: self.cols.hot.last_fire_frames_slice(),
            stages: self.cols.hot.stages_slice(),
            flashings: self.cols.hot.flashings_slice(),
            ion_blast_lifts: self.cols.hot.ion_blast_lifts_slice(),
            airstrike_tints: self.cols.hot.airstrike_tints_slice(),
            turret_anim_frames: self.cols.hot.turret_anim_frames_slice(),
        }
    }
}
