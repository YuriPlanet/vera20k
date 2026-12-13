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
use crate::sim::combat::{Health, TarCom, TargetKind};
use crate::sim::combat::gattling::TurretAnimCounter;
use crate::sim::combat::world_fire::LastFireFrame;
use crate::sim::flashing::Flashing;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::{MissionCom, MissionType};
use crate::sim::movement::FacingClass;
use crate::sim::movement::foot_mark::OccupationEnable;
use crate::sim::stage::StageClass;
use crate::sim::superweapon::airstrike_tint::AirstrikeTintState;
use crate::sim::world::MoveSoundState;
use crate::sim::world::unit_post::TurretRotationLatch;

use super::EntityStore;
use super::components::{EntitySlot, HotAux, HotCore, HotRow};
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
    core: &'a [HotCore],
    entities: &'a [Option<GameEntity>],
}

impl<'a> ChecksumColumns<'a> {
    /// Entities of `category` paired with their dense `FacingClass` and `Health`
    /// columns, yielded in exact ascending stable-ID order without hashing IDs.
    #[inline]
    pub fn iter_category(
        self,
        category: EntityCategory,
    ) -> impl Iterator<Item = (FacingClass, Health, &'a GameEntity)> {
        self.categories
            .iter()
            .zip(self.core)
            .zip(self.entities)
            .filter(move |&((&stored, _), _)| stored == category)
            .filter_map(|((_, core), entity)| {
                Some((core.body_facing(), core.health(), entity.as_ref()?))
            })
    }

    /// Live entities' dense `Health` in exact ascending stable-ID order,
    /// without dereferencing any cold `GameEntity`.
    #[inline]
    pub fn healths_sorted(self) -> impl Iterator<Item = Health> + 'a {
        self.core
            .iter()
            .zip(self.entities)
            .filter_map(|(core, entity)| entity.is_some().then_some(core.health()))
    }
}

/// Narrow slot-indexed read view of combat hot columns.
#[derive(Clone, Copy)]
pub struct CombatColumns<'a> {
    generations: &'a [Option<NonZeroU32>],
    core: &'a [HotCore],
    aux: &'a [HotAux],
    missions: &'a [MissionCom],
}

impl<'a> CombatColumns<'a> {
    #[inline]
    pub(crate) fn status(self, slot: EntitySlot) -> HotStatus {
        self.core[assert_live_slot(self.generations, slot)].status()
    }

    #[inline]
    pub(crate) fn health(self, slot: EntitySlot) -> Health {
        self.core[assert_live_slot(self.generations, slot)].health()
    }

    #[inline]
    pub(crate) fn is_alive(self, slot: EntitySlot) -> bool {
        self.core[assert_live_slot(self.generations, slot)].is_alive()
    }

    #[inline]
    pub(crate) fn mission(self, slot: EntitySlot) -> MissionCom {
        self.missions[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn body_facing(self, slot: EntitySlot) -> FacingClass {
        self.core[assert_live_slot(self.generations, slot)].body_facing()
    }

    #[inline]
    pub(crate) fn attack_target(self, slot: EntitySlot) -> TarCom {
        self.core[assert_live_slot(self.generations, slot)].attack_target()
    }

    #[inline]
    pub(crate) fn stage(self, slot: EntitySlot) -> StageClass {
        self.aux[assert_live_slot(self.generations, slot)].stage()
    }

    #[inline]
    pub(crate) fn ion_blast_lift(self, slot: EntitySlot) -> i8 {
        self.core[assert_live_slot(self.generations, slot)].ion_blast_lift()
    }
}

/// Narrow slot-indexed read view of movement hot columns.
#[derive(Clone, Copy)]
pub struct MovementColumns<'a> {
    generations: &'a [Option<NonZeroU32>],
    core: &'a [HotCore],
    aux: &'a [HotAux],
    missions: &'a [MissionCom],
}

impl<'a> MovementColumns<'a> {
    #[inline]
    pub(crate) fn status(self, slot: EntitySlot) -> HotStatus {
        self.core[assert_live_slot(self.generations, slot)].status()
    }

    #[inline]
    pub(crate) fn health(self, slot: EntitySlot) -> Health {
        self.core[assert_live_slot(self.generations, slot)].health()
    }

    #[inline]
    pub(crate) fn is_alive(self, slot: EntitySlot) -> bool {
        self.core[assert_live_slot(self.generations, slot)].is_alive()
    }

