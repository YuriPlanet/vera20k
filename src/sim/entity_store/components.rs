//! Each column follows the entity slots. A movement or combat pass
//! reads the core, mission, and running clocks without fetching event
//! state. The store owns every column and handles wakeups on mutation.

use vera20k_sim_storage::sim::slots::Placement;

use crate::map::entities::EntityCategory;
use crate::sim::animation_state::{
    Animation, BodyFrameCounter, UnitDeathCounter, UnitFiringCounter,
};
use crate::sim::combat::gattling_state::TurretAnimCounter;
use crate::sim::combat::rof::RearmTimer;
use crate::sim::combat::state::LastFireFrame;
use crate::sim::combat::{Health, TarCom};
use crate::sim::credit_income_state::ProduceCash;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::flashing_state::Flashing;
use crate::sim::house_threat_state::SpatialThreat;
use crate::sim::mission::{MissionCom, MissionId, MissionType};
use crate::sim::movement::FacingClass;
use crate::sim::movement::state::OccupationEnable;
use crate::sim::stage::StageClass;
use crate::sim::superweapon::airstrike_tint::AirstrikeTintState;
use crate::sim::world::move_sound_state::MoveSoundState;
use crate::sim::world::mover_facts_state::MoverFacts;
use crate::sim::world::passive_scan_state::PassiveScan;
use crate::sim::world::turret_rotate_state::TurretRotateLatch;
use crate::sim::world::unit_post_state::TurretRotationLatch;

use super::hot_status::HotStatus;
use super::{EntitySlot, EntityStore};

/// All the components at one slot, used to construct or restore an actor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HotRow {
    core: HotCore,
    mission: MissionCom,
    aux: HotAux,
    events: EventState,
    selected: bool,
}

impl HotRow {
    #[inline]
    pub const fn is_selected(&self) -> bool {
        self.selected
    }

