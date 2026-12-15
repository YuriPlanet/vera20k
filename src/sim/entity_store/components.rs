//! Dense slot-indexed SoA hot per-frame component columns owned by [`super::EntityStore`].
//!
//! Each column is a contiguous `Vec<T>` parallel to `Columns::ids` / `Columns::entities`,
//! indexed by an entity's storage slot. All storage fields remain private so writes go
//! through [`super::EntityStore`]'s closed owner operations (waking sleep/turn marks
//! without touching the cold `GameEntity` record).
//!
//! ## Dependency rules
//! - Part of `sim/`; depends only on `sim/` component owner types.
//! - `sim/` NEVER depends on `render/`, `ui/`, `audio/`, `net/`.

use std::num::NonZeroU32;

use crate::map::entities::EntityCategory;
use crate::sim::animation::{BodyFrameCounter, UnitDeathCounter, UnitFiringCounter};
use crate::sim::combat::{Health, TarCom};
use crate::sim::combat::gattling::TurretAnimCounter;
use crate::sim::combat::rof::RearmTimer;
use crate::sim::combat::world_fire::LastFireFrame;
use crate::sim::credit_income::ProduceCash;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::flashing::Flashing;
use crate::sim::house_threat::SpatialThreat;
use crate::sim::mission::{MissionCom, MissionId, MissionType};
use crate::sim::movement::FacingClass;
use crate::sim::movement::foot_mark::OccupationEnable;
use crate::sim::stage::StageClass;
use crate::sim::superweapon::airstrike_tint::AirstrikeTintState;
use crate::sim::world::unit_post::TurretRotationLatch;
use crate::sim::world::{MoveSoundState, MoverFacts, PassiveScan, TurretRotateLatch};

use super::hot_status::HotStatus;
use super::mut_views::{HotMut, MovementHotMut};

/// Generational storage slot handle within [`super::EntityStore`].
///
/// Pairs a dense column index with a unique nonzero generation assigned on
/// insertion so stale references (after removal, replacement, or compaction)
/// are detected instead of aliasing a reused slot. Saves and network commands
/// always use `u64` stable IDs; `EntitySlot` is strictly transient in-memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct EntitySlot {
    index: u32,
    generation: NonZeroU32,
}

const _: () = {
    assert!(std::mem::size_of::<EntitySlot>() == 8);
    assert!(std::mem::size_of::<Option<EntitySlot>>() == 8);
};

impl EntitySlot {
    #[inline]
    pub(super) const fn new(index: u32, generation: NonZeroU32) -> Self {
        Self { index, generation }
    }

    #[inline]
    pub(crate) const fn index(self) -> usize {
        self.index as usize
    }

    #[inline]
    pub(super) const fn raw(self) -> u32 {
        self.index
    }

    #[inline]
    pub(crate) const fn generation(self) -> NonZeroU32 {
        self.generation
    }
}

/// Complete snapshot of one entity's hot per-frame SoA components.
///
/// Closed-owner value type (`Copy`, all fields private): used at entity
/// construction, state hashing, idle-sleep checks, presentation capture, and
/// snapshot wire encoding/decoding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HotRow {
    body_frame_counter: BodyFrameCounter,
    unit_firing_counter: UnitFiringCounter,
    unit_death_counter: UnitDeathCounter,
    estimated_health: EstimatedHealth,
    turret_rotation_latch: TurretRotationLatch,
    last_fire_frame: LastFireFrame,
    turret_rotate_latch: TurretRotateLatch,
    airstrike_tint: AirstrikeTintState,
    mover_facts: MoverFacts,
    move_sound: MoveSoundState,
    passive_scan: PassiveScan,
    produce_cash: ProduceCash,
    turret_anim_frame: TurretAnimCounter,
    cached_spatial_threat: SpatialThreat,
    foot_occupation_enabled: OccupationEnable,
    ion_blast_lift: i8,
    flashing: Flashing,
    stage: StageClass,
    rearm_timer: RearmTimer,
    body_facing: FacingClass,
    attack_target: TarCom,
    status: HotStatus,
    health: Health,
    mission: MissionCom,
}