    #[inline]
    pub(crate) fn mission(self, slot: EntitySlot) -> MissionCom {
        self.missions[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn body_facing(self, slot: EntitySlot) -> FacingClass {
        self.core[assert_live_slot(self.generations, slot)].body_facing()
    }

    #[inline]
    pub(crate) fn has_attack_target(self, slot: EntitySlot) -> bool {
        self.core[assert_live_slot(self.generations, slot)]
            .attack_target()
            .target()
            .is_some()
    }

    #[inline]
    pub(crate) fn body_frame_counter(self, slot: EntitySlot) -> BodyFrameCounter {
        self.aux[assert_live_slot(self.generations, slot)].body_frame_counter()
    }

    #[inline]
    pub(crate) fn move_sound(self, slot: EntitySlot) -> MoveSoundState {
        self.aux[assert_live_slot(self.generations, slot)].move_sound()
    }
}

/// Narrow slot-indexed read view of AI / steady / quiet-unit hot columns.
#[derive(Clone, Copy)]
pub struct AiColumns<'a> {
    generations: &'a [Option<NonZeroU32>],
    core: &'a [HotCore],
    aux: &'a [HotAux],
    missions: &'a [MissionCom],
}

impl<'a> AiColumns<'a> {
    #[inline]
    pub(crate) fn status(self, slot: EntitySlot) -> HotStatus {
        self.core[assert_live_slot(self.generations, slot)].status()
    }

    #[inline]
    pub(crate) fn health(self, slot: EntitySlot) -> Health {
        self.core[assert_live_slot(self.generations, slot)].health()
    }

    #[inline]
    pub(crate) fn is_alive(self, slot: EntitySlot) -> bool {
        self.core[assert_live_slot(self.generations, slot)].is_alive()
    }

    #[inline]
    pub(crate) fn mission(self, slot: EntitySlot) -> MissionCom {
        self.missions[assert_live_slot(self.generations, slot)]
    }

    #[inline]
    pub(crate) fn body_facing(self, slot: EntitySlot) -> FacingClass {
        self.core[assert_live_slot(self.generations, slot)].body_facing()
    }

    #[inline]
    pub(crate) fn attack_target(self, slot: EntitySlot) -> TarCom {
        self.core[assert_live_slot(self.generations, slot)].attack_target()
    }

    #[inline]
    pub(crate) fn move_sound(self, slot: EntitySlot) -> MoveSoundState {
        self.aux[assert_live_slot(self.generations, slot)].move_sound()
    }

    #[inline]
    pub(crate) fn unit_death_counter(self, slot: EntitySlot) -> UnitDeathCounter {
        self.aux[assert_live_slot(self.generations, slot)].unit_death_counter()
    }

    #[inline]
    pub(crate) fn stage(self, slot: EntitySlot) -> StageClass {
        self.aux[assert_live_slot(self.generations, slot)].stage()
    }

    #[inline]
    pub(crate) fn turret_rotation_latch(self, slot: EntitySlot) -> TurretRotationLatch {
        self.core[assert_live_slot(self.generations, slot)].turret_rotation_latch()
    }
}

/// One entity's narrow presentation-facing hot columns read directly by slot.
#[derive(Debug, Clone, Copy)]
pub struct PresentationHot {
    status: HotStatus,
    health: Health,
    mission: MissionCom,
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
    pub const fn health(self) -> Health {
        self.health
    }

    #[inline]
    pub const fn is_alive(self) -> bool {
        self.health.is_alive()
    }

    #[inline]
    pub const fn mission(self) -> MissionCom {
        self.mission
    }

    #[inline]
    pub fn current_mission(self) -> MissionType {
        self.mission.known_current()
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
    entities: &'a [Option<GameEntity>],
    core: &'a [HotCore],
    aux: &'a [HotAux],
    missions: &'a [MissionCom],
}

impl<'a> PresentationColumns<'a> {
    #[inline]
    fn hot_at(self, slot: usize) -> PresentationHot {
        let core = self.core[slot];
        let aux = self.aux[slot];
        let mission = self.missions[slot];
        PresentationHot {
            status: core.status(),
            health: core.health(),
            mission,
            body_facing: core.body_facing(),
            attack_target: core.attack_target(),
            body_frame_counter: aux.body_frame_counter(),
            unit_firing_counter: aux.unit_firing_counter(),
            unit_death_counter: aux.unit_death_counter(),
            foot_occupation_enabled: core.foot_occupation_enabled(),
            last_fire_frame: aux.last_fire_frame(),
            stage: aux.stage(),
            flashing: aux.flashing(),
            ion_blast_lift: core.ion_blast_lift(),
            airstrike_tint: aux.airstrike_tint(),
            turret_anim_frame: aux.turret_anim_frame(),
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
            let entity = self.entities[slot].as_ref()?;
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
            core: self.cols.hot.core_slice(),
            entities: &self.cols.entities,
        }
    }