    /// The replacement can inherit selection before entering the store.
    pub fn inherit_selection(&mut self, selected: bool) {
        self.selected = selected;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_selected_for_test(&mut self, selected: bool) {
        self.inherit_selection(selected);
    }

    #[inline]
    pub const fn animation(&self) -> Option<Animation> {
        self.events.animation
    }

    /// Initialize a sprite before inserting the constructed row.
    pub fn install_animation(&mut self, animation: Animation) {
        self.events.animation = Some(animation);
    }

    /// Initial hot component row for a freshly constructed object at
    /// `construction_frame` with admitted `actual_health` and facing 0.
    #[cfg(any(test, feature = "test-support"))]
    pub fn constructed(construction_frame: u32, actual_health: i32) -> Self {
        Self::constructed_with_facing(construction_frame, actual_health, 0)
    }

    /// Initial hot component row for a freshly constructed object at
    /// `construction_frame` with admitted `actual_health` and initial 8-bit `facing`.
    pub fn constructed_with_facing(
        construction_frame: u32,
        actual_health: i32,
        facing: u8,
    ) -> Self {
        Self {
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
            selected: false,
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
                animation: None,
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
    pub const fn from_parts(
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
        selected: bool,
    ) -> Self {
        Self {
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
            selected,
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
                animation,
                produce_cash,
                airstrike_tint,
                cached_spatial_threat,
                unit_death_counter,
                last_fire_frame,
                turret_rotate_latch,
            },
        }
    }

    /// Re-arm the passive-scan timer a constructor installed, for Phobos'
    /// `[General]`/TechnoType `DistributeTargetingFrame=` first-scan spread
    /// (`TechnoClass_Init` `0x006F42F7`).
    #[inline]
    pub fn arm_passive_scan_timer(&mut self, start: u32, duration: u32) {
        self.aux.passive_scan.arm_timer(start, duration);
    }

    #[inline]
    pub const fn cached_spatial_threat(&self) -> SpatialThreat {
        self.events.cached_spatial_threat
    }

    #[inline]
    pub const fn foot_occupation_enabled(&self) -> OccupationEnable {
        self.core.foot_occupation_enabled
    }

    #[inline]
    pub const fn foot_occupation_enabled_flag(&self) -> bool {
        self.core.foot_occupation_enabled.get()
    }

    #[inline]
    pub const fn ion_blast_lift_pixels(&self) -> i8 {
        self.core.ion_blast_lift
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
    pub const fn is_alive(&self) -> bool {
        self.core.health.is_alive()
    }

    #[inline]
    pub const fn mission(&self) -> MissionCom {
        self.mission
    }

    #[inline]
    pub fn current_mission(&self) -> MissionType {
        self.mission.known_current()
    }

    #[inline]
    pub fn effective_mission(&self) -> MissionId {
        self.mission.effective()
    }

    /// Borrow the row's packed hot status during construction before insertion.
    #[inline]
    pub fn status_mut(&mut self) -> &mut HotStatus {
        &mut self.core.status
    }

    /// Borrow the row's health during construction before insertion.
    #[inline]
    pub fn health_mut(&mut self) -> &mut Health {
        &mut self.core.health
    }

    /// Borrow the row's mission state during construction before insertion.
    #[inline]
    pub fn mission_mut(&mut self) -> &mut MissionCom {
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
    pub fn body_facing_mut(&mut self) -> &mut FacingClass {
        &mut self.core.body_facing
    }

    /// Configure the class constructor's body turn rate on the row before insertion.
    #[inline]
    pub fn configure_body_facing_rot(&mut self, category: EntityCategory, type_rot: i32) {
        self.core.body_facing.set_rot(if category.is_infantry() {
            127
        } else {
            type_rot
        });
    }

    /// Advance the row's stage clock, as a counted steady visit leaves it.
    pub fn advance_stage(&mut self, now: i32) -> bool {
        self.aux.stage.advance(now)
    }

    /// Construction stamp for `MoverFacts` before insertion into `EntityStore`.
    pub fn stamp_mover_facts(&mut self, facts: MoverFacts) {
        self.core.mover_facts = facts;
    }

    /// Re-seed `estimated_health` from `actual_health` right before storing a
    /// newly constructed entity whose pre-store health may have been converted.
    pub fn sync_constructed_estimated_health(&mut self, actual_health: i32) {
        self.core.estimated_health = EstimatedHealth::from_raw(actual_health);
    }

    /// [`EstimatedHealth::recover`] on the row's estimate, as a counted
    /// steady visit leaves it (`world::steady_ai`).
    pub fn recover_estimated_health(&mut self, actual_health: i32, binary_frame: u32) {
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
    pub const fn mover_facts(self) -> MoverFacts {
        self.mover_facts
    }

    #[inline]
    pub const fn foot_occupation_enabled(self) -> OccupationEnable {
        self.foot_occupation_enabled
    }

    #[inline]
    pub const fn ion_blast_lift(self) -> i8 {
        self.ion_blast_lift
    }

    #[inline]
    pub const fn turret_rotation_latch(self) -> TurretRotationLatch {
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

/// Frame-end sprite work and changes on shots, cell crossings and death.
/// The sprite clock fits beside the smaller counters in this column.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct EventState {
    animation: Option<Animation>,
    produce_cash: ProduceCash,
    airstrike_tint: AirstrikeTintState,
    cached_spatial_threat: SpatialThreat,
    unit_death_counter: UnitDeathCounter,
    last_fire_frame: LastFireFrame,
    turret_rotate_latch: TurretRotateLatch,
}

const _: () = {
    assert!(size_of::<HotAux>() <= 64);
    assert!(size_of::<EventState>() <= 56);
    assert!(size_of::<HotRow>() <= 224);
};

/// The store moves these columns with its ids, including empty slots
/// until compaction.
#[derive(Debug, Clone, Default)]
pub(super) struct HotComponents {
    core: Vec<HotCore>,
    aux: Vec<HotAux>,
    events: Vec<EventState>,
    missions: Vec<MissionCom>,
    /// A frame reconciles local input order in one linear read, even
    /// when most actors sleep. Unoccupied slots always hold false.
    selected: Vec<bool>,
    /// Slots before this position are known to be unselected. A group can
    /// ask for its first member on every addition, in any encounter order.
    unselected_prefix: usize,
}

impl HotComponents {
    #[inline]
    pub(super) fn animation(&self, slot: usize) -> Option<Animation> {
        self.events[slot].animation
    }

    pub(super) fn sprite_mut(&mut self, slot: usize) -> (&mut Animation, &mut FacingClass) {
        let anim = self.events[slot]
            .animation
            .as_mut()
            .expect("checked by the sprite pass");
        (anim, &mut self.core[slot].body_facing)
    }

    pub(super) fn death_sprite_mut(
        &mut self,
        slot: usize,
    ) -> (&mut HotStatus, Option<&mut Animation>) {
        (
            &mut self.core[slot].status,
            self.events[slot].animation.as_mut(),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn replace_sprite(&mut self, slot: usize, anim: Option<Animation>) {
        self.events[slot].animation = anim;
    }

    pub(super) fn reserve(&mut self, additional: usize) {
        self.core.reserve(additional);
        self.aux.reserve(additional);
        self.events.reserve(additional);
        self.missions.reserve(additional);
        self.selected.reserve(additional);
    }

    pub(super) fn write(&mut self, edit: Placement, row: HotRow) {
        edit.write(&mut self.core, row.core);
        edit.write(&mut self.aux, row.aux);
        edit.write(&mut self.events, row.events);
        edit.write(&mut self.missions, row.mission);
        edit.write(&mut self.selected, row.selected);
        if row.selected {
            self.unselected_prefix = self.unselected_prefix.min(edit.index());
        }
    }

    #[inline]
    pub(super) fn row(&self, slot: usize) -> HotRow {
        HotRow {
            core: self.core[slot],
            aux: self.aux[slot],
            events: self.events[slot],
            mission: self.missions[slot],
            selected: self.selected[slot],
        }
    }

    pub(super) fn move_row(&mut self, src: usize, dest: usize) {
        self.core[dest] = self.core[src];
        self.aux[dest] = self.aux[src];
        self.events[dest] = self.events[src];
        self.missions[dest] = self.missions[src];
        self.selected[dest] = self.selected[src];
    }

    pub(super) fn clear_selection(&mut self, slot: usize) {
        self.selected[slot] = false;
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.core.truncate(len);
        self.aux.truncate(len);
        self.events.truncate(len);
        self.missions.truncate(len);
        self.selected.truncate(len);
        // Compaction can move a selected slot into the old prefix.
        self.unselected_prefix = 0;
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
    pub(super) fn body_facing_ref(&self, slot: usize) -> &FacingClass {
        &self.core[slot].body_facing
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
    pub(super) fn mission(&self, slot: usize) -> MissionCom {
        self.missions[slot]
    }
    #[inline]
    pub(super) fn mission_mut(&mut self, slot: usize) -> &mut MissionCom {
        &mut self.missions[slot]
    }

    #[inline]
    pub(super) fn hot_mut(&mut self, slot: usize) -> HotMut<'_> {
        HotMut {
            core: &mut self.core[slot],
            mission: &mut self.missions[slot],
            stage: &mut self.aux[slot].stage,
        }
    }

    #[inline]
    pub(super) fn movement_hot_mut(&mut self, slot: usize) -> MovementHotMut<'_> {
        MovementHotMut {
            core: &mut self.core[slot],
        }
    }
}

/// Disjoint mutable view of one entity's hot SoA columns.
///
/// Returned alongside `&mut GameEntity` from [`EntityStore::hot_slot_mut`].
/// All fields remain private so column ownership stays closed.
pub struct HotMut<'a> {
    core: &'a mut HotCore,
    mission: &'a mut MissionCom,
    stage: &'a mut StageClass,
}

impl HotMut<'_> {
    #[inline]
    pub fn status(&self) -> HotStatus {
        self.core.status
    }

    #[inline]
    pub fn status_mut(&mut self) -> &mut HotStatus {
        &mut self.core.status
    }

    #[inline]
    pub fn health(&self) -> Health {
        self.core.health
    }

    #[inline]
    pub fn health_mut(&mut self) -> &mut Health {
        &mut self.core.health
    }

    #[inline]
    pub fn is_alive(&self) -> bool {
        self.core.health.is_alive()
    }

    #[inline]
    pub fn mission(&self) -> MissionCom {
        *self.mission
    }

    #[inline]
    pub fn mission_mut(&mut self) -> &mut MissionCom {
        self.mission
    }

    #[inline]
    pub fn current_mission(&self) -> MissionType {
        self.mission.known_current()
    }

    #[inline]
    pub fn stage_and_mission_mut(&mut self) -> (&mut StageClass, &mut MissionCom) {
        (self.stage, self.mission)
    }

    #[inline]
    pub fn status_and_health_mut(&mut self) -> (&mut HotStatus, &mut Health) {
        (&mut self.core.status, &mut self.core.health)
    }

    #[inline]
    pub fn body_facing(&self) -> FacingClass {
        self.core.body_facing
    }

    #[inline]
    pub fn body_facing_mut(&mut self) -> &mut FacingClass {
        &mut self.core.body_facing
    }

    #[inline]
    pub fn attack_target(&self) -> TarCom {
        self.core.attack_target
    }

    #[inline]
    pub fn attack_target_mut(&mut self) -> &mut TarCom {
        &mut self.core.attack_target
    }

    #[inline]
    pub fn rearm_timer(&self) -> RearmTimer {
        self.core.rearm_timer
    }

    #[inline]
    pub fn rearm_timer_mut(&mut self) -> &mut RearmTimer {
        &mut self.core.rearm_timer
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

/// Ground movement can change only status and facing. The core stays
/// private so a movement edit cannot set a target or other expiry name.
pub struct MovementHotMut<'a> {
    core: &'a mut HotCore,
}

impl MovementHotMut<'_> {
    #[inline]
    pub fn status(&self) -> HotStatus {
        self.core.status
    }

    #[inline]
    pub fn on_bridge_mut(&mut self) -> &mut crate::sim::movement::movement_bridge::OnBridge {
        self.core.status.on_bridge_mut()
    }

    #[inline]
    pub fn body_facing_mut(&mut self) -> &mut FacingClass {
        &mut self.core.body_facing
    }
}

const _: () = {
    assert!(size_of::<HotMut<'_>>() == 3 * size_of::<usize>());
    assert!(size_of::<MovementHotMut<'_>>() == size_of::<usize>());
};

// Keep each field's storage path in one place. A snapshot, an ID lookup
// and a slot lookup expose the same value. Only this store can borrow
// the field mutably. Its edit methods decide which readers to invalidate.
macro_rules! component {
    ($vis:vis $group:ident.$field:ident: $ty:ty, $write:ident $(, $at:ident)?) => {
        impl HotRow {
            #[inline]
            $vis const fn $field(&self) -> $ty {
                self.$group.$field
            }
        }

        impl HotComponents {
            #[inline]
            pub(super) fn $field(&self, slot: usize) -> $ty {
                self.$group[slot].$field
            }

            #[inline]
            pub(super) fn $write(&mut self, slot: usize) -> &mut $ty {
                &mut self.$group[slot].$field
            }
        }

        impl EntityStore {
            #[inline]
            $vis fn $field(&self, stable_id: u64) -> Option<$ty> {
                self.read_col_of(stable_id, HotComponents::$field)
            }

            $(
                #[inline]
                pub fn $at(&self, slot: EntitySlot) -> $ty {
                    self.read_col_at(slot, HotComponents::$field)
                }
            )?
        }
    };
}

component!(pub core.status: HotStatus, status_mut, status_at);
component!(pub core.health: Health, health_mut, health_at);
component!(pub core.body_facing: FacingClass, body_facing_mut, body_facing_at);
component!(pub core.attack_target: TarCom, attack_target_mut, attack_target_at);
component!(pub core.rearm_timer: RearmTimer, rearm_timer_mut, rearm_timer_at);
component!(pub core.mover_facts: MoverFacts, mover_facts_mut, mover_facts_at);
component!(pub core.estimated_health: EstimatedHealth, estimated_health_mut, estimated_health_at);
component!(pub core.turret_rotation_latch: TurretRotationLatch, turret_rotation_latch_mut, turret_rotation_latch_at);

component!(pub aux.stage: StageClass, stage_mut, stage_at);
component!(pub aux.passive_scan: PassiveScan, passive_scan_mut, passive_scan_at);
component!(pub aux.move_sound: MoveSoundState, move_sound_mut, move_sound_at);
component!(pub aux.flashing: Flashing, flashing_mut, flashing_at);
component!(pub aux.body_frame_counter: BodyFrameCounter, body_frame_counter_mut, body_frame_counter_at);
component!(pub aux.unit_firing_counter: UnitFiringCounter, unit_firing_counter_mut, unit_firing_counter_at);
component!(pub aux.turret_anim_frame: TurretAnimCounter, turret_anim_frame_mut);

component!(pub events.produce_cash: ProduceCash, produce_cash_mut);
component!(pub events.airstrike_tint: AirstrikeTintState, airstrike_tint_mut, airstrike_tint_at);
component!(pub events.unit_death_counter: UnitDeathCounter, unit_death_counter_mut, unit_death_counter_at);
component!(pub events.last_fire_frame: LastFireFrame, last_fire_frame_mut, last_fire_frame_at);
component!(pub events.turret_rotate_latch: TurretRotateLatch, turret_rotate_latch_mut, turret_rotate_latch_at);

impl EntityStore {
    /// The same first member as `selected_ids().next()`, remembering the
    /// empty prefix across consecutive selection operations.
    pub fn first_selected_id(&mut self) -> Option<u64> {
        self.check_attached();
        let hot = &mut self.cols.hot;
        while hot.selected.get(hot.unselected_prefix) == Some(&false) {
            hot.unselected_prefix += 1;
        }
        self.cols.slots.ids().get(hot.unselected_prefix).copied()
    }

    /// Selected actors in stable ID order. A client keeps its own ordering
    /// of the same members while an input command is pending.
    pub fn selected_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.check_attached();
        let ids = self.cols.slots.ids();
        self.cols
            .hot
            .selected
            .iter()
            .enumerate()
            .filter(|(_, selected)| **selected)
            .map(move |(i, _)| ids[i])
    }

    /// Live IDs in stable order, reading just the selection and mission
    /// columns. A queued mission can matter even while another is current.
    pub fn selected_or_on_mission_ids(
        &self,
        mission: MissionType,
    ) -> impl Iterator<Item = u64> + '_ {
        self.check_attached();
        let wanted = MissionId::from_known(mission);
        let hot = &self.cols.hot;
        let ids = self.cols.slots.ids();
        self.cols.slots.live_indices().filter_map(move |i| {
            let order = &hot.missions[i];
            (hot.selected[i] || order.current() == wanted || order.queued() == wanted)
                .then(|| ids[i])
        })
    }

    #[inline]
    pub fn is_selected(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|slot| self.cols.hot.selected[slot])
    }

    /// Local input cannot wake an actor or invalidate simulation plans.
    /// Report a change only when the membership bit actually flipped.
    pub fn set_selected_without_waking(&mut self, id: u64, selected: bool) -> Option<bool> {
        let slot = self.slot(id)?;
        let hot = &mut self.cols.hot;
        if selected {
            hot.unselected_prefix = hot.unselected_prefix.min(slot);
        }
        Some(std::mem::replace(&mut hot.selected[slot], selected) != selected)
    }

    /// Input already handled the per-member follow changes. Clear the
    /// remaining bits and remember that no first-member scan is needed.
    pub fn clear_selection_without_waking(&mut self) {
        self.check_attached();
        let hot = &mut self.cols.hot;
        hot.selected[hot.unselected_prefix..].fill(false);
        hot.unselected_prefix = hot.selected.len();
        // Phobos `MapClass_UnselectAll_ClearLimboLaunchers` (`0x48DC90`):
        // a selected limbo launcher loses its hidden selection memo too.
        for parasite in self.cols.parasite.iter_mut() {
            parasite.set_limbo_selected(false);
        }
    }

    /// Emit deselections in the same order as the actor store.
    pub fn deselect_where_without_waking(
        &mut self,
        mut keep: impl FnMut(u64) -> bool,
        mut on_deselected: impl FnMut(u64),
    ) {
        self.check_attached();
        let ids = self.cols.slots.ids();
        for (slot, selected) in self.cols.hot.selected.iter_mut().enumerate() {
            if *selected && !keep(ids[slot]) {
                *selected = false;
                on_deselected(ids[slot]);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_selected_for_test(&mut self, id: u64, selected: bool) {
        self.set_selected_without_waking(id, selected)
            .expect("selection fixture actor");
    }
}
