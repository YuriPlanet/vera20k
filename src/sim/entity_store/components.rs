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
use crate::sim::combat::TarCom;
use crate::sim::combat::gattling::TurretAnimCounter;
use crate::sim::combat::rof::RearmTimer;
use crate::sim::combat::world_fire::LastFireFrame;
use crate::sim::credit_income::ProduceCash;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::flashing::Flashing;
use crate::sim::house_threat::SpatialThreat;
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
}

impl HotRow {
    /// Initial hot component row for a freshly constructed object at
    /// `construction_frame` with admitted `actual_health` and facing 0.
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

    /// Borrow the row's packed hot status during construction before insertion.
    #[inline]
    pub(in crate::sim) fn status_mut(&mut self) -> &mut HotStatus {
        &mut self.status
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn status_mut_for_test(&mut self) -> &mut HotStatus {
        &mut self.status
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

/// Dense parallel SoA component columns owned by [`super::EntityStore`].
///
/// Every column has length equal to `Columns::ids.len()`. Removed slots keep
/// inert values until `EntityStore::compact` drops empty slots across all
/// columns in lockstep.
#[derive(Debug, Clone, Default)]
pub(super) struct HotComponents {
    body_frame_counters: Vec<BodyFrameCounter>,
    unit_firing_counters: Vec<UnitFiringCounter>,
    unit_death_counters: Vec<UnitDeathCounter>,
    estimated_healths: Vec<EstimatedHealth>,
    turret_rotation_latches: Vec<TurretRotationLatch>,
    last_fire_frames: Vec<LastFireFrame>,
    turret_rotate_latches: Vec<TurretRotateLatch>,
    airstrike_tints: Vec<AirstrikeTintState>,
    mover_facts: Vec<MoverFacts>,
    move_sounds: Vec<MoveSoundState>,
    passive_scans: Vec<PassiveScan>,
    produce_cash: Vec<ProduceCash>,
    turret_anim_frames: Vec<TurretAnimCounter>,
    cached_spatial_threats: Vec<SpatialThreat>,
    foot_occupation_enableds: Vec<OccupationEnable>,
    ion_blast_lifts: Vec<i8>,
    flashings: Vec<Flashing>,
    stages: Vec<StageClass>,
    rearm_timers: Vec<RearmTimer>,
    body_facings: Vec<FacingClass>,
    attack_targets: Vec<TarCom>,
    statuses: Vec<HotStatus>,
}

impl HotComponents {
    pub(super) fn reserve(&mut self, additional: usize) {
        self.body_frame_counters.reserve(additional);
        self.unit_firing_counters.reserve(additional);
        self.unit_death_counters.reserve(additional);
        self.estimated_healths.reserve(additional);
        self.turret_rotation_latches.reserve(additional);
        self.last_fire_frames.reserve(additional);
        self.turret_rotate_latches.reserve(additional);
        self.airstrike_tints.reserve(additional);
        self.mover_facts.reserve(additional);
        self.move_sounds.reserve(additional);
        self.passive_scans.reserve(additional);
        self.produce_cash.reserve(additional);
        self.turret_anim_frames.reserve(additional);
        self.cached_spatial_threats.reserve(additional);
        self.foot_occupation_enableds.reserve(additional);
        self.ion_blast_lifts.reserve(additional);
        self.flashings.reserve(additional);
        self.stages.reserve(additional);
        self.rearm_timers.reserve(additional);
        self.body_facings.reserve(additional);
        self.attack_targets.reserve(additional);
        self.statuses.reserve(additional);
    }

    pub(super) fn push(&mut self, row: HotRow) {
        self.body_frame_counters.push(row.body_frame_counter);
        self.unit_firing_counters.push(row.unit_firing_counter);
        self.unit_death_counters.push(row.unit_death_counter);
        self.estimated_healths.push(row.estimated_health);
        self.turret_rotation_latches.push(row.turret_rotation_latch);
        self.last_fire_frames.push(row.last_fire_frame);
        self.turret_rotate_latches.push(row.turret_rotate_latch);
        self.airstrike_tints.push(row.airstrike_tint);
        self.mover_facts.push(row.mover_facts);
        self.move_sounds.push(row.move_sound);
        self.passive_scans.push(row.passive_scan);
        self.produce_cash.push(row.produce_cash);
        self.turret_anim_frames.push(row.turret_anim_frame);
        self.cached_spatial_threats.push(row.cached_spatial_threat);
        self.foot_occupation_enableds
            .push(row.foot_occupation_enabled);
        self.ion_blast_lifts.push(row.ion_blast_lift);
        self.flashings.push(row.flashing);
        self.stages.push(row.stage);
        self.rearm_timers.push(row.rearm_timer);
        self.body_facings.push(row.body_facing);
        self.attack_targets.push(row.attack_target);
        self.statuses.push(row.status);
    }

    pub(super) fn insert(&mut self, slot: usize, row: HotRow) {
        self.body_frame_counters
            .insert(slot, row.body_frame_counter);
        self.unit_firing_counters
            .insert(slot, row.unit_firing_counter);
        self.unit_death_counters
            .insert(slot, row.unit_death_counter);
        self.estimated_healths.insert(slot, row.estimated_health);
        self.turret_rotation_latches
            .insert(slot, row.turret_rotation_latch);
        self.last_fire_frames.insert(slot, row.last_fire_frame);
        self.turret_rotate_latches
            .insert(slot, row.turret_rotate_latch);
        self.airstrike_tints.insert(slot, row.airstrike_tint);
        self.mover_facts.insert(slot, row.mover_facts);
        self.move_sounds.insert(slot, row.move_sound);
        self.passive_scans.insert(slot, row.passive_scan);
        self.produce_cash.insert(slot, row.produce_cash);
        self.turret_anim_frames.insert(slot, row.turret_anim_frame);
        self.cached_spatial_threats
            .insert(slot, row.cached_spatial_threat);
        self.foot_occupation_enableds
            .insert(slot, row.foot_occupation_enabled);
        self.ion_blast_lifts.insert(slot, row.ion_blast_lift);
        self.flashings.insert(slot, row.flashing);
        self.stages.insert(slot, row.stage);
        self.rearm_timers.insert(slot, row.rearm_timer);
        self.body_facings.insert(slot, row.body_facing);
        self.attack_targets.insert(slot, row.attack_target);
        self.statuses.insert(slot, row.status);
    }

    #[inline]
    pub(super) fn write_row(&mut self, slot: usize, row: HotRow) {
        self.body_frame_counters[slot] = row.body_frame_counter;
        self.unit_firing_counters[slot] = row.unit_firing_counter;
        self.unit_death_counters[slot] = row.unit_death_counter;
        self.estimated_healths[slot] = row.estimated_health;
        self.turret_rotation_latches[slot] = row.turret_rotation_latch;
        self.last_fire_frames[slot] = row.last_fire_frame;
        self.turret_rotate_latches[slot] = row.turret_rotate_latch;
        self.airstrike_tints[slot] = row.airstrike_tint;
        self.mover_facts[slot] = row.mover_facts;
        self.move_sounds[slot] = row.move_sound;
        self.passive_scans[slot] = row.passive_scan;
        self.produce_cash[slot] = row.produce_cash;
        self.turret_anim_frames[slot] = row.turret_anim_frame;
        self.cached_spatial_threats[slot] = row.cached_spatial_threat;
        self.foot_occupation_enableds[slot] = row.foot_occupation_enabled;
        self.ion_blast_lifts[slot] = row.ion_blast_lift;
        self.flashings[slot] = row.flashing;
        self.stages[slot] = row.stage;
        self.rearm_timers[slot] = row.rearm_timer;
        self.body_facings[slot] = row.body_facing;
        self.attack_targets[slot] = row.attack_target;
        self.statuses[slot] = row.status;
    }

    #[inline]
    pub(super) fn row(&self, slot: usize) -> HotRow {
        HotRow {
            body_frame_counter: self.body_frame_counters[slot],
            unit_firing_counter: self.unit_firing_counters[slot],
            unit_death_counter: self.unit_death_counters[slot],
            estimated_health: self.estimated_healths[slot],
            turret_rotation_latch: self.turret_rotation_latches[slot],
            last_fire_frame: self.last_fire_frames[slot],
            turret_rotate_latch: self.turret_rotate_latches[slot],
            airstrike_tint: self.airstrike_tints[slot],
            mover_facts: self.mover_facts[slot],
            move_sound: self.move_sounds[slot],
            passive_scan: self.passive_scans[slot],
            produce_cash: self.produce_cash[slot],
            turret_anim_frame: self.turret_anim_frames[slot],
            cached_spatial_threat: self.cached_spatial_threats[slot],
            foot_occupation_enabled: self.foot_occupation_enableds[slot],
            ion_blast_lift: self.ion_blast_lifts[slot],
            flashing: self.flashings[slot],
            stage: self.stages[slot],
            rearm_timer: self.rearm_timers[slot],
            body_facing: self.body_facings[slot],
            attack_target: self.attack_targets[slot],
            status: self.statuses[slot],
        }
    }

    pub(super) fn swap(&mut self, a: usize, b: usize) {
        self.body_frame_counters.swap(a, b);
        self.unit_firing_counters.swap(a, b);
        self.unit_death_counters.swap(a, b);
        self.estimated_healths.swap(a, b);
        self.turret_rotation_latches.swap(a, b);
        self.last_fire_frames.swap(a, b);
        self.turret_rotate_latches.swap(a, b);
        self.airstrike_tints.swap(a, b);
        self.mover_facts.swap(a, b);
        self.move_sounds.swap(a, b);
        self.passive_scans.swap(a, b);
        self.produce_cash.swap(a, b);
        self.turret_anim_frames.swap(a, b);
        self.cached_spatial_threats.swap(a, b);
        self.foot_occupation_enableds.swap(a, b);
        self.ion_blast_lifts.swap(a, b);
        self.flashings.swap(a, b);
        self.stages.swap(a, b);
        self.rearm_timers.swap(a, b);
        self.body_facings.swap(a, b);
        self.attack_targets.swap(a, b);
        self.statuses.swap(a, b);
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.body_frame_counters.truncate(len);
        self.unit_firing_counters.truncate(len);
        self.unit_death_counters.truncate(len);
        self.estimated_healths.truncate(len);
        self.turret_rotation_latches.truncate(len);
        self.last_fire_frames.truncate(len);
        self.turret_rotate_latches.truncate(len);
        self.airstrike_tints.truncate(len);
        self.mover_facts.truncate(len);
        self.move_sounds.truncate(len);
        self.passive_scans.truncate(len);
        self.produce_cash.truncate(len);
        self.turret_anim_frames.truncate(len);
        self.cached_spatial_threats.truncate(len);
        self.foot_occupation_enableds.truncate(len);
        self.ion_blast_lifts.truncate(len);
        self.flashings.truncate(len);
        self.stages.truncate(len);
        self.rearm_timers.truncate(len);
        self.body_facings.truncate(len);
        self.attack_targets.truncate(len);
        self.statuses.truncate(len);
    }

    #[inline]
    pub(super) fn body_frame_counter(&self, slot: usize) -> BodyFrameCounter {
        self.body_frame_counters[slot]
    }
    #[inline]
    pub(super) fn body_frame_counter_mut(&mut self, slot: usize) -> &mut BodyFrameCounter {
        &mut self.body_frame_counters[slot]
    }

    #[inline]
    pub(super) fn unit_firing_counter(&self, slot: usize) -> UnitFiringCounter {
        self.unit_firing_counters[slot]
    }
    #[inline]
    pub(super) fn unit_firing_counter_mut(&mut self, slot: usize) -> &mut UnitFiringCounter {
        &mut self.unit_firing_counters[slot]
    }

    #[inline]
    pub(super) fn unit_death_counter(&self, slot: usize) -> UnitDeathCounter {
        self.unit_death_counters[slot]
    }
    #[inline]
    pub(super) fn unit_death_counter_mut(&mut self, slot: usize) -> &mut UnitDeathCounter {
        &mut self.unit_death_counters[slot]
    }

    #[inline]
    pub(super) fn estimated_health(&self, slot: usize) -> EstimatedHealth {
        self.estimated_healths[slot]
    }
    #[inline]
    pub(super) fn estimated_health_mut(&mut self, slot: usize) -> &mut EstimatedHealth {
        &mut self.estimated_healths[slot]
    }

    #[inline]
    pub(super) fn turret_rotation_latch(&self, slot: usize) -> TurretRotationLatch {
        self.turret_rotation_latches[slot]
    }
    #[inline]
    pub(super) fn turret_rotation_latch_mut(&mut self, slot: usize) -> &mut TurretRotationLatch {
        &mut self.turret_rotation_latches[slot]
    }

    #[inline]
    pub(super) fn last_fire_frame(&self, slot: usize) -> LastFireFrame {
        self.last_fire_frames[slot]
    }
    #[inline]
    pub(super) fn last_fire_frame_mut(&mut self, slot: usize) -> &mut LastFireFrame {
        &mut self.last_fire_frames[slot]
    }

    #[inline]
    pub(super) fn turret_rotate_latch(&self, slot: usize) -> TurretRotateLatch {
        self.turret_rotate_latches[slot]
    }
    #[inline]
    pub(super) fn turret_rotate_latch_mut(&mut self, slot: usize) -> &mut TurretRotateLatch {
        &mut self.turret_rotate_latches[slot]
    }

    #[inline]
    pub(super) fn airstrike_tint(&self, slot: usize) -> AirstrikeTintState {
        self.airstrike_tints[slot]
    }
    #[inline]
    pub(super) fn airstrike_tint_mut(&mut self, slot: usize) -> &mut AirstrikeTintState {
        &mut self.airstrike_tints[slot]
    }

    #[inline]
    pub(super) fn mover_facts(&self, slot: usize) -> MoverFacts {
        self.mover_facts[slot]
    }
    #[inline]
    pub(super) fn mover_facts_mut(&mut self, slot: usize) -> &mut MoverFacts {
        &mut self.mover_facts[slot]
    }

    #[inline]
    pub(super) fn move_sound(&self, slot: usize) -> MoveSoundState {
        self.move_sounds[slot]
    }
    #[inline]
    pub(super) fn move_sound_mut(&mut self, slot: usize) -> &mut MoveSoundState {
        &mut self.move_sounds[slot]
    }

    #[inline]
    pub(super) fn passive_scan(&self, slot: usize) -> PassiveScan {
        self.passive_scans[slot]
    }
    #[inline]
    pub(super) fn passive_scan_mut(&mut self, slot: usize) -> &mut PassiveScan {
        &mut self.passive_scans[slot]
    }

    #[inline]
    pub(super) fn produce_cash(&self, slot: usize) -> ProduceCash {
        self.produce_cash[slot]
    }
    #[inline]
    pub(super) fn produce_cash_mut(&mut self, slot: usize) -> &mut ProduceCash {
        &mut self.produce_cash[slot]
    }

    #[inline]
    pub(super) fn turret_anim_frame(&self, slot: usize) -> TurretAnimCounter {
        self.turret_anim_frames[slot]
    }
    #[inline]
    pub(super) fn turret_anim_frame_mut(&mut self, slot: usize) -> &mut TurretAnimCounter {
        &mut self.turret_anim_frames[slot]
    }

    #[inline]
    pub(super) fn cached_spatial_threat(&self, slot: usize) -> SpatialThreat {
        self.cached_spatial_threats[slot]
    }
    #[inline]
    pub(super) fn cached_spatial_threat_mut(&mut self, slot: usize) -> &mut SpatialThreat {
        &mut self.cached_spatial_threats[slot]
    }

    #[inline]
    pub(super) fn foot_occupation_enabled(&self, slot: usize) -> OccupationEnable {
        self.foot_occupation_enableds[slot]
    }
    #[inline]
    pub(super) fn foot_occupation_enabled_mut(&mut self, slot: usize) -> &mut OccupationEnable {
        &mut self.foot_occupation_enableds[slot]
    }

    #[inline]
    pub(super) fn ion_blast_lift(&self, slot: usize) -> i8 {
        self.ion_blast_lifts[slot]
    }
    #[inline]
    pub(super) fn lift_by_ion_blast(&mut self, slot: usize, pixels: i8) {
        self.ion_blast_lifts[slot] = pixels;
    }
    #[inline]
    pub(super) fn clear_ion_blast_lift(&mut self, slot: usize) {
        self.ion_blast_lifts[slot] = 0;
    }

    #[inline]
    pub(super) fn flashing(&self, slot: usize) -> Flashing {
        self.flashings[slot]
    }
    #[inline]
    pub(super) fn flashing_mut(&mut self, slot: usize) -> &mut Flashing {
        &mut self.flashings[slot]
    }

    #[inline]
    pub(super) fn stage(&self, slot: usize) -> StageClass {
        self.stages[slot]
    }
    #[cfg(test)]
    #[inline]
    pub(super) fn stage_ref(&self, slot: usize) -> &StageClass {
        &self.stages[slot]
    }
    #[inline]
    pub(super) fn stage_mut(&mut self, slot: usize) -> &mut StageClass {
        &mut self.stages[slot]
    }

    #[inline]
    pub(super) fn rearm_timer(&self, slot: usize) -> RearmTimer {
        self.rearm_timers[slot]
    }
    #[inline]
    pub(super) fn rearm_timer_mut(&mut self, slot: usize) -> &mut RearmTimer {
        &mut self.rearm_timers[slot]
    }

    #[inline]
    pub(super) fn body_facing(&self, slot: usize) -> FacingClass {
        self.body_facings[slot]
    }
    #[inline]
    pub(super) fn body_facing_ref(&self, slot: usize) -> &FacingClass {
        &self.body_facings[slot]
    }
    #[inline]
    pub(super) fn body_facing_mut(&mut self, slot: usize) -> &mut FacingClass {
        &mut self.body_facings[slot]
    }

    #[inline]
    pub(super) fn attack_target(&self, slot: usize) -> TarCom {
        self.attack_targets[slot]
    }
    #[inline]
    pub(super) fn attack_target_mut(&mut self, slot: usize) -> &mut TarCom {
        &mut self.attack_targets[slot]
    }
    #[inline]
    pub(super) fn attack_target_and_passive_scan_mut(
        &mut self,
        slot: usize,
    ) -> (&mut TarCom, &mut PassiveScan) {
        (&mut self.attack_targets[slot], &mut self.passive_scans[slot])
    }

    #[inline]
    pub(super) fn status(&self, slot: usize) -> HotStatus {
        self.statuses[slot]
    }
    #[inline]
    pub(super) fn status_mut(&mut self, slot: usize) -> &mut HotStatus {
        &mut self.statuses[slot]
    }

    #[inline]
    pub(super) fn hot_mut(&mut self, slot: usize) -> HotMut<'_> {
        HotMut::from_parts(
            &mut self.statuses[slot],
            &mut self.body_facings[slot],
            &mut self.attack_targets[slot],
            &mut self.rearm_timers[slot],
            &mut self.stages[slot],
        )
    }

    #[inline]
    pub(super) fn movement_hot_mut(&mut self, slot: usize) -> MovementHotMut<'_> {
        MovementHotMut::from_parts(&mut self.statuses[slot], &mut self.body_facings[slot])
    }

    #[inline]
    pub(super) fn body_frame_counters_slice(&self) -> &[BodyFrameCounter] {
        &self.body_frame_counters
    }
    #[inline]
    pub(super) fn unit_firing_counters_slice(&self) -> &[UnitFiringCounter] {
        &self.unit_firing_counters
    }
    #[inline]
    pub(super) fn unit_death_counters_slice(&self) -> &[UnitDeathCounter] {
        &self.unit_death_counters
    }
    #[inline]
    pub(super) fn turret_rotation_latches_slice(&self) -> &[TurretRotationLatch] {
        &self.turret_rotation_latches
    }
    #[inline]
    pub(super) fn last_fire_frames_slice(&self) -> &[LastFireFrame] {
        &self.last_fire_frames
    }
    #[inline]
    pub(super) fn airstrike_tints_slice(&self) -> &[AirstrikeTintState] {
        &self.airstrike_tints
    }
    #[inline]
    pub(super) fn move_sounds_slice(&self) -> &[MoveSoundState] {
        &self.move_sounds
    }
    #[inline]
    pub(super) fn turret_anim_frames_slice(&self) -> &[TurretAnimCounter] {
        &self.turret_anim_frames
    }
    #[inline]
    pub(super) fn foot_occupation_enableds_slice(&self) -> &[OccupationEnable] {
        &self.foot_occupation_enableds
    }
    #[inline]
    pub(super) fn ion_blast_lifts_slice(&self) -> &[i8] {
        &self.ion_blast_lifts
    }
    #[inline]
    pub(super) fn flashings_slice(&self) -> &[Flashing] {
        &self.flashings
    }
    #[inline]
    pub(super) fn stages_slice(&self) -> &[StageClass] {
        &self.stages
    }
    #[inline]
    pub(super) fn body_facings_slice(&self) -> &[FacingClass] {
        &self.body_facings
    }
    #[inline]
    pub(super) fn attack_targets_slice(&self) -> &[TarCom] {
        &self.attack_targets
    }
    #[inline]
    pub(super) fn statuses_slice(&self) -> &[HotStatus] {
        &self.statuses
    }
}