    /// Primary hot cohort for `stable_id` in one lookup and one cache line.
    #[inline]
    pub fn core_of(&self, stable_id: u64) -> Option<HotCore> {
        let slot = self.slot(stable_id)? as usize;
        Some(self.cols.hot.core(slot))
    }

    /// Primary hot cohort at a live [`EntitySlot`] in one cache line.
    #[inline]
    pub(crate) fn core_at(&self, slot: EntitySlot) -> HotCore {
        self.check_attached();
        debug_assert!(
            self.slot_matches(slot),
            "stale EntitySlot {slot:?} read from EntityStore::core_at"
        );
        self.cols.hot.core(slot.index())
    }

    /// Borrow the two columns used in a cell entry check. Many occupants
    /// only need their owner and category, so defer loading either column.
    #[inline]
    pub(crate) fn entry_columns_at(&self, slot: EntitySlot) -> (&HotCore, &MissionCom) {
        self.check_attached();
        let index = assert_live_slot(&self.cols.generations, slot);
        (
            &self.cols.hot.core_slice()[index],
            &self.cols.hot.missions_slice()[index],
        )
    }

    /// Secondary hot cohort at a live [`EntitySlot`] in one cache line.
    #[inline]
    pub(crate) fn aux_at(&self, slot: EntitySlot) -> HotAux {
        self.check_attached();
        debug_assert!(
            self.slot_matches(slot),
            "stale EntitySlot {slot:?} read from EntityStore::aux_at"
        );
        self.cols.hot.aux(slot.index())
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

    /// Dense [`Health`] for `stable_id` without touching its cold record.
    #[inline]
    pub fn health(&self, stable_id: u64) -> Option<Health> {
        let slot = self.slot(stable_id)? as usize;
        Some(self.cols.hot.health(slot))
    }

    /// Dense [`Health`] at a live [`EntitySlot`] without hashing `stable_id`.
    #[inline]
    pub(crate) fn health_at(&self, slot: EntitySlot) -> Health {
        self.check_attached();
        debug_assert!(
            self.slot_matches(slot),
            "stale EntitySlot {slot:?} read from EntityStore::health_at"
        );
        self.cols.hot.health(slot.index())
    }

    /// Whether `stable_id` is stored with positive health (`health > 0`),
    /// without touching its cold record.
    #[inline]
    pub fn is_alive(&self, stable_id: u64) -> bool {
        self.health(stable_id).is_some_and(Health::is_alive)
    }

    /// Dense [`MissionCom`] for `stable_id` without touching its cold record.
    #[inline]
    pub fn mission(&self, stable_id: u64) -> Option<MissionCom> {
        let slot = self.slot(stable_id)? as usize;
        Some(self.cols.hot.mission(slot))
    }

    /// Dense [`MissionCom`] at a live [`EntitySlot`] without hashing `stable_id`.
    #[inline]
    pub(crate) fn mission_at(&self, slot: EntitySlot) -> MissionCom {
        self.check_attached();
        debug_assert!(
            self.slot_matches(slot),
            "stale EntitySlot {slot:?} read from EntityStore::mission_at"
        );
        self.cols.hot.mission(slot.index())
    }

    /// Committed known [`MissionType`] for `stable_id` without touching its
    /// cold record.
    #[inline]
    pub fn current_mission(&self, stable_id: u64) -> Option<MissionType> {
        Some(self.mission(stable_id)?.known_current())
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its packed [`HotCore`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_core(&self, stable_id: u64) -> Option<(&GameEntity, HotCore)> {
        let slot = self.slot(stable_id)? as usize;
        let entity = self.cols.entities[slot].as_ref()?;
        Some((entity, self.cols.hot.core(slot)))
    }

    /// One lookup for a member's record, combat state and mission. Team
    /// movement does not need the timers and effects in the other columns.
    #[inline]
    pub fn get_with_core_and_mission(
        &self,
        stable_id: u64,
    ) -> Option<(&GameEntity, &HotCore, &MissionCom)> {
        let slot = self.slot(stable_id)? as usize;
        Some((
            self.cols.entities[slot].as_ref()?,
            &self.cols.hot.core_slice()[slot],
            &self.cols.hot.missions_slice()[slot],
        ))
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its complete [`HotRow`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_hot(&self, stable_id: u64) -> Option<(&GameEntity, HotRow)> {
        let slot = self.slot(stable_id)? as usize;
        let entity = self.cols.entities[slot].as_ref()?;
        Some((entity, self.cols.hot.row(slot)))
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its packed [`HotStatus`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_status(&self, stable_id: u64) -> Option<(&GameEntity, HotStatus)> {
        let slot = self.slot(stable_id)? as usize;
        let entity = self.cols.entities[slot].as_ref()?;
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
        let core = self.cols.hot.core(slot as usize);
        core.status().is_live_on_map(core.is_alive())
    }

    #[inline]
    pub fn is_ai_alive(&self, stable_id: u64) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let idx = slot as usize;
        let core = self.cols.hot.core(idx);
        if !core.status().is_active() {
            return false;
        }
        if core.is_alive() {
            return true;
        }
        self.cols.entities[idx]
            .as_ref()
            .is_some_and(|entity| entity.crash.is_crashing())
    }

    /// Mission handler dispatch gate directly from dense hot columns without
    /// loading the cold `GameEntity` record.
    #[inline]
    pub(crate) fn mission_handler_due_at(&self, slot: EntitySlot, now: u32) -> bool {
        self.check_attached();
        debug_assert!(
            self.slot_matches(slot),
            "stale EntitySlot {slot:?} read from EntityStore::mission_handler_due_at"
        );
        let idx = slot.index();
        let core = self.cols.hot.core(idx);
        core.status().is_active()
            && core.is_alive()
            && self.cols.hot.mission(idx).dispatch_timer().due(now)
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn mission_handler_due(&self, stable_id: u64, now: u32) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let idx = slot as usize;
        let core = self.cols.hot.core(idx);
        core.status().is_active()
            && core.is_alive()
            && self.cols.hot.mission(idx).dispatch_timer().due(now)
    }

    /// Iterate live entities paired with their packed [`HotCore`] in ascending
    /// stable-ID slot order with zero ID hashing.
    #[inline]
    pub fn iter_with_core(
        &self,
    ) -> impl DoubleEndedIterator<Item = (u64, &GameEntity, HotCore)> {
        self.check_attached();
        self.cols
            .ids
            .iter()
            .zip(&self.cols.entities)
            .zip(self.cols.hot.core_slice())
            .filter_map(|((&id, entity), &core)| Some((id, entity.as_ref()?, core)))
    }

    /// Iterate live entities paired with their complete [`HotRow`] in ascending
    /// stable-ID slot order with zero ID hashing.
    #[inline]
    pub fn iter_with_hot(&self) -> impl DoubleEndedIterator<Item = (u64, &GameEntity, HotRow)> {
        self.check_attached();
        self.cols
            .ids
            .iter()
            .enumerate()
            .filter_map(|(slot, &id)| Some((id, self.cols.entities[slot].as_ref()?, self.cols.hot.row(slot))))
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
            .zip(self.cols.hot.core_slice())
            .filter_map(|((&id, entity), core)| Some((id, entity.as_ref()?, core.status())))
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
            .zip(self.cols.hot.core_slice())
            .filter(move |&((&stored, _), _)| stored == category)
            .filter_map(|((_, entity), core)| Some((entity.as_ref()?, core.status())))
    }

    /// Narrow slot-indexed column view for combat passes.
    #[inline]
    pub fn combat_columns(&self) -> CombatColumns<'_> {
        self.check_attached();
        CombatColumns {
            generations: &self.cols.generations,
            core: self.cols.hot.core_slice(),
            aux: self.cols.hot.aux_slice(),
            missions: self.cols.hot.missions_slice(),
        }
    }

    /// Narrow slot-indexed column view for movement passes.
    #[inline]
    pub fn movement_columns(&self) -> MovementColumns<'_> {
        self.check_attached();
        MovementColumns {
            generations: &self.cols.generations,
            core: self.cols.hot.core_slice(),
            aux: self.cols.hot.aux_slice(),
            missions: self.cols.hot.missions_slice(),
        }
    }

    /// Narrow slot-indexed column view for AI, steady, and quiet-unit passes.
    #[inline]
    pub fn ai_columns(&self) -> AiColumns<'_> {
        self.check_attached();
        AiColumns {
            generations: &self.cols.generations,
            core: self.cols.hot.core_slice(),
            aux: self.cols.hot.aux_slice(),
            missions: self.cols.hot.missions_slice(),
        }
    }

    /// Narrow column view for presentation frame capture.
    #[inline]
    pub fn presentation_columns(&self) -> PresentationColumns<'_> {
        self.check_attached();
        PresentationColumns {
            ids: &self.cols.ids,
            entities: &self.cols.entities,
            core: self.cols.hot.core_slice(),
            aux: self.cols.hot.aux_slice(),
            missions: self.cols.hot.missions_slice(),
        }
    }
}