impl HotRow {
    /// Initial hot component row for a freshly constructed object at
    /// `construction_frame` with admitted `actual_health` and facing 0.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::sim) fn constructed(construction_frame: u32, actual_health: i32) -> Self {
        Self::constructed_with_facing(construction_frame, actual_health, 0)
    }

    /// Initial hot component row for a freshly constructed object at
    /// `construction_frame` with admitted `actual_health` and initial 8-bit `facing`.
    pub(in crate::sim) fn constructed_with_facing(
        construction_frame: u32,
        actual_health: i32,
        facing: u8,
    ) -> Self {
        Self {
            body_frame_counter: BodyFrameCounter::default(),
            unit_firing_counter: UnitFiringCounter::default(),
            unit_death_counter: UnitDeathCounter::default(),
            estimated_health: EstimatedHealth::from_raw(actual_health),
            turret_rotation_latch: TurretRotationLatch::default(),
            last_fire_frame: LastFireFrame::default(),
            turret_rotate_latch: TurretRotateLatch::default(),
            airstrike_tint: AirstrikeTintState::default(),
            mover_facts: MoverFacts::default(),
            move_sound: MoveSoundState::default(),
            passive_scan: PassiveScan::new(construction_frame),
            produce_cash: ProduceCash::new(construction_frame),
            turret_anim_frame: TurretAnimCounter::default(),
            cached_spatial_threat: SpatialThreat::default(),
            foot_occupation_enabled: OccupationEnable::constructed(),
            ion_blast_lift: 0,
            flashing: Flashing::default(),
            stage: StageClass::constructed(construction_frame as i32),
            rearm_timer: RearmTimer::new(construction_frame as i32),
            body_facing: FacingClass::new(u16::from(facing) << 8, 0),
            attack_target: TarCom::default(),
            status: HotStatus::default(),
            health: Health::new(actual_health),
            mission: MissionCom::at_frame(construction_frame),
        }
    }

    /// Reconstruct from every wire-decoded component.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::sim) const fn from_parts(
        body_frame_counter: BodyFrameCounter,
        unit_firing_counter: UnitFiringCounter,
        unit_death_counter: UnitDeathCounter,
        estimated_health: EstimatedHealth,
        turret_rotation_latch: TurretRotationLatch,
        last_fire_frame: LastFireFrame,
        turret_rotate_latch: TurretRotateLatch,
        airstrike_tint: AirstrikeTintState,
        mover_facts: MoverFacts,
        move_sound: MoveSoundState,
        passive_scan: PassiveScan,
        produce_cash: ProduceCash,
        turret_anim_frame: TurretAnimCounter,
        cached_spatial_threat: SpatialThreat,
        foot_occupation_enabled: OccupationEnable,
        ion_blast_lift: i8,
        flashing: Flashing,
        stage: StageClass,
        rearm_timer: RearmTimer,
        body_facing: FacingClass,
        attack_target: TarCom,
        status: HotStatus,
        health: Health,
        mission: MissionCom,
    ) -> Self {
        Self {
            body_frame_counter,
            unit_firing_counter,
            unit_death_counter,
            estimated_health,
            turret_rotation_latch,
            last_fire_frame,
            turret_rotate_latch,
            airstrike_tint,
            mover_facts,
            move_sound,
            passive_scan,
            produce_cash,
            turret_anim_frame,
            cached_spatial_threat,
            foot_occupation_enabled,
            ion_blast_lift,
            flashing,
            stage,
            rearm_timer,
            body_facing,
            attack_target,
            status,
            health,
            mission,
        }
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
    pub const fn estimated_health(self) -> EstimatedHealth {
        self.estimated_health
    }

    #[inline]
    pub(crate) const fn turret_rotation_latch(self) -> TurretRotationLatch {
        self.turret_rotation_latch
    }

    #[inline]
    pub const fn last_fire_frame(self) -> LastFireFrame {
        self.last_fire_frame
    }

    #[inline]
    pub(crate) const fn turret_rotate_latch(self) -> TurretRotateLatch {
        self.turret_rotate_latch
    }

    #[inline]
    pub const fn airstrike_tint(self) -> AirstrikeTintState {
        self.airstrike_tint
    }

    #[inline]
    pub(crate) const fn mover_facts(self) -> MoverFacts {
        self.mover_facts
    }

    #[inline]
    pub const fn move_sound(self) -> MoveSoundState {
        self.move_sound
    }

    #[inline]
    pub const fn passive_scan(self) -> PassiveScan {
        self.passive_scan
    }

    /// Re-arm the passive-scan timer a constructor installed, for Phobos'
    /// `[General]`/TechnoType `DistributeTargetingFrame=` first-scan spread
    /// (`TechnoClass_Init` `0x006F42F7`).
    #[inline]
    pub(in crate::sim) fn arm_passive_scan_timer(&mut self, start: u32, duration: u32) {
        self.passive_scan.arm_timer(start, duration);
    }

    #[inline]
    pub(crate) const fn produce_cash(self) -> ProduceCash {
        self.produce_cash
    }

    #[inline]
    pub const fn turret_anim_frame(self) -> TurretAnimCounter {
        self.turret_anim_frame
    }

    #[inline]
    pub(crate) const fn cached_spatial_threat(self) -> SpatialThreat {
        self.cached_spatial_threat
    }

    #[inline]
    pub(crate) const fn foot_occupation_enabled(self) -> OccupationEnable {
        self.foot_occupation_enabled
    }

    #[inline]
    pub const fn foot_occupation_enabled_flag(self) -> bool {
        self.foot_occupation_enabled.get()
    }

    #[inline]
    pub const fn ion_blast_lift_pixels(self) -> i8 {
        self.ion_blast_lift
    }

    #[inline]
    pub const fn flashing(self) -> Flashing {
        self.flashing
    }

    #[inline]
    pub const fn stage(self) -> StageClass {
        self.stage
    }

    #[inline]
    pub const fn rearm_timer(self) -> RearmTimer {
        self.rearm_timer
    }

    #[inline]
    pub const fn body_facing(self) -> FacingClass {
        self.body_facing
    }

    #[inline]
    pub fn body_facing_current(self, frame: u32) -> u16 {
        self.body_facing.current(frame)
    }

    #[inline]
    pub fn body_facing_current_ares(self, frame: u32) -> u16 {
        self.body_facing.current_ares(frame)
    }

    #[inline]
    pub fn body_facing_byte(self, frame: u32) -> u8 {
        (self.body_facing.current(frame) >> 8) as u8
    }

    #[inline]
    pub const fn attack_target(self) -> TarCom {
        self.attack_target
    }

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
    pub fn effective_mission(self) -> MissionId {
        self.mission.effective()
    }

    /// Borrow the row's packed hot status during construction before insertion.
    #[inline]
    pub(in crate::sim) fn status_mut(&mut self) -> &mut HotStatus {
        &mut self.status
    }

    /// Borrow the row's health during construction before insertion.
    #[inline]
    pub(in crate::sim) fn health_mut(&mut self) -> &mut Health {
        &mut self.health
    }

    /// Borrow the row's mission state during construction before insertion.
    #[inline]
    pub(in crate::sim) fn mission_mut(&mut self) -> &mut MissionCom {
        &mut self.mission
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn status_mut_for_test(&mut self) -> &mut HotStatus {
        &mut self.status
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn health_mut_for_test(&mut self) -> &mut Health {
        &mut self.health
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn mission_mut_for_test(&mut self) -> &mut MissionCom {
        &mut self.mission
    }

    /// Borrow the row's body facing during entity construction before insertion.
    #[inline]
    pub(in crate::sim) fn body_facing_mut(&mut self) -> &mut FacingClass {
        &mut self.body_facing
    }

    /// Configure the class constructor's body turn rate on the row before insertion.
    #[inline]
    pub(in crate::sim) fn configure_body_facing_rot(
        &mut self,
        category: EntityCategory,
        type_rot: i32,
    ) {
        self.body_facing
            .set_rot(if category == EntityCategory::Infantry {
                127
            } else {
                type_rot
            });
    }

    /// Advance the row's stage clock, as a counted steady visit leaves it.
    pub(in crate::sim) fn advance_stage(&mut self, now: i32) -> bool {
        self.stage.advance(now)
    }

    /// Construction stamp for `MoverFacts` before insertion into `EntityStore`.
    pub(in crate::sim) fn stamp_mover_facts(&mut self, facts: MoverFacts) {
        self.mover_facts = facts;
    }

    /// Re-seed `estimated_health` from `actual_health` right before storing a
    /// newly constructed entity whose pre-store health may have been converted.
    pub(in crate::sim) fn sync_constructed_estimated_health(&mut self, actual_health: i32) {
        self.estimated_health = EstimatedHealth::from_raw(actual_health);
    }

    /// [`EstimatedHealth::recover`] on the row's estimate, as a counted
    /// steady visit leaves it (`world::steady_ai`).
    pub(in crate::sim) fn recover_estimated_health(
        &mut self,
        actual_health: i32,
        binary_frame: u32,
    ) {
        self.estimated_health.recover(actual_health, binary_frame);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_move_sound_for_test(&mut self) {
        self.move_sound = MoveSoundState::default();
    }
}

/// Primary cache-line-packed hot component cohort (`<= 96` bytes, fitting
/// inside a single desktop cache line).
///
/// Groups the fields read together on random-slot gathers (pathfinding
/// blockers, firing legality, movement admission, targeting, checksums) so
/// hot passes pay one cache-line fetch instead of 6–8 scattered `Vec` misses.
/// All fields remain private so column ownership stays closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HotCore {
    status: HotStatus,
    health: Health,
    body_facing: FacingClass,
    attack_target: TarCom,
    rearm_timer: RearmTimer,
    mover_facts: MoverFacts,
    estimated_health: EstimatedHealth,
    foot_occupation_enabled: OccupationEnable,
    ion_blast_lift: i8,
    turret_rotation_latch: TurretRotationLatch,
}

const _: () = {
    assert!(std::mem::size_of::<HotCore>() <= 96);
};

impl HotCore {
    #[inline]
    pub(super) fn ground_facing_mut(&mut self) -> &mut FacingClass {
        &mut self.body_facing
    }

    #[inline]
    pub(super) fn clear_ion_blast_lift(&mut self) {
        self.ion_blast_lift = 0;
    }

    #[inline]
    pub(super) fn turret_rotation_latch_mut(&mut self) -> &mut TurretRotationLatch {
        &mut self.turret_rotation_latch
    }

    #[cfg(all(test, tests_sim_world_c_o))]
    pub(crate) fn for_entry_test(
        mover_facts: MoverFacts,
        body_facing: FacingClass,
        status: HotStatus,
        occupied: bool,
    ) -> Self {
        let mut core = Self {
            mover_facts,
            body_facing,
            status,
            ..Self::default()
        };
        if !occupied {
            core.foot_occupation_enabled.suspend();
        }
        core
    }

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
    pub const fn body_facing(self) -> FacingClass {
        self.body_facing
    }

    #[inline]
    pub const fn attack_target(self) -> TarCom {
        self.attack_target
    }

    #[inline]
    pub const fn rearm_timer(self) -> RearmTimer {
        self.rearm_timer
    }

    #[inline]
    pub(crate) const fn mover_facts(self) -> MoverFacts {
        self.mover_facts
    }

    #[inline]
    pub(crate) const fn foot_occupation_enabled(self) -> OccupationEnable {
        self.foot_occupation_enabled
    }

    #[inline]
    pub const fn ion_blast_lift(self) -> i8 {
        self.ion_blast_lift
    }

    #[inline]
    pub(crate) const fn turret_rotation_latch(self) -> TurretRotationLatch {
        self.turret_rotation_latch
    }
}

/// Secondary cache-line-packed hot cohort for per-frame animation counters,
/// stage clock, timers, and presentation latches.
///
/// Packing these 13 small components into one contiguous `Vec<HotAux>` cuts
/// state hashing, presentation capture, and firing/AI counter reads from 13
/// separate cache-line fetches down to one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HotAux {
    stage: StageClass,
    passive_scan: PassiveScan,
    produce_cash: ProduceCash,
    move_sound: MoveSoundState,
    flashing: Flashing,
    airstrike_tint: AirstrikeTintState,
    cached_spatial_threat: SpatialThreat,
    body_frame_counter: BodyFrameCounter,
    unit_firing_counter: UnitFiringCounter,
    unit_death_counter: UnitDeathCounter,
    last_fire_frame: LastFireFrame,
    turret_rotate_latch: TurretRotateLatch,
    turret_anim_frame: TurretAnimCounter,
}

impl HotAux {
    #[inline]
    pub(crate) const fn stage(self) -> StageClass {
        self.stage
    }

    #[inline]
    pub(super) fn stage_mut(&mut self) -> &mut StageClass {
        &mut self.stage
    }

    #[inline]
    pub(super) fn body_frame_counter_mut(&mut self) -> &mut BodyFrameCounter {
        &mut self.body_frame_counter
    }

    #[inline]
    pub(super) fn move_sound_mut(&mut self) -> &mut MoveSoundState {
        &mut self.move_sound
    }

    #[inline]
    pub(super) fn turret_anim_frame_mut(&mut self) -> &mut TurretAnimCounter {
        &mut self.turret_anim_frame
    }

    #[inline]
    pub(crate) const fn move_sound(self) -> MoveSoundState {
        self.move_sound
    }

    #[inline]
    pub(crate) const fn flashing(self) -> Flashing {
        self.flashing
    }

    #[inline]
    pub(crate) const fn airstrike_tint(self) -> AirstrikeTintState {
        self.airstrike_tint
    }

    #[inline]
    pub(crate) const fn body_frame_counter(self) -> BodyFrameCounter {
        self.body_frame_counter
    }

    #[inline]
    pub(crate) const fn unit_firing_counter(self) -> UnitFiringCounter {
        self.unit_firing_counter
    }

    #[inline]
    pub(crate) const fn unit_death_counter(self) -> UnitDeathCounter {
        self.unit_death_counter
    }

    #[inline]
    pub(crate) const fn last_fire_frame(self) -> LastFireFrame {
        self.last_fire_frame
    }

    #[inline]
    pub(crate) const fn turret_anim_frame(self) -> TurretAnimCounter {
        self.turret_anim_frame
    }
}

/// Dense parallel SoA component cohorts owned by [`super::EntityStore`].
///
/// Every cohort has length equal to `Columns::ids.len()`. Removed slots keep
/// inert values until `EntityStore::compact` drops empty slots across all
/// cohorts in lockstep.
#[derive(Debug, Clone, Default)]
pub(super) struct HotComponents {
    core: Vec<HotCore>,
    aux: Vec<HotAux>,
    missions: Vec<MissionCom>,
}

impl HotComponents {
    #[inline]
    fn split_row(row: HotRow) -> (HotCore, HotAux, MissionCom) {
        (
            HotCore {
                status: row.status,
                health: row.health,
                body_facing: row.body_facing,
                attack_target: row.attack_target,
                rearm_timer: row.rearm_timer,
                mover_facts: row.mover_facts,
                estimated_health: row.estimated_health,
                foot_occupation_enabled: row.foot_occupation_enabled,
                ion_blast_lift: row.ion_blast_lift,
                turret_rotation_latch: row.turret_rotation_latch,
            },
            HotAux {
                stage: row.stage,
                passive_scan: row.passive_scan,
                produce_cash: row.produce_cash,
                move_sound: row.move_sound,
                flashing: row.flashing,
                airstrike_tint: row.airstrike_tint,
                cached_spatial_threat: row.cached_spatial_threat,
                body_frame_counter: row.body_frame_counter,
                unit_firing_counter: row.unit_firing_counter,
                unit_death_counter: row.unit_death_counter,
                last_fire_frame: row.last_fire_frame,
                turret_rotate_latch: row.turret_rotate_latch,
                turret_anim_frame: row.turret_anim_frame,
            },
            row.mission,
        )
    }

    pub(super) fn reserve(&mut self, additional: usize) {
        self.core.reserve(additional);
        self.aux.reserve(additional);
        self.missions.reserve(additional);
    }

    pub(super) fn push(&mut self, row: HotRow) {
        let (core, aux, mission) = Self::split_row(row);
        self.core.push(core);
        self.aux.push(aux);
        self.missions.push(mission);
    }

    pub(super) fn insert(&mut self, slot: usize, row: HotRow) {
        let (core, aux, mission) = Self::split_row(row);
        self.core.insert(slot, core);
        self.aux.insert(slot, aux);
        self.missions.insert(slot, mission);
    }

    #[inline]
    pub(super) fn write_row(&mut self, slot: usize, row: HotRow) {
        let (core, aux, mission) = Self::split_row(row);
        self.core[slot] = core;
        self.aux[slot] = aux;
        self.missions[slot] = mission;
    }

    #[inline]
    pub(super) fn row(&self, slot: usize) -> HotRow {
        let core = self.core[slot];
        let aux = self.aux[slot];
        let mission = self.missions[slot];
        HotRow {
            body_frame_counter: aux.body_frame_counter,
            unit_firing_counter: aux.unit_firing_counter,
            unit_death_counter: aux.unit_death_counter,
            estimated_health: core.estimated_health,
            turret_rotation_latch: core.turret_rotation_latch,
            last_fire_frame: aux.last_fire_frame,
            turret_rotate_latch: aux.turret_rotate_latch,
            airstrike_tint: aux.airstrike_tint,
            mover_facts: core.mover_facts,
            move_sound: aux.move_sound,
            passive_scan: aux.passive_scan,
            produce_cash: aux.produce_cash,
            turret_anim_frame: aux.turret_anim_frame,
            cached_spatial_threat: aux.cached_spatial_threat,
            foot_occupation_enabled: core.foot_occupation_enabled,
            ion_blast_lift: core.ion_blast_lift,
            flashing: aux.flashing,
            stage: aux.stage,
            rearm_timer: core.rearm_timer,
            body_facing: core.body_facing,
            attack_target: core.attack_target,
            status: core.status,
            health: core.health,
            mission,
        }
    }

    pub(super) fn swap(&mut self, a: usize, b: usize) {
        self.core.swap(a, b);
        self.aux.swap(a, b);
        self.missions.swap(a, b);
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.core.truncate(len);
        self.aux.truncate(len);
        self.missions.truncate(len);
    }

    #[inline]
    pub(super) fn core(&self, slot: usize) -> HotCore {
        self.core[slot]
    }

    #[inline]
    pub(super) fn aux(&self, slot: usize) -> HotAux {
        self.aux[slot]
    }

    #[inline]
    pub(super) fn ground_cores_mut(&mut self) -> &mut [HotCore] {
        &mut self.core
    }

    #[inline]
    pub(super) fn core_slice(&self) -> &[HotCore] {
        &self.core
    }

    #[inline]
    pub(super) fn aux_slice(&self) -> &[HotAux] {
        &self.aux
    }

    #[inline]
    pub(super) fn missions_slice(&self) -> &[MissionCom] {
        &self.missions
    }

    #[inline]
    pub(super) fn body_frame_counter(&self, slot: usize) -> BodyFrameCounter {
        self.aux[slot].body_frame_counter
    }
    #[inline]
    pub(super) fn body_frame_counter_mut(&mut self, slot: usize) -> &mut BodyFrameCounter {
        &mut self.aux[slot].body_frame_counter
    }

    #[inline]
    pub(super) fn unit_firing_counter(&self, slot: usize) -> UnitFiringCounter {
        self.aux[slot].unit_firing_counter
    }
    #[inline]
    pub(super) fn unit_firing_counter_mut(&mut self, slot: usize) -> &mut UnitFiringCounter {
        &mut self.aux[slot].unit_firing_counter
    }

    #[inline]
    pub(super) fn unit_death_counter(&self, slot: usize) -> UnitDeathCounter {
        self.aux[slot].unit_death_counter
    }
    #[inline]
    pub(super) fn unit_death_counter_mut(&mut self, slot: usize) -> &mut UnitDeathCounter {
        &mut self.aux[slot].unit_death_counter
    }

    #[inline]
    pub(super) fn estimated_health(&self, slot: usize) -> EstimatedHealth {
        self.core[slot].estimated_health
    }
    #[inline]
    pub(super) fn estimated_health_mut(&mut self, slot: usize) -> &mut EstimatedHealth {
        &mut self.core[slot].estimated_health
    }

    #[inline]
    pub(super) fn turret_rotation_latch(&self, slot: usize) -> TurretRotationLatch {
        self.core[slot].turret_rotation_latch
    }
    #[inline]
    pub(super) fn turret_rotation_latch_mut(&mut self, slot: usize) -> &mut TurretRotationLatch {
        &mut self.core[slot].turret_rotation_latch
    }

    #[inline]
    pub(super) fn last_fire_frame(&self, slot: usize) -> LastFireFrame {
        self.aux[slot].last_fire_frame
    }
    #[inline]
    pub(super) fn last_fire_frame_mut(&mut self, slot: usize) -> &mut LastFireFrame {
        &mut self.aux[slot].last_fire_frame
    }

    #[inline]
    pub(super) fn turret_rotate_latch(&self, slot: usize) -> TurretRotateLatch {
        self.aux[slot].turret_rotate_latch
    }
    #[inline]
    pub(super) fn turret_rotate_latch_mut(&mut self, slot: usize) -> &mut TurretRotateLatch {
        &mut self.aux[slot].turret_rotate_latch
    }

    #[inline]
    pub(super) fn airstrike_tint(&self, slot: usize) -> AirstrikeTintState {
        self.aux[slot].airstrike_tint
    }
    #[inline]
    pub(super) fn airstrike_tint_mut(&mut self, slot: usize) -> &mut AirstrikeTintState {
        &mut self.aux[slot].airstrike_tint
    }

    #[inline]
    pub(super) fn mover_facts(&self, slot: usize) -> MoverFacts {
        self.core[slot].mover_facts
    }
    #[inline]
    pub(super) fn mover_facts_mut(&mut self, slot: usize) -> &mut MoverFacts {
        &mut self.core[slot].mover_facts
    }

    #[inline]
    pub(super) fn move_sound(&self, slot: usize) -> MoveSoundState {
        self.aux[slot].move_sound
    }
    #[inline]
    pub(super) fn move_sound_mut(&mut self, slot: usize) -> &mut MoveSoundState {
        &mut self.aux[slot].move_sound
    }

    #[inline]
    pub(super) fn passive_scan(&self, slot: usize) -> PassiveScan {
        self.aux[slot].passive_scan
    }
    #[inline]
    pub(super) fn passive_scan_mut(&mut self, slot: usize) -> &mut PassiveScan {
        &mut self.aux[slot].passive_scan
    }

    #[inline]
    pub(super) fn produce_cash(&self, slot: usize) -> ProduceCash {
        self.aux[slot].produce_cash
    }
    #[inline]
    pub(super) fn produce_cash_mut(&mut self, slot: usize) -> &mut ProduceCash {
        &mut self.aux[slot].produce_cash
    }

    #[inline]
    pub(super) fn turret_anim_frame(&self, slot: usize) -> TurretAnimCounter {
        self.aux[slot].turret_anim_frame
    }
    #[inline]
    pub(super) fn turret_anim_frame_mut(&mut self, slot: usize) -> &mut TurretAnimCounter {
        &mut self.aux[slot].turret_anim_frame
    }

    #[inline]
    pub(super) fn cached_spatial_threat(&self, slot: usize) -> SpatialThreat {
        self.aux[slot].cached_spatial_threat
    }
    #[inline]
    pub(super) fn cached_spatial_threat_mut(&mut self, slot: usize) -> &mut SpatialThreat {
        &mut self.aux[slot].cached_spatial_threat
    }

    #[inline]
    pub(super) fn foot_occupation_enabled(&self, slot: usize) -> OccupationEnable {
        self.core[slot].foot_occupation_enabled
    }
    #[inline]
    pub(super) fn foot_occupation_enabled_mut(&mut self, slot: usize) -> &mut OccupationEnable {
        &mut self.core[slot].foot_occupation_enabled
    }

    #[inline]
    pub(super) fn ion_blast_lift(&self, slot: usize) -> i8 {
        self.core[slot].ion_blast_lift
    }
    #[inline]
    pub(super) fn lift_by_ion_blast(&mut self, slot: usize, pixels: i8) {
        self.core[slot].ion_blast_lift = pixels;
    }
    #[inline]
    pub(super) fn clear_ion_blast_lift(&mut self, slot: usize) {
        self.core[slot].ion_blast_lift = 0;
    }

    #[inline]
    pub(super) fn flashing(&self, slot: usize) -> Flashing {
        self.aux[slot].flashing
    }
    #[inline]
    pub(super) fn flashing_mut(&mut self, slot: usize) -> &mut Flashing {
        &mut self.aux[slot].flashing
    }

    #[inline]
    pub(super) fn stage(&self, slot: usize) -> StageClass {
        self.aux[slot].stage
    }
    #[cfg(test)]
    #[inline]
    pub(super) fn stage_ref(&self, slot: usize) -> &StageClass {
        &self.aux[slot].stage
    }
    #[inline]
    pub(super) fn stage_mut(&mut self, slot: usize) -> &mut StageClass {
        &mut self.aux[slot].stage
    }

    #[inline]
    pub(super) fn aux_mut_slice(&mut self) -> &mut [HotAux] {
        &mut self.aux
    }

    /// The three cohorts at once, for writers that split them by slot range.
    #[inline]
    pub(super) fn cohorts_mut(&mut self) -> (&mut [HotCore], &mut [HotAux], &mut [MissionCom]) {
        (&mut self.core, &mut self.aux, &mut self.missions)
    }

    #[inline]
    pub(super) fn rearm_timer(&self, slot: usize) -> RearmTimer {
        self.core[slot].rearm_timer
    }
    #[inline]
    pub(super) fn rearm_timer_mut(&mut self, slot: usize) -> &mut RearmTimer {
        &mut self.core[slot].rearm_timer
    }

    #[inline]
    pub(super) fn body_facing(&self, slot: usize) -> FacingClass {
        self.core[slot].body_facing
    }
    #[inline]
    pub(super) fn body_facing_ref(&self, slot: usize) -> &FacingClass {
        &self.core[slot].body_facing
    }
    #[inline]
    pub(super) fn body_facing_mut(&mut self, slot: usize) -> &mut FacingClass {
        &mut self.core[slot].body_facing
    }

    #[inline]
    pub(super) fn attack_target(&self, slot: usize) -> TarCom {
        self.core[slot].attack_target
    }
    #[inline]
    pub(super) fn attack_target_mut(&mut self, slot: usize) -> &mut TarCom {
        &mut self.core[slot].attack_target
    }
    #[inline]
    pub(super) fn attack_target_and_passive_scan_mut(
        &mut self,
        slot: usize,
    ) -> (&mut TarCom, &mut PassiveScan) {
        (
            &mut self.core[slot].attack_target,
            &mut self.aux[slot].passive_scan,
        )
    }

    #[inline]
    pub(super) fn status(&self, slot: usize) -> HotStatus {
        self.core[slot].status
    }
    #[inline]
    pub(super) fn status_mut(&mut self, slot: usize) -> &mut HotStatus {
        &mut self.core[slot].status
    }

    #[inline]
    pub(super) fn health(&self, slot: usize) -> Health {
        self.core[slot].health
    }
    #[inline]
    pub(super) fn health_mut(&mut self, slot: usize) -> &mut Health {
        &mut self.core[slot].health
    }

    #[inline]
    pub(super) fn mission(&self, slot: usize) -> MissionCom {
        self.missions[slot]
    }
    #[inline]
    pub(super) fn mission_mut(&mut self, slot: usize) -> &mut MissionCom {
        &mut self.missions[slot]
    }

    #[inline]
    pub(super) fn hot_mut(&mut self, slot: usize) -> HotMut<'_> {
        let core = &mut self.core[slot];
        let aux = &mut self.aux[slot];
        let mission = &mut self.missions[slot];
        HotMut::from_parts(
            &mut core.status,
            &mut core.health,
            mission,
            &mut core.body_facing,
            &mut core.attack_target,
            &mut core.rearm_timer,
            &mut aux.stage,
        )
    }

    #[inline]
    pub(super) fn movement_hot_mut(&mut self, slot: usize) -> MovementHotMut<'_> {
        let core = &mut self.core[slot];
        MovementHotMut::from_parts(&mut core.status, &mut core.body_facing)
    }
}
