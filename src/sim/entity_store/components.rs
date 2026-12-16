//! Each column follows the entity slots. A movement or combat pass
//! reads the core, mission, and running clocks without fetching event
//! state. The store owns every column and handles wakeups on mutation.

use vera20k_sim_storage::sim::slots::Placement;

use crate::map::entities::EntityCategory;
use crate::sim::animation::{Animation, BodyFrameCounter, UnitDeathCounter, UnitFiringCounter};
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

/// All the components at one slot, used to construct or restore an actor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HotRow {
    core: HotCore,
    mission: MissionCom,
    aux: HotAux,
    events: EventState,
    animation: Option<Animation>,
}

impl HotRow {
    #[inline]
    pub const fn animation(self) -> Option<Animation> {
        self.animation
    }

    /// Initialize a sprite before inserting the constructed row.
    pub(in crate::sim) fn install_animation(&mut self, animation: Animation) {
        self.animation = Some(animation);
    }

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
            animation: None,
            core: HotCore {
                status: HotStatus::default(),
                health: Health::new(actual_health),
                body_facing: FacingClass::new(u16::from(facing) << 8, 0),
                attack_target: TarCom::default(),
                rearm_timer: RearmTimer::new(construction_frame as i32),
                mover_facts: MoverFacts::default(),
                estimated_health: EstimatedHealth::from_raw(actual_health),
                foot_occupation_enabled: OccupationEnable::constructed(),
                ion_blast_lift: 0,
                turret_rotation_latch: TurretRotationLatch::default(),
            },
            mission: MissionCom::at_frame(construction_frame),
            aux: HotAux {
                stage: StageClass::constructed(construction_frame as i32),
                passive_scan: PassiveScan::new(construction_frame),
                move_sound: MoveSoundState::default(),
                flashing: Flashing::default(),
                body_frame_counter: BodyFrameCounter::default(),
                unit_firing_counter: UnitFiringCounter::default(),
                turret_anim_frame: TurretAnimCounter::default(),
            },
            events: EventState {
                produce_cash: ProduceCash::new(construction_frame),
                airstrike_tint: AirstrikeTintState::default(),
                cached_spatial_threat: SpatialThreat::default(),
                unit_death_counter: UnitDeathCounter::default(),
                last_fire_frame: LastFireFrame::default(),
                turret_rotate_latch: TurretRotateLatch::default(),
            },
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
        animation: Option<Animation>,
    ) -> Self {
        Self {
            animation,
            core: HotCore {
                status,
                health,
                body_facing,
                attack_target,
                rearm_timer,
                mover_facts,
                estimated_health,
                foot_occupation_enabled,
                ion_blast_lift,
                turret_rotation_latch,
            },
            mission,
            aux: HotAux {
                stage,
                passive_scan,
                move_sound,
                flashing,
                body_frame_counter,
                unit_firing_counter,
                turret_anim_frame,
            },
            events: EventState {
                produce_cash,
                airstrike_tint,
                cached_spatial_threat,
                unit_death_counter,
                last_fire_frame,
                turret_rotate_latch,
            },
        }
    }

    #[inline]
    pub const fn body_frame_counter(self) -> BodyFrameCounter {
        self.aux.body_frame_counter
    }

    #[inline]
    pub const fn unit_firing_counter(self) -> UnitFiringCounter {
        self.aux.unit_firing_counter
    }

    #[inline]
    pub const fn unit_death_counter(self) -> UnitDeathCounter {
        self.events.unit_death_counter
    }

    #[inline]
    pub const fn estimated_health(self) -> EstimatedHealth {
        self.core.estimated_health
    }

    #[inline]
    pub(crate) const fn turret_rotation_latch(self) -> TurretRotationLatch {
        self.core.turret_rotation_latch
    }

    #[inline]
    pub const fn last_fire_frame(self) -> LastFireFrame {
        self.events.last_fire_frame
    }

    #[inline]
    pub(crate) const fn turret_rotate_latch(self) -> TurretRotateLatch {
        self.events.turret_rotate_latch
    }

    #[inline]
    pub const fn airstrike_tint(self) -> AirstrikeTintState {
        self.events.airstrike_tint
    }

    #[inline]
    pub(crate) const fn mover_facts(self) -> MoverFacts {
        self.core.mover_facts
    }

    #[inline]
    pub const fn move_sound(self) -> MoveSoundState {
        self.aux.move_sound
    }

    #[inline]
    pub const fn passive_scan(self) -> PassiveScan {
        self.aux.passive_scan
    }

    /// Re-arm the passive-scan timer a constructor installed, for Phobos'
    /// `[General]`/TechnoType `DistributeTargetingFrame=` first-scan spread
    /// (`TechnoClass_Init` `0x006F42F7`).
    #[inline]
    pub(in crate::sim) fn arm_passive_scan_timer(&mut self, start: u32, duration: u32) {
        self.aux.passive_scan.arm_timer(start, duration);
    }

    #[inline]
    pub(crate) const fn produce_cash(self) -> ProduceCash {
        self.events.produce_cash
    }

    #[inline]
    pub const fn turret_anim_frame(self) -> TurretAnimCounter {
        self.aux.turret_anim_frame
    }

    #[inline]
    pub(crate) const fn cached_spatial_threat(self) -> SpatialThreat {
        self.events.cached_spatial_threat
    }

    #[inline]
    pub(crate) const fn foot_occupation_enabled(self) -> OccupationEnable {
        self.core.foot_occupation_enabled
    }

    #[inline]
    pub const fn foot_occupation_enabled_flag(self) -> bool {
        self.core.foot_occupation_enabled.get()
    }

    #[inline]
    pub const fn ion_blast_lift_pixels(self) -> i8 {
        self.core.ion_blast_lift
    }

    #[inline]
    pub const fn flashing(self) -> Flashing {
        self.aux.flashing
    }

    #[inline]
    pub const fn stage(self) -> StageClass {
        self.aux.stage
    }

    #[inline]
    pub const fn rearm_timer(self) -> RearmTimer {
        self.core.rearm_timer
    }

    #[inline]
    pub const fn body_facing(self) -> FacingClass {
        self.core.body_facing
    }

    #[inline]
    pub fn body_facing_current(self, frame: u32) -> u16 {
        self.core.body_facing.current(frame)
    }

    #[inline]
    pub fn body_facing_current_ares(self, frame: u32) -> u16 {
        self.core.body_facing.current_ares(frame)
    }

    #[inline]
    pub fn body_facing_byte(self, frame: u32) -> u8 {
        (self.core.body_facing.current(frame) >> 8) as u8
    }

    #[inline]
    pub const fn attack_target(self) -> TarCom {
        self.core.attack_target
    }

    #[inline]
    pub const fn status(self) -> HotStatus {
        self.core.status
    }

    #[inline]
    pub const fn health(self) -> Health {
        self.core.health
    }

    #[inline]
    pub const fn is_alive(self) -> bool {
        self.core.health.is_alive()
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
        &mut self.core.status
    }

    /// Borrow the row's health during construction before insertion.
    #[inline]
    pub(in crate::sim) fn health_mut(&mut self) -> &mut Health {
        &mut self.core.health
    }

    /// Borrow the row's mission state during construction before insertion.
    #[inline]
    pub(in crate::sim) fn mission_mut(&mut self) -> &mut MissionCom {
        &mut self.mission
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn status_mut_for_test(&mut self) -> &mut HotStatus {
        &mut self.core.status
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn health_mut_for_test(&mut self) -> &mut Health {
        &mut self.core.health
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn mission_mut_for_test(&mut self) -> &mut MissionCom {
        &mut self.mission
    }

    /// Borrow the row's body facing during entity construction before insertion.
    #[inline]
    pub(in crate::sim) fn body_facing_mut(&mut self) -> &mut FacingClass {
        &mut self.core.body_facing
    }

    /// Configure the class constructor's body turn rate on the row before insertion.
    #[inline]
    pub(in crate::sim) fn configure_body_facing_rot(
        &mut self,
        category: EntityCategory,
        type_rot: i32,
    ) {
        self.core
            .body_facing
            .set_rot(if category == EntityCategory::Infantry {
                127
            } else {
                type_rot
            });
    }

    /// Advance the row's stage clock, as a counted steady visit leaves it.
    pub(in crate::sim) fn advance_stage(&mut self, now: i32) -> bool {
        self.aux.stage.advance(now)
    }

    /// Construction stamp for `MoverFacts` before insertion into `EntityStore`.
    pub(in crate::sim) fn stamp_mover_facts(&mut self, facts: MoverFacts) {
        self.core.mover_facts = facts;
    }

    /// Re-seed `estimated_health` from `actual_health` right before storing a
    /// newly constructed entity whose pre-store health may have been converted.
    pub(in crate::sim) fn sync_constructed_estimated_health(&mut self, actual_health: i32) {
        self.core.estimated_health = EstimatedHealth::from_raw(actual_health);
    }

    /// [`EstimatedHealth::recover`] on the row's estimate, as a counted
    /// steady visit leaves it (`world::steady_ai`).
    pub(in crate::sim) fn recover_estimated_health(
        &mut self,
        actual_health: i32,
        binary_frame: u32,
    ) {
        self.core
            .estimated_health
            .recover(actual_health, binary_frame);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_move_sound_for_test(&mut self) {
        self.aux.move_sound = MoveSoundState::default();
    }
}

/// Common reads for movement, cell admission, targeting and firing.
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

/// Counters and clocks read by animation, acquisition and presentation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct HotAux {
    stage: StageClass,
    passive_scan: PassiveScan,
    move_sound: MoveSoundState,
    flashing: Flashing,
    body_frame_counter: BodyFrameCounter,
    unit_firing_counter: UnitFiringCounter,
    turret_anim_frame: TurretAnimCounter,
}

/// These change on a shot, a cell crossing, or another discrete event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct EventState {
    produce_cash: ProduceCash,
    airstrike_tint: AirstrikeTintState,
    cached_spatial_threat: SpatialThreat,
    unit_death_counter: UnitDeathCounter,
    last_fire_frame: LastFireFrame,
    turret_rotate_latch: TurretRotateLatch,
}

const _: () = assert!(size_of::<HotAux>() <= 64);

/// The store moves these columns with its ids, including empty slots
/// until compaction.
#[derive(Debug, Clone, Default)]
pub(super) struct HotComponents {
    core: Vec<HotCore>,
    aux: Vec<HotAux>,
    events: Vec<EventState>,
    missions: Vec<MissionCom>,
    /// Frame-end sprite work tests this column before loading an actor.
    animations: Vec<Option<Animation>>,
}

impl HotComponents {
    #[inline]
    pub(super) fn animation(&self, slot: usize) -> Option<Animation> {
        self.animations[slot]
    }

    pub(super) fn sprite_mut(&mut self, slot: usize) -> (&mut Animation, &mut FacingClass) {
        let anim = self.animations[slot]
            .as_mut()
            .expect("checked by the sprite pass");
        (anim, &mut self.core[slot].body_facing)
    }

    pub(super) fn death_sprite_mut(
        &mut self,
        slot: usize,
    ) -> (&mut HotStatus, Option<&mut Animation>) {
        (&mut self.core[slot].status, self.animations[slot].as_mut())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn replace_sprite(&mut self, slot: usize, anim: Option<Animation>) {
        self.animations[slot] = anim;
    }

    pub(super) fn reserve(&mut self, additional: usize) {
        self.core.reserve(additional);
        self.aux.reserve(additional);
        self.events.reserve(additional);
        self.missions.reserve(additional);
        self.animations.reserve(additional);
    }

    pub(super) fn write(&mut self, edit: Placement, row: HotRow) {
        edit.write(&mut self.core, row.core);
        edit.write(&mut self.aux, row.aux);
        edit.write(&mut self.events, row.events);
        edit.write(&mut self.missions, row.mission);
        edit.write(&mut self.animations, row.animation);
    }

    #[inline]
    pub(super) fn row(&self, slot: usize) -> HotRow {
        HotRow {
            core: self.core[slot],
            aux: self.aux[slot],
            events: self.events[slot],
            mission: self.missions[slot],
            animation: self.animations[slot],
        }
    }

    pub(super) fn move_row(&mut self, src: usize, dest: usize) {
        self.core[dest] = self.core[src];
        self.aux[dest] = self.aux[src];
        self.events[dest] = self.events[src];
        self.missions[dest] = self.missions[src];
        self.animations[dest] = self.animations[src];
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.core.truncate(len);
        self.aux.truncate(len);
        self.events.truncate(len);
        self.missions.truncate(len);
        self.animations.truncate(len);
    }

    #[inline]
    pub(super) fn core(&self, slot: usize) -> HotCore {
        self.core[slot]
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
        self.events[slot].unit_death_counter
    }
    #[inline]
    pub(super) fn unit_death_counter_mut(&mut self, slot: usize) -> &mut UnitDeathCounter {
        &mut self.events[slot].unit_death_counter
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
        self.events[slot].last_fire_frame
    }
    #[inline]
    pub(super) fn last_fire_frame_mut(&mut self, slot: usize) -> &mut LastFireFrame {
        &mut self.events[slot].last_fire_frame
    }

    #[inline]
    pub(super) fn turret_rotate_latch(&self, slot: usize) -> TurretRotateLatch {
        self.events[slot].turret_rotate_latch
    }
    #[inline]
    pub(super) fn turret_rotate_latch_mut(&mut self, slot: usize) -> &mut TurretRotateLatch {
        &mut self.events[slot].turret_rotate_latch
    }

    #[inline]
    pub(super) fn airstrike_tint(&self, slot: usize) -> AirstrikeTintState {
        self.events[slot].airstrike_tint
    }
    #[inline]
    pub(super) fn airstrike_tint_mut(&mut self, slot: usize) -> &mut AirstrikeTintState {
        &mut self.events[slot].airstrike_tint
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
        self.events[slot].produce_cash
    }
    #[inline]
    pub(super) fn produce_cash_mut(&mut self, slot: usize) -> &mut ProduceCash {
        &mut self.events[slot].produce_cash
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
        self.events[slot].cached_spatial_threat
    }
    #[inline]
    pub(super) fn cached_spatial_threat_mut(&mut self, slot: usize) -> &mut SpatialThreat {
        &mut self.events[slot].cached_spatial_threat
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
    #[inline]
    pub(super) fn stage_mut(&mut self, slot: usize) -> &mut StageClass {
        &mut self.aux[slot].stage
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
