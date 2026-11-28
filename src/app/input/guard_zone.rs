//! VERA guard zone order (inspired by Command & Conquer: Generals / Zero Hour):
//! assign selected ground units, aircraft, or production buildings to guard a
//! circular area until given another order.
//!
//! The player selects one or more armed mobile units and/or production
//! buildings, presses the **Guard Zone** key (`Ctrl+G` by default) and left
//! clicks the area to guard:
//!
//! - **Ground units** (infantry and vehicles) attack-move toward the guarded
//!   area (fighting enemies encountered along the way), hold position at a
//!   range-appropriate standoff distance, and engage enemies that enter the
//!   guard radius with threat prioritization and overkill prevention.
//! - **Air units** (aircraft) take off and continuously orbit over the guarded
//!   area while they have ammo, prioritizing anti-air threats and distributing
//!   fire across targets to avoid overkill. Once an aircraft runs out of finite
//!   ammo, it returns to its airfield to reload, and automatically flies back
//!   to resume patrolling the guarded area once fully rearmed.
//! - **Production buildings** (barracks, war factories, naval yards, airfields)
//!   automatically enroll every newly produced combat unit exiting that
//!   building into the building's guard zone.
//!
//! Like Ferry (`input::ferry`) and Auto Repair (`input::auto_repair`), this is
//! local input policy. It emits only ordinary synchronized engine orders
//! (`Move`, `Attack`, `AttackMove`, `Guard`, `Enter`), so nothing new goes over
//! the network and replays or other peers see the same commands without needing
//! support for this feature.
//!
//! Assignments belong to the local player's match state: they are not saved,
//! computer houses do not use them, and an assignment ends when the unit is
//! destroyed, changes owner, boards a transport, is stopped or manually ordered
//! elsewhere, gets a new guard zone, or another match starts.

use std::collections::{BTreeMap, HashSet};

use crate::app::input::commands::{
    ordinary_cell_move_goal_with, preferred_local_owner_name, try_schedule_command,
};
use crate::app::input::context_order::{AttackAction, attack_action_with};
use crate::app::input::dispatch::selected_stable_ids_in_order;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::rules::weapon_type::WeaponType;
use crate::sim::cloak_disguise::cloak_rejects_candidate;
use crate::sim::combat::{TargetKind, combat_weapon};
use crate::sim::command::Command;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::movement::{air_movement, motion_query};
use crate::sim::world::{ControlProjection, Simulation};
use crate::util::lepton::LEPTONS_PER_CELL_I32;

/// A map cell `(rx, ry)`.
type Cell = (u16, u16);

/// Logic frames between two looks at active guard assignments.
/// Four frames (~0.27 s at 15 FPS) lets fast aircraft advance to the next orbit
/// waypoint before reaching `nav_cell_is_own` or slowing down to land.
pub(crate) const CHECK_INTERVAL: u64 = 4;
/// Radius of the guarded area in cells, measured between cell centres.
pub(crate) const GUARD_RADIUS_CELLS: i64 = 8;
/// Short-range ground units inside this radius of their guard post hold
/// position rather than moving back.
pub(crate) const GROUND_HOLD_RADIUS_CELLS: i64 = 4;
/// Short-range ground units break off pursuit when a target moves farther than
/// this from the guard center. Long-range/siege units tighten their leash to
/// [`GUARD_RADIUS_CELLS`] so they do not walk past the perimeter into defenses.
pub(crate) const GROUND_LEASH_RADIUS_CELLS: i64 = GUARD_RADIUS_CELLS + 2;
/// Minimum weapon range in cells to treat a ground unit as a ranged/siege unit
/// that holds standoff distance at the perimeter (while staying locked onto a
/// valid target for [`TARGET_LOCK_TICKS`] so it never oscillates).
pub(crate) const RANGED_STANDOFF_THRESHOLD_CELLS: i64 = 6;
/// Radius of an aircraft's hexagonal patrol orbit around the guard center.
pub(crate) const AIR_ORBIT_RADIUS_CELLS: i32 = 5;
/// An orbiting aircraft advances to the next waypoint once within this many
/// cells of the current one, staying at full flight level and cruise speed.
pub(crate) const AIR_WAYPOINT_ADVANCE_CELLS: i64 = 3;
/// Aircraft break off pursuit when a target moves farther than this from the
/// guard center.
pub(crate) const AIR_LEASH_RADIUS_CELLS: i64 = GUARD_RADIUS_CELLS + 4;
/// Maximum distance from a production building's cell within which a newly
/// appeared mobile unit is attributed to that factory.
pub(crate) const FACTORY_EXIT_RADIUS_CELLS: i64 = 10;
/// Logic frames a newly sent order is given to show on the unit before the
/// state machine re-evaluates whether it failed to take effect.
pub(crate) const ORDER_GRACE_TICKS: u64 = 20;
/// Minimum commitment frames once a unit locks onto a valid target before any
/// optional target switch (overkill redistribution or siege range-switch) is
/// considered. Prevents units that need to turn/orient (such as Siege Choppers
/// or tanks) from hesitating or spinning in place.
pub(crate) const TARGET_LOCK_TICKS: u64 = 45;
/// Logic frames before re-sending an apparently stalled Move or Enter order.
pub(crate) const RESEND_TICKS: u64 = 45;
/// Cooldown between automatic support superweapon launches so a refused or
/// in-flight launch is never spammed.
pub(crate) const SUPPORT_LAUNCH_COOLDOWN_TICKS: u64 = 60;
/// Window (in logic frames, ~30 s at 15 FPS) after launching a reinforcement
/// superweapon (e.g. ParaDrop) during which newly landed friendly combat units
/// near the guard zone are automatically enrolled into GroundGuard.
pub(crate) const SUPPORT_DROP_ENROLL_TICKS: u64 = 450;
/// Safety radius in cells around an offensive superweapon aim point: if any
/// friendly/allied unit or building is inside this radius, avoid firing there
/// to prevent friendly fire.
pub(crate) const SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS: i64 = 4;
/// Overkill soft cap percentage of target HP for ground units and infinite-ammo
/// aircraft: allows generous overkill (180%) so targets die decisively while
/// still spreading fire on initial target acquisition.
const OVERKILL_SOFT_CAP_PCT: i64 = 180;
/// Overkill soft cap percentage of target HP for finite-ammo strike aircraft.
const AIR_OVERKILL_SOFT_CAP_PCT: i64 = 150;
/// Overkill hard cap percentage of target HP for finite-ammo strike aircraft:
/// extra planes keep orbiting with full ammo instead of dumping bombs on an
/// already heavily oversaturated target.
const AIR_OVERKILL_HARD_CAP_PCT: i64 = 200;
/// Upper bounds on active assignments, factories, support buildings, and orders
/// emitted in one pass.
const MAX_ASSIGNMENTS: usize = 256;
const MAX_FACTORIES: usize = 64;
const MAX_SUPPORTS: usize = 64;
const MAX_ORDERS_PER_CHECK: usize = 64;

/// Six evenly spaced offsets around the guard center at radius ~5 cells.
/// Consecutive points are ~5 cells apart so advancing at distance <= 3 keeps
/// the next waypoint well past `SlowdownDistance`.
const AIR_ORBIT_OFFSETS: [(i32, i32); 6] = [
    (AIR_ORBIT_RADIUS_CELLS, 0),
    (3, 4),
    (-3, 4),
    (-AIR_ORBIT_RADIUS_CELLS, 0),
    (-3, -4),
    (3, -4),
];

fn cell_dist_sq(a: Cell, b: Cell) -> i64 {
    let dx = i64::from(a.0) - i64::from(b.0);
    let dy = i64::from(a.1) - i64::from(b.1);
    dx * dx + dy * dy
}

pub(crate) fn within(a: Cell, b: Cell, cells: i64) -> bool {
    cell_dist_sq(a, b) <= cells * cells
}

/// Whether an assignment guards on the ground or patrols in the air.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuardKind {
    Ground,
    Air,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroundPhase {
    MovingToZone,
    Guarding,
    Engaging { target: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AirPhase {
    Patrolling,
    Engaging { target: u64 },
    Rearming,
}

/// What one look reads from a live ground guard unit.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GroundFacts {
    pub cell: Cell,
    pub mission: Option<MissionType>,
    pub has_nav_com: bool,
    pub current_target: Option<u64>,
    pub is_moving: bool,
    pub can_attack_move: bool,
    /// Standoff hold radius around `post`. Larger for ranged/siege units so
    /// they stop near the outer perimeter instead of diving into defenses.
    pub hold_radius: i64,
    /// True while the unit is still marching from far away toward the guard
    /// zone; units that support `AttackMove` keep advancing with `AttackMove`
    /// so they automatically fight enemies encountered along the road.
    pub far_from_zone: bool,
    /// `Some(id)` when the currently engaged target is still alive, visible,
    /// attackable, and inside the unit's leash around the guard center (and
    /// not superseded by a better in-range threat or overkill redistribution).
    pub target_in_leash: Option<u64>,
    /// Best visible, hostile, attackable enemy to engage now.
    pub nearest_enemy: Option<u64>,
}

/// What one look reads from a live air guard unit.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AirFacts {
    pub cell: Cell,
    pub mission: Option<MissionType>,
    pub height: i32,
    pub is_moving: bool,
    /// True when the aircraft type has a positive `Ammo=` pool.
    pub finite_ammo: bool,
    pub ammo_current: i32,
    pub ammo_max: i32,
    pub in_radio_contact: bool,
    /// `Some(id)` when the currently engaged target is still alive, visible,
    /// attackable, inside `AIR_LEASH_RADIUS_CELLS`, and not over-committed.
    pub target_in_leash: Option<u64>,
    /// Best visible, hostile, attackable enemy inside `GUARD_RADIUS_CELLS` of
    /// the guard center after threat priority and overkill filtering.
    pub nearest_enemy: Option<u64>,
    /// Friendly `UnitReload` dock building matching the aircraft's `Dock=` list.
    pub preferred_dock: Option<u64>,
}

/// The order one step of a guard assignment asks the scheduler to emit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuardAction {
    None,
    Move(Cell),
    AttackMove(Cell),
    AreaGuard(Cell),
    Attack(u64),
    EnterDock(u64),
    IdleGuard,
}

/// One ground unit's area-guard state machine.
#[derive(Debug, Clone)]
pub(crate) struct GroundGuard {
    pub entity_id: u64,
    pub center: Cell,
    pub post: Cell,
    pub phase: GroundPhase,
    pub ordered_at: u64,
    pub initial_dispatched: bool,
}

impl GroundGuard {
    pub(crate) fn new(entity_id: u64, center: Cell, post: Cell, now: u64) -> Self {
        Self {
            entity_id,
            center,
            post,
            phase: GroundPhase::MovingToZone,
            ordered_at: now,
            initial_dispatched: false,
        }
    }

    pub(crate) fn step(&mut self, facts: &GroundFacts, now: u64) -> GuardAction {
        let waited = now.saturating_sub(self.ordered_at);
        let in_grace = self.initial_dispatched && waited < ORDER_GRACE_TICKS;

        // While marching from far away to a distant guard zone (e.g. a factory
        // rally guard zone placed near the enemy base), keep AttackMove active
        // so the unit fights every enemy encountered along the road instead of
        // driving past them toward a distant target.
        if facts.far_from_zone && facts.can_attack_move {
            let active_attack_move =
                matches!(
                    facts.mission,
                    Some(MissionType::AttackMove | MissionType::Attack | MissionType::Move)
                ) && (facts.is_moving || facts.has_nav_com || facts.current_target.is_some());
            let needs_order = !self.initial_dispatched
                || self.phase != GroundPhase::MovingToZone
                || (!in_grace && !active_attack_move)
                || (waited >= RESEND_TICKS && !facts.is_moving && facts.current_target.is_none());
            if needs_order {
                self.phase = GroundPhase::MovingToZone;
                self.ordered_at = now;
                self.initial_dispatched = true;
                return GuardAction::AttackMove(self.post);
            }
            return GuardAction::None;
        }

        // Keep fighting a valid enemy already engaged within the leash before
        // switching targets.
        if let GroundPhase::Engaging { target } = self.phase {
            if facts.target_in_leash == Some(target) {
                let still_engaging = facts.mission == Some(MissionType::Attack)
                    || facts.current_target == Some(target)
                    || in_grace;
                if still_engaging {
                    return GuardAction::None;
                }
                self.ordered_at = now;
                self.initial_dispatched = true;
                return GuardAction::Attack(target);
            }
        }

        // Engage the highest-priority visible enemy that entered the guard zone
        // (or an immediate en-route enemy for units without AttackMove). Never
        // re-issue Attack for the exact same target if already attacking it.
        if let Some(enemy) = facts.nearest_enemy {
            if self.phase == (GroundPhase::Engaging { target: enemy })
                && (facts.mission == Some(MissionType::Attack)
                    || facts.current_target == Some(enemy)
                    || in_grace)
            {
                return GuardAction::None;
            }
            self.phase = GroundPhase::Engaging { target: enemy };
            self.ordered_at = now;
            self.initial_dispatched = true;
            return GuardAction::Attack(enemy);
        }

        // No enemy to engage right now: move toward the guard post until within
        // our range-appropriate hold radius, then enter AreaGuard.
        let hold_radius = facts.hold_radius.max(GROUND_HOLD_RADIUS_CELLS);
        if !within(facts.cell, self.post, hold_radius) {
            let needs_move = !self.initial_dispatched
                || self.phase != GroundPhase::MovingToZone
                || (!in_grace && !facts.is_moving && !facts.has_nav_com)
                || (waited >= RESEND_TICKS
                    && !facts.is_moving
                    && !matches!(
                        facts.mission,
                        Some(MissionType::Move | MissionType::AttackMove)
                    ));
            if needs_move {
                self.phase = GroundPhase::MovingToZone;
                self.ordered_at = now;
                self.initial_dispatched = true;
                return if facts.can_attack_move {
                    GuardAction::AttackMove(self.post)
                } else {
                    GuardAction::Move(self.post)
                };
            }
            return GuardAction::None;
        }

        let needs_area_guard = !self.initial_dispatched
            || self.phase != GroundPhase::Guarding
            || (!in_grace
                && facts.mission != Some(MissionType::AreaGuard)
                && !facts.is_moving
                && !facts.has_nav_com);
        if needs_area_guard {
            self.phase = GroundPhase::Guarding;
            self.ordered_at = now;
            self.initial_dispatched = true;
            return GuardAction::AreaGuard(self.post);
        }

        GuardAction::None
    }
}

/// One aircraft's air-patrol & rearm state machine.
#[derive(Debug, Clone)]
pub(crate) struct AirGuard {
    pub entity_id: u64,
    pub center: Cell,
    pub orbit: [Cell; 6],
    pub waypoint_idx: usize,
    pub phase: AirPhase,
    pub ordered_at: u64,
    pub ordered_waypoint: Option<Cell>,
}

impl AirGuard {
    pub(crate) fn new(
        entity_id: u64,
        center: Cell,
        orbit: [Cell; 6],
        start_phase: AirPhase,
        now: u64,
    ) -> Self {
        Self {
            entity_id,
            center,
            orbit,
            waypoint_idx: (entity_id as usize) % orbit.len(),
            phase: start_phase,
            ordered_at: now,
            ordered_waypoint: None,
        }
    }

    pub(crate) fn step(&mut self, facts: &AirFacts, now: u64) -> GuardAction {
        let waited = now.saturating_sub(self.ordered_at);
        let in_grace = self.ordered_waypoint.is_some() && waited < ORDER_GRACE_TICKS;

        // 1. Out of ammo: return to airfield and wait until fully reloaded.
        if facts.finite_ammo && facts.ammo_current <= 0 {
            let entering_rearm = self.phase != AirPhase::Rearming;
            self.phase = AirPhase::Rearming;
            self.ordered_waypoint = None;

            // Already flying to dock, landed on the pad reloading, or letting
            // Mission_Attack state 10 finish its native dock transition.
            if facts.mission == Some(MissionType::Enter)
                || (facts.height == 0 && facts.in_radio_contact)
                || facts.mission == Some(MissionType::Attack)
            {
                return GuardAction::None;
            }

            if entering_rearm || waited >= RESEND_TICKS || (!in_grace && !facts.is_moving) {
                self.ordered_at = now;
                return match facts.preferred_dock {
                    Some(dock) => GuardAction::EnterDock(dock),
                    None => GuardAction::IdleGuard,
                };
            }
            return GuardAction::None;
        }

        // 2. While rearming, stay at the airfield until ammo is completely full.
        if self.phase == AirPhase::Rearming {
            if facts.finite_ammo && facts.ammo_current < facts.ammo_max {
                if facts.mission == Some(MissionType::Enter)
                    || (facts.height == 0 && facts.in_radio_contact)
                {
                    return GuardAction::None;
                }
                if waited >= RESEND_TICKS {
                    self.ordered_at = now;
                    return match facts.preferred_dock {
                        Some(dock) => GuardAction::EnterDock(dock),
                        None => GuardAction::IdleGuard,
                    };
                }
                return GuardAction::None;
            }
            // Reload complete: immediately head back out to patrol.
            self.phase = AirPhase::Patrolling;
            self.ordered_waypoint = None;
        }

        // 3. Has ammo: continue active attack if target is still valid and in leash.
        if let AirPhase::Engaging { target } = self.phase {
            if facts.target_in_leash == Some(target) {
                let still_attacking =
                    facts.mission == Some(MissionType::Attack) || waited < ORDER_GRACE_TICKS;
                if still_attacking {
                    return GuardAction::None;
                }
                // Attack mission ended prematurely (e.g. multi-ammo aircraft
                // entered idle/Enter after one pass): re-engage the target.
                self.ordered_at = now;
                self.ordered_waypoint = None;
                return GuardAction::Attack(target);
            }
        }

        // 4. Engage the highest-priority uncovered visible enemy inside the guard
        //    radius. Never re-issue Attack for the same target while already
        //    executing an attack pass against it.
        if let Some(enemy) = facts.nearest_enemy {
            if self.phase == (AirPhase::Engaging { target: enemy })
                && (facts.mission == Some(MissionType::Attack) || waited < ORDER_GRACE_TICKS)
            {
                return GuardAction::None;
            }
            self.phase = AirPhase::Engaging { target: enemy };
            self.ordered_at = now;
            self.ordered_waypoint = None;
            return GuardAction::Attack(enemy);
        }

        // 5. No enemy (or all present targets already saturated by allied
        //    finite-ammo aircraft): continuously orbit over the guarded zone.
        self.phase = AirPhase::Patrolling;
        let current_wp = self.orbit[self.waypoint_idx];

        // Advance smoothly before reaching the waypoint cell so the Fly
        // locomotor never slows, lands, or triggers Enter_Idle_Mode.
        if within(facts.cell, current_wp, AIR_WAYPOINT_ADVANCE_CELLS) {
            self.waypoint_idx = (self.waypoint_idx + 1) % self.orbit.len();
            let next_wp = self.orbit[self.waypoint_idx];
            self.ordered_waypoint = Some(next_wp);
            self.ordered_at = now;
            return GuardAction::Move(next_wp);
        }

        let needs_move = self.ordered_waypoint != Some(current_wp)
            || (waited >= ORDER_GRACE_TICKS
                && (facts.mission != Some(MissionType::Move) || !facts.is_moving))
            || (waited >= RESEND_TICKS && !facts.is_moving);
        if needs_move {
            self.ordered_waypoint = Some(current_wp);
            self.ordered_at = now;
            return GuardAction::Move(current_wp);
        }

        GuardAction::None
    }
}

/// One active guard assignment, either ground or air.
#[derive(Debug, Clone)]
pub(crate) enum GuardAssignment {
    Ground(GroundGuard),
    Air(AirGuard),
}

impl GuardAssignment {
    pub(crate) fn entity_id(&self) -> u64 {
        match self {
            Self::Ground(g) => g.entity_id,
            Self::Air(a) => a.entity_id,
        }
    }

    pub(crate) fn center(&self) -> Cell {
        match self {
            Self::Ground(g) => g.center,
            Self::Air(a) => a.center,
        }
    }

    pub(crate) fn kind(&self) -> GuardKind {
        match self {
            Self::Ground(_) => GuardKind::Ground,
            Self::Air(_) => GuardKind::Air,
        }
    }
}

/// Which click mode is currently armed on the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArmedMode {
    /// `Ctrl+G`: assign combat units and/or production buildings (FactoryGuard).
    Guard,
    /// `G` on support building(s): assign support/superweapon deployment zones.
    Support,
}

/// Visual ring category rendered on the ground pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuardRingKind {
    Ground,
    Air,
    Support,
}

/// Behavioral mode for a support/superweapon building bound to a guard zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SupportMode {
    /// Drops friendly combat units (e.g. ParaDrop, AmerParaDrop, UnitDelivery,
    /// DropPod) onto the guard zone and auto-enrolls them into GroundGuard.
    Reinforcement,
    /// Offensive/destructive superweapon (e.g. Nuke, Lightning Storm, Psychic
    /// Dominator, Genetic Mutator, Ion Cannon, EMPulse) fired when visible
    /// enemies are in the guard zone without friendly units in the blast center.
    OffensiveStrike,
    /// Recon/reveal superweapon (SpyPlane, PsychicReveal, SonarPulse) fired at
    /// the guard center when ready.
    Recon,
}

/// One superweapon binding on a support building (e.g. Tech Airport, Nuclear
/// Silo, Weather Control, American Air Force HQ).
///
/// - When `per_building == false` (retail shared house charge, e.g. multiple
///   captured Tech Airports sharing one `ParaDropSpecial`), there is at most
///   one active binding per `sw_name` globally (last-set wins).
/// - When `per_building == true` (VERA20k `SuperWeaponPerBuilding=yes` /
///   Superweapon Limit), each building keeps its own independent zone and fires
///   when `SuperWeaponInstance::charge_owner()` belongs to that building.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SupportGuard {
    pub building_id: u64,
    pub sw_name: String,
    pub sw_kind: SuperWeaponKind,
    pub mode: SupportMode,
    pub per_building: bool,
    pub center: Cell,
    pub last_fired_at: Option<u64>,
    /// When a Reinforcement superweapon is launched, newly landed owned combat
    /// units near `center` before this tick automatically join `GroundGuard`.
    pub enroll_until: Option<u64>,
}

/// A production building whose newly produced armed mobile units automatically
/// join the specified guard zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FactoryGuard {
    pub building_id: u64,
    pub center: Cell,
    pub kind: GuardKind,
}

/// Selected entity capabilities for Guard (`Ctrl+G`) and Support (`G`) clicks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GuardCandidate {
    entity_id: u64,
    unit_kind: Option<GuardKind>,
    factory_kind: Option<GuardKind>,
    is_support: bool,
}

impl GuardCandidate {
    fn matches(self, mode: ArmedMode) -> bool {
        match mode {
            ArmedMode::Guard => self.unit_kind.is_some() || self.factory_kind.is_some(),
            ArmedMode::Support => self.is_support,
        }
    }

    fn ring_kind(self, mode: ArmedMode) -> GuardRingKind {
        match mode {
            ArmedMode::Support => GuardRingKind::Support,
            ArmedMode::Guard => match self.unit_kind.or(self.factory_kind) {
                Some(GuardKind::Air) => GuardRingKind::Air,
                _ => GuardRingKind::Ground,
            },
        }
    }
}

/// Range profile of a ground unit's weapon, used for standoff positioning and
/// en-route engagement.
#[derive(Debug, Clone, Copy)]
struct WeaponProfile {
    range_cells: i64,
    min_range_cells: i64,
}

impl WeaponProfile {
    fn is_ranged_standoff(self) -> bool {
        self.range_cells >= RANGED_STANDOFF_THRESHOLD_CELLS
    }

    fn hold_radius(self) -> i64 {
        if self.is_ranged_standoff() {
            (self.range_cells - 1).clamp(GROUND_HOLD_RADIUS_CELLS, GUARD_RADIUS_CELLS)
        } else {
            GROUND_HOLD_RADIUS_CELLS
        }
    }

    fn leash_radius(self) -> i64 {
        if self.is_ranged_standoff() {
            GUARD_RADIUS_CELLS
        } else {
            GROUND_LEASH_RADIUS_CELLS
        }
    }
}

/// Overkill saturation thresholds `(soft_cap, hard_cap)` for a candidate target
/// with current health `hp`.
fn overkill_caps(hp: i32, finite_ammo_air: bool) -> (i64, i64) {
    let hp = i64::from(hp.max(1));
    let soft_pct = if finite_ammo_air {
        AIR_OVERKILL_SOFT_CAP_PCT
    } else {
        OVERKILL_SOFT_CAP_PCT
    };
    let soft = ((hp * soft_pct) / 100).max(hp + 1);
    let hard = ((hp * AIR_OVERKILL_HARD_CAP_PCT) / 100).max(hp + 1);
    (soft, hard)
}

/// The local player's active guard zones, factory guard bindings, support
/// building bindings, and armed click state (`Ctrl+G` Guard or `G` Support).
#[derive(Debug, Default)]
pub(crate) struct GuardZoneState {
    /// Armed click mode: `Some(ArmedMode::Guard)` from `Ctrl+G`, or
    /// `Some(ArmedMode::Support)` from `G` on support building(s).
    armed: Option<ArmedMode>,
    assignments: Vec<GuardAssignment>,
    factories: Vec<FactoryGuard>,
    supports: Vec<SupportGuard>,
    /// Owned mobile unit IDs already observed, so `factories` and `supports`
    /// only enroll genuinely newly produced or air-dropped units.
    seen_owned_units: HashSet<u64>,
    seen_initialized: bool,
    /// Cached answers for draw reads while a simulation tick may be lent.
    candidates_seen: std::cell::RefCell<Vec<GuardCandidate>>,
    preview_seen: std::cell::RefCell<Option<(Cell, GuardRingKind, bool)>>,
}

impl GuardZoneState {
    pub(crate) fn armed(&self) -> bool {
        self.armed.is_some()
    }

    /// Drop the armed click; returns whether it had been armed.
    pub(crate) fn disarm(&mut self) -> bool {
        self.armed.take().is_some()
    }

    /// End guard assignments, factory bindings, and support bindings for the
    /// given entities (e.g. on Stop, manual player order, or manual SetRally).
    pub(crate) fn end_for(&mut self, entities: &[u64]) {
        if entities.is_empty() {
            return;
        }
        self.assignments
            .retain(|assignment| !entities.contains(&assignment.entity_id()));
        self.factories
            .retain(|factory| !entities.contains(&factory.building_id));
        self.supports
            .retain(|support| !entities.contains(&support.building_id));
        if self.factories.is_empty() && self.supports.is_empty() {
            self.seen_owned_units.clear();
            self.seen_initialized = false;
        }
    }

    /// Add or replace an entity's guard assignment.
    pub(crate) fn add(&mut self, assignment: GuardAssignment) {
        self.end_for(&[assignment.entity_id()]);
        if self.assignments.len() < MAX_ASSIGNMENTS {
            self.assignments.push(assignment);
        }
    }

    /// Add or replace a production building's guard binding, snapshotting
    /// already-existing owned mobile units on first activation so only newly
    /// produced units are enrolled.
    pub(crate) fn add_factory(
        &mut self,
        factory: FactoryGuard,
        sim: &Simulation,
        control: &ControlProjection<'_>,
        rules: &RuleSet,
        owner: InternedId,
    ) {
        self.factories
            .retain(|existing| existing.building_id != factory.building_id);
        if self.factories.len() < MAX_FACTORIES {
            if !self.seen_initialized {
                self.snapshot_owned_units(sim, control, rules, owner);
            }
            self.factories.push(factory);
        }
    }

    /// Add or replace a support/superweapon building's deployment zone binding.
    ///
    /// - Shared house-unique superweapons (`!per_building`): replaces any
    ///   previous binding for the same `sw_name` across ALL buildings so the
    ///   most recently assigned zone wins globally.
    /// - Per-building independent superweapons (`per_building`, VERA20k's
    ///   Superweapon Limit): replaces only an existing binding on the same
    ///   `(building_id, sw_name)`, letting multiple silos/weather devices keep
    ///   independent target zones.
    pub(crate) fn add_support(
        &mut self,
        support: SupportGuard,
        sim: &Simulation,
        control: &ControlProjection<'_>,
        rules: &RuleSet,
        owner: InternedId,
    ) {
        self.supports.retain(|existing| {
            let same_sw = existing.sw_name.eq_ignore_ascii_case(&support.sw_name);
            if !same_sw {
                return true;
            }
            if support.per_building && existing.per_building {
                existing.building_id != support.building_id
            } else {
                // Shared/unique house superweapon: last-set zone wins globally.
                false
            }
        });
        if self.supports.len() < MAX_SUPPORTS {
            if !self.seen_initialized {
                self.snapshot_owned_units(sim, control, rules, owner);
            }
            self.supports.push(support);
        }
    }

    fn snapshot_owned_units(
        &mut self,
        sim: &Simulation,
        control: &ControlProjection<'_>,
        rules: &RuleSet,
        owner: InternedId,
    ) {
        self.seen_owned_units.clear();
        for entity in sim.entities().values() {
            let id = entity.stable_id();
            if guard_unit_alive(sim, control, rules, id, owner).is_some() {
                self.seen_owned_units.insert(id);
            }
        }
        self.seen_initialized = true;
    }

    #[cfg(test)]
    pub(crate) fn assignment_count(&self) -> usize {
        self.assignments.len()
    }

    #[cfg(test)]
    pub(crate) fn factory_count(&self) -> usize {
        self.factories.len()
    }

    #[cfg(test)]
    pub(crate) fn support_count(&self) -> usize {
        self.supports.len()
    }

    #[cfg(test)]
    pub(crate) fn support_centers(&self) -> Vec<(u64, Cell)> {
        self.supports
            .iter()
            .map(|s| (s.building_id, s.center))
            .collect()
    }

    /// Enroll newly produced armed mobile units exiting guarded production
    /// buildings, and newly landed reinforcement units (e.g. ParaDrop) from
    /// guarded support buildings.
    fn enroll_new_units(
        &mut self,
        sim: &Simulation,
        control: &ControlProjection<'_>,
        rules: &RuleSet,
        owner: InternedId,
        now: u64,
    ) {
        self.factories.retain(|factory| {
            guard_factory_alive(sim, control, rules, factory.building_id, owner).is_some()
        });
        self.supports.retain(|support| {
            guard_support_building_alive(sim, control, rules, support.building_id, owner).is_some()
        });
        if self.factories.is_empty() && self.supports.is_empty() {
            self.seen_owned_units.clear();
            self.seen_initialized = false;
            return;
        }
        if !self.seen_initialized {
            self.snapshot_owned_units(sim, control, rules, owner);
            return;
        }

        // Keep `seen_owned_units` bounded to live entities.
        self.seen_owned_units
            .retain(|&id| sim.entities().get(id).is_some_and(|e| e.is_alive()));

        let mut newly_enrolled: Vec<GuardAssignment> = Vec::new();
        for entity in sim.entities().values() {
            let id = entity.stable_id();
            if self.seen_owned_units.contains(&id) {
                continue;
            }
            let Some((entity, _)) = guard_unit_alive(sim, control, rules, id, owner) else {
                continue;
            };
            self.seen_owned_units.insert(id);
            if self.assignments.iter().any(|a| a.entity_id() == id) {
                continue;
            }

            // 1. Check whether the unit exited a guarded production building.
            let target_center = if !self.factories.is_empty()
                && let Some(producer_id) =
                    find_nearest_compatible_factory(sim, control, rules, owner, id, entity)
                && let Some(factory) = self
                    .factories
                    .iter()
                    .find(|factory| factory.building_id == producer_id)
            {
                Some(factory.center)
            } else {
                // 2. Otherwise check whether it landed inside an active
                //    reinforcement drop window (e.g. ParaDrop / DropPod).
                let unit_cell = (entity.position.rx(), entity.position.ry());
                self.supports
                    .iter()
                    .filter(|s| s.enroll_until.is_some_and(|until| now <= until))
                    .filter(|s| within(unit_cell, s.center, GUARD_RADIUS_CELLS + 4))
                    .min_by_key(|s| (cell_dist_sq(unit_cell, s.center), s.building_id))
                    .map(|s| s.center)
            };

            if let Some(center) = target_center
                && let Some(assignment) =
                    assignment_for(sim, control, rules, owner, id, center, now)
            {
                newly_enrolled.push(assignment);
            }
        }

        for assignment in newly_enrolled {
            if self.assignments.len() < MAX_ASSIGNMENTS {
                self.assignments.push(assignment);
            }
        }
    }

    /// Evaluate all guarded support/superweapon buildings and emit ready
    /// `Command::LaunchSuperWeapon` orders when their trigger and safety rules
    /// are satisfied.
    fn step_supports(
        &mut self,
        sim: &Simulation,
        control: &ControlProjection<'_>,
        rules: &RuleSet,
        owner: InternedId,
        viewer: InternedId,
        now: u64,
        orders: &mut Vec<Command>,
    ) {
        if self.supports.is_empty() {
            return;
        }
        let Some(house_sws) = sim.super_weapons().get(&owner) else {
            return;
        };
        let mut fired_sw_types: Vec<InternedId> = Vec::new();
        for support in &mut self.supports {
            if orders.len() >= MAX_ORDERS_PER_CHECK {
                break;
            }
            if support
                .last_fired_at
                .is_some_and(|last| now.saturating_sub(last) < SUPPORT_LAUNCH_COOLDOWN_TICKS)
            {
                continue;
            }
            if guard_support_building_alive(sim, control, rules, support.building_id, owner)
                .is_none()
            {
                continue;
            }
            let Some((&sw_type_id, sw_inst)) = house_sws.iter().find(|(id, _)| {
                sim.interner()
                    .resolve(**id)
                    .eq_ignore_ascii_case(&support.sw_name)
            }) else {
                continue;
            };
            if fired_sw_types.contains(&sw_type_id)
                || !sw_inst.is_active()
                || !sw_inst.is_ready()
                || sw_inst.is_suspended()
            {
                continue;
            }
            // VERA20k Superweapon Limit: when each building charges its own
            // shot (`SuperWeaponPerBuilding=yes`), LaunchSuperWeapon consumes
            // `charge_owner()`'s ready silo. Fire only when THIS building is
            // the owner of the ready shot so multiple silos each strike their
            // own assigned target zone (and unbound silos stay manual).
            if support.per_building
                && let Some(ready_owner) = sw_inst.charge_owner()
                && ready_owner != support.building_id
            {
                continue;
            }
            let target_cell = match support.mode {
                SupportMode::Reinforcement => {
                    support.enroll_until = Some(now + SUPPORT_DROP_ENROLL_TICKS);
                    Some(support.center)
                }
                SupportMode::Recon => Some(support.center),
                SupportMode::OffensiveStrike => find_support_strike_cell(
                    sim,
                    rules,
                    owner,
                    viewer,
                    support.center,
                    support.sw_kind,
                ),
            };
            if let Some((target_rx, target_ry)) = target_cell {
                support.last_fired_at = Some(now);
                fired_sw_types.push(sw_type_id);
                orders.push(Command::LaunchSuperWeapon {
                    sw_type_id,
                    target_rx,
                    target_ry,
                });
            }
        }
    }

    /// Evaluate all active assignments, factory bindings, and support building
    /// bindings, returning the synchronized commands to schedule. Permanently
    /// lost units are dropped; temporarily uncontrollable units keep their
    /// guard zone and simply wait.
    pub(crate) fn check(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        now: u64,
    ) -> Vec<Command> {
        let control = sim.control_projection();
        let viewer = sim.session().current_house().unwrap_or(owner);

        // 0. Enroll newly built units exiting guarded factories and landed
        //    reinforcements from guarded support buildings.
        self.enroll_new_units(sim, &control, rules, owner, now);

        // 1. Drop permanently lost assignments (dead, dying, limbo, owner
        //    changed, boarded transport, or no longer an armed mobile unit).
        //    Do NOT drop units that are merely temporarily uncontrollable
        //    (e.g. launching spawned missiles, EMP'd, immobilized, warping).
        self.assignments.retain(|assignment| {
            guard_unit_alive(sim, &control, rules, assignment.entity_id(), owner).is_some()
        });

        // 2. Pass 1: keep units committed to their current valid target while
        //    recording committed salvo damage for Pass 2 target distribution.
        //    Units stay locked onto a valid target (avoiding orientation
        //    oscillation / spinning in place) until the target dies, leaves
        //    leash, or optional post-lock redistribution triggers.
        let mut assigned_damage: BTreeMap<u64, i64> = BTreeMap::new();
        let mut kept_targets: Vec<Option<u64>> = vec![None; self.assignments.len()];

        for (index, assignment) in self.assignments.iter().enumerate() {
            let id = assignment.entity_id();
            let Some((entity, object)) = guard_unit_alive(sim, &control, rules, id, owner) else {
                continue;
            };
            let orderable = guard_unit_orderable_now(sim, &control, rules, id, entity);

            let (current_target, center, leash, is_air_finite_ammo, engaged_for) = match assignment
            {
                GuardAssignment::Ground(guard) => {
                    let GroundPhase::Engaging { target } = guard.phase else {
                        continue;
                    };
                    let profile = unit_weapon_profile(sim, rules, entity, object);
                    let actor_cell = (entity.position.rx(), entity.position.ry());
                    // Far-away AttackMove units do not lock onto a distant target.
                    if !within(
                        actor_cell,
                        guard.center,
                        GUARD_RADIUS_CELLS + profile.range_cells,
                    ) && sim.techno_can_attack_move(id, rules)
                    {
                        continue;
                    }
                    (
                        target,
                        guard.center,
                        profile.leash_radius(),
                        false,
                        now.saturating_sub(guard.ordered_at),
                    )
                }
                GuardAssignment::Air(guard) => {
                    let AirPhase::Engaging { target } = guard.phase else {
                        continue;
                    };
                    let finite_ammo = object.ammo > 0;
                    let ammo_current = entity.ammo().map_or(object.ammo, |ammo| ammo.current());
                    if finite_ammo && ammo_current <= 0 {
                        continue;
                    }
                    (
                        target,
                        guard.center,
                        AIR_LEASH_RADIUS_CELLS,
                        finite_ammo,
                        now.saturating_sub(guard.ordered_at),
                    )
                }
            };

            if !enemy_valid_in_radius(
                sim,
                &control,
                rules,
                viewer,
                id,
                entity,
                object,
                current_target,
                center,
                leash,
            ) {
                continue;
            }

            let Some(target_entity) = sim.entities().get(current_target) else {
                continue;
            };
            let Some(target_obj) = sim.interner().object_type(target_entity.type_ref(), rules)
            else {
                continue;
            };

            let (salvo, _) = expected_salvo_and_effectiveness(
                sim,
                rules,
                entity,
                object,
                target_entity,
                target_obj,
            );
            let (_, hard_cap) = overkill_caps(target_entity.health.current(), is_air_finite_ammo);
            let already = assigned_damage.get(&current_target).copied().unwrap_or(0);

            // If this unit cannot be re-ordered right now (e.g. mid-launch),
            // still count its committed fire so teammates spread out.
            if !orderable {
                *assigned_damage.entry(current_target).or_insert(0) += salvo;
                kept_targets[index] = Some(current_target);
                continue;
            }

            // Stay committed during TARGET_LOCK_TICKS so gunships, choppers,
            // and tanks finish turning and firing instead of oscillating.
            // Ground units and infinite-ammo aircraft are never forcibly pulled
            // off an active valid target purely for overkill; overkill
            // distribution runs naturally when acquiring targets.
            let release_for_air_overkill =
                is_air_finite_ammo && engaged_for >= TARGET_LOCK_TICKS && already >= hard_cap;

            // Long-range artillery/siege units (Range >= 8) whose target moved
            // out of weapon range after TARGET_LOCK_TICKS switch to an enemy
            // already inside weapon range instead of marching into defenses.
            let siege_target_out_of_range = match assignment {
                GuardAssignment::Ground(guard) if engaged_for >= TARGET_LOCK_TICKS => {
                    let profile = unit_weapon_profile(sim, rules, entity, object);
                    if profile.is_ranged_standoff() {
                        let actor_cell = (entity.position.rx(), entity.position.ry());
                        let target_cell =
                            (target_entity.position.rx(), target_entity.position.ry());
                        !within(actor_cell, target_cell, profile.range_cells)
                            && has_any_in_range_enemy(
                                sim,
                                &control,
                                rules,
                                viewer,
                                id,
                                entity,
                                object,
                                guard.center,
                                GUARD_RADIUS_CELLS,
                                profile,
                            )
                    } else {
                        false
                    }
                }
                _ => false,
            };

            if !release_for_air_overkill && !siege_target_out_of_range {
                *assigned_damage.entry(current_target).or_insert(0) += salvo;
                kept_targets[index] = Some(current_target);
            }
        }

        // 3. Pass 2: step every orderable assignment, dynamically assigning
        //    uncovered high-priority threats and updating `assigned_damage`.
        let mut orders = Vec::new();
        self.step_supports(sim, &control, rules, owner, viewer, now, &mut orders);

        for (index, assignment) in self.assignments.iter_mut().enumerate() {
            if orders.len() >= MAX_ORDERS_PER_CHECK {
                break;
            }
            let id = assignment.entity_id();
            let Some((entity, object)) = guard_unit_alive(sim, &control, rules, id, owner) else {
                continue;
            };
            if !guard_unit_orderable_now(sim, &control, rules, id, entity) {
                continue;
            }

            let action = match assignment {
                GuardAssignment::Ground(guard) => {
                    let actor_cell = (entity.position.rx(), entity.position.ry());
                    let profile = unit_weapon_profile(sim, rules, entity, object);
                    let can_attack_move = sim.techno_can_attack_move(id, rules);
                    let far_from_zone = !within(
                        actor_cell,
                        guard.center,
                        GUARD_RADIUS_CELLS + profile.range_cells,
                    );
                    let target_in_leash = kept_targets[index];
                    let nearest_enemy =
                        if target_in_leash.is_some() || (far_from_zone && can_attack_move) {
                            None
                        } else if far_from_zone {
                            // Units without AttackMove still engage enemies
                            // encountered within weapon range along the road.
                            find_guard_enemy(
                                sim,
                                &control,
                                rules,
                                viewer,
                                id,
                                entity,
                                object,
                                actor_cell,
                                profile.range_cells + 2,
                                GuardKind::Ground,
                                profile,
                                false,
                                &assigned_damage,
                            )
                        } else {
                            find_guard_enemy(
                                sim,
                                &control,
                                rules,
                                viewer,
                                id,
                                entity,
                                object,
                                guard.center,
                                GUARD_RADIUS_CELLS,
                                GuardKind::Ground,
                                profile,
                                false,
                                &assigned_damage,
                            )
                        };
                    if let Some(chosen) = nearest_enemy
                        && let Some(target_entity) = sim.entities().get(chosen)
                        && let Some(target_obj) =
                            sim.interner().object_type(target_entity.type_ref(), rules)
                    {
                        let (salvo, _) = expected_salvo_and_effectiveness(
                            sim,
                            rules,
                            entity,
                            object,
                            target_entity,
                            target_obj,
                        );
                        *assigned_damage.entry(chosen).or_insert(0) += salvo;
                    }
                    let facts = GroundFacts {
                        cell: actor_cell,
                        mission: entity.mission.current().known(),
                        has_nav_com: entity.navigation.nav_com().is_some(),
                        current_target: entity.attack_target.target().and_then(
                            |target| match target {
                                TargetKind::Entity(id) => Some(id),
                                TargetKind::Cell(_, _) => None,
                            },
                        ),
                        is_moving: motion_query::is_moving(entity) == Some(true),
                        can_attack_move,
                        hold_radius: profile.hold_radius(),
                        far_from_zone,
                        target_in_leash,
                        nearest_enemy,
                    };
                    guard.step(&facts, now)
                }
                GuardAssignment::Air(guard) => {
                    let finite_ammo = object.ammo > 0;
                    let (ammo_current, ammo_max) = entity
                        .ammo()
                        .map_or((-1, object.ammo), |ammo| (ammo.current(), ammo.max()));
                    let has_ammo = !finite_ammo || ammo_current > 0;
                    let target_in_leash = if has_ammo { kept_targets[index] } else { None };
                    let nearest_enemy = if has_ammo && target_in_leash.is_none() {
                        let profile = unit_weapon_profile(sim, rules, entity, object);
                        find_guard_enemy(
                            sim,
                            &control,
                            rules,
                            viewer,
                            id,
                            entity,
                            object,
                            guard.center,
                            GUARD_RADIUS_CELLS,
                            GuardKind::Air,
                            profile,
                            finite_ammo,
                            &assigned_damage,
                        )
                    } else {
                        None
                    };
                    if let Some(chosen) = nearest_enemy
                        && let Some(target_entity) = sim.entities().get(chosen)
                        && let Some(target_obj) =
                            sim.interner().object_type(target_entity.type_ref(), rules)
                    {
                        let (salvo, _) = expected_salvo_and_effectiveness(
                            sim,
                            rules,
                            entity,
                            object,
                            target_entity,
                            target_obj,
                        );
                        *assigned_damage.entry(chosen).or_insert(0) += salvo;
                    }
                    let preferred_dock = if finite_ammo && ammo_current < ammo_max {
                        find_friendly_dock(sim, rules, id, entity, object)
                    } else {
                        None
                    };
                    let facts = AirFacts {
                        cell: (entity.position.rx(), entity.position.ry()),
                        mission: entity.mission.current().known(),
                        height: air_movement::current_fly_height(entity, sim.resolved_terrain()),
                        is_moving: motion_query::is_moving(entity) == Some(true),
                        finite_ammo,
                        ammo_current,
                        ammo_max,
                        in_radio_contact: !entity.seldom.radio_contacts.is_empty(),
                        target_in_leash,
                        nearest_enemy,
                        preferred_dock,
                    };
                    guard.step(&facts, now)
                }
            };
            if let Some(cmd) = action_to_command(id, action) {
                orders.push(cmd);
            }
        }
        orders
    }
}

fn action_to_command(entity_id: u64, action: GuardAction) -> Option<Command> {
    match action {
        GuardAction::None => None,
        GuardAction::Move((target_rx, target_ry)) => Some(Command::Move {
            entity_id,
            target_rx,
            target_ry,
        }),
        GuardAction::AttackMove((rx, ry)) => Some(Command::AttackMove {
            entity_id,
            target: None,
            destination: Some(TargetKind::Cell(rx, ry)),
        }),
        GuardAction::AreaGuard((rx, ry)) => Some(Command::Guard {
            entity_id,
            target: Some(TargetKind::Cell(rx, ry)),
        }),
        GuardAction::Attack(target_id) => Some(Command::Attack {
            attacker_id: entity_id,
            target_id,
        }),
        GuardAction::EnterDock(dock_id) => Some(Command::MegaMission {
            entity_id,
            mission: MissionType::Enter,
            target: None,
            destination: Some(TargetKind::Entity(dock_id)),
        }),
        GuardAction::IdleGuard => Some(Command::Guard {
            entity_id,
            target: None,
        }),
    }
}

/// Permanent validity check for a guarding mobile unit: dead, dying, limbo,
/// captured/mind-controlled, inside a transport, or non-armed/healer units
/// cannot hold a guard assignment.
fn guard_unit_alive<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<(&'a GameEntity, &'a ObjectType)> {
    let entity = sim.entities().get(id)?;
    if !entity.is_alive()
        || entity.death.is_dying()
        || entity.lifecycle.in_limbo()
        || !control.can_order_from(entity.owner(), owner)
        || entity.passenger_role().is_inside_transport()
        || !matches!(
            entity.category(),
            EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
        )
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let armed = object.primary().is_some()
        || combat_weapon::is_armed(entity, object, sim.entities(), rules, sim.interner());
    if !armed {
        return None;
    }
    // Exclude pure healers (negative primary weapon damage) so repair/medic
    // units are not ordered to attack enemies.
    let heals =
        combat_weapon::weapon_damage_value(entity, object, sim.entities(), rules, sim.interner())
            < 0;
    if heals {
        return None;
    }
    Some((entity, object))
}

/// Temporary controllability check: missile spawners mid-launch
/// (`0 < count < SpawnsNumber`), EMP'd/immobilized units, and warping chrono
/// units fail this temporarily without losing their guard zone assignment.
fn guard_unit_orderable_now(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    id: u64,
    entity: &GameEntity,
) -> bool {
    !entity.berserk.is_active()
        && !entity.is_warped_out()
        && !entity.is_mission_only()
        && sim.local_techno_controllable_with(control, id, rules)
        && sim.local_techno_is_active_with(control, id, rules)
}

/// Whether `id` is a friendly production building (barracks, war factory, naval
/// yard, or airfield) that can auto-enroll newly produced units into a guard
/// zone.
fn guard_factory_alive<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<(&'a GameEntity, &'a ObjectType, GuardKind)> {
    let entity = sim.entities().get(id)?;
    if entity.category() != EntityCategory::Structure
        || !entity.is_alive()
        || entity.death.is_dying()
        || entity.lifecycle.in_limbo()
        || !control.can_order_from(entity.owner(), owner)
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let kind = factory_guard_kind(object)?;
    Some((entity, object, kind))
}

fn factory_guard_kind(object: &ObjectType) -> Option<GuardKind> {
    match object.factory_type() {
        Some(FactoryType::AircraftType) => Some(GuardKind::Air),
        Some(FactoryType::InfantryType | FactoryType::UnitType) => Some(GuardKind::Ground),
        _ if object.unit_reload => Some(GuardKind::Air),
        _ => None,
    }
}

fn factory_produces_category(building_obj: &ObjectType, category: EntityCategory) -> bool {
    match category {
        EntityCategory::Infantry => building_obj.factory_type() == Some(FactoryType::InfantryType),
        EntityCategory::Unit => building_obj.factory_type() == Some(FactoryType::UnitType),
        EntityCategory::Aircraft => {
            building_obj.factory_type() == Some(FactoryType::AircraftType)
                || building_obj.unit_reload
        }
        _ => false,
    }
}

/// Find the closest friendly production building capable of producing `unit`
/// within [`FACTORY_EXIT_RADIUS_CELLS`] (or already in radio contact, e.g. an
/// airfield pad).
fn find_nearest_compatible_factory(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    unit_id: u64,
    unit: &GameEntity,
) -> Option<u64> {
    let unit_cell = (unit.position.rx(), unit.position.ry());
    let category = unit.category();
    let mut best: Option<((bool, i64, u64), u64)> = None;
    for candidate in sim.entities().values() {
        let candidate_id = candidate.stable_id();
        let Some((building, building_obj, _)) =
            guard_factory_alive(sim, control, rules, candidate_id, owner)
        else {
            continue;
        };
        if !factory_produces_category(building_obj, category) {
            continue;
        }
        let radio_linked = building.seldom.radio_contacts.contains(unit_id)
            || unit.seldom.radio_contacts.contains(candidate_id);
        let bcell = (building.position.rx(), building.position.ry());
        let dist_sq = cell_dist_sq(unit_cell, bcell);
        if !radio_linked && dist_sq > FACTORY_EXIT_RADIUS_CELLS * FACTORY_EXIT_RADIUS_CELLS {
            continue;
        }
        let key = (!radio_linked, dist_sq, candidate_id);
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, candidate_id));
        }
    }
    best.map(|(_, id)| id)
}

fn guard_kind_for(entity: &GameEntity) -> GuardKind {
    if entity.category() == EntityCategory::Aircraft {
        GuardKind::Air
    } else {
        GuardKind::Ground
    }
}

fn unit_weapon_profile(
    sim: &Simulation,
    rules: &RuleSet,
    entity: &GameEntity,
    object: &ObjectType,
) -> WeaponProfile {
    let weapon =
        combat_weapon::current_weapon(entity, object, sim.entities(), rules, sim.interner())
            .or_else(|| {
                combat_weapon::get_weapon(entity, object, 0, sim.entities(), rules, sim.interner())
            });
    let Some(weapon) = weapon else {
        return WeaponProfile {
            range_cells: 5,
            min_range_cells: 0,
        };
    };
    let range_cells = if weapon.range_leptons > 0 {
        i64::from(weapon.range_leptons / LEPTONS_PER_CELL_I32).max(1)
    } else {
        5
    };
    let min_range_cells = i64::from(weapon.minimum_range_leptons.max(0) / LEPTONS_PER_CELL_I32);
    WeaponProfile {
        range_cells,
        min_range_cells,
    }
}

/// Inspect a candidate enemy's armed weapon slots to determine whether it can
/// fire back at aircraft (`aa`) or ground units (`ag`).
fn candidate_threat_capabilities(
    sim: &Simulation,
    rules: &RuleSet,
    candidate: &GameEntity,
    candidate_obj: &ObjectType,
) -> (bool, bool) {
    if candidate.deactivated.is_offline() {
        return (false, false);
    }
    let mut can_hit_air = false;
    let mut can_hit_ground = false;
    for slot in [0_i32, 1_i32] {
        let Some(weapon) = combat_weapon::get_weapon(
            candidate,
            candidate_obj,
            slot,
            sim.entities(),
            rules,
            sim.interner(),
        ) else {
            continue;
        };
        if weapon.damage <= 0 {
            continue;
        }
        if let Some(projectile) = rules.weapon_projectile(weapon) {
            if projectile.aa {
                can_hit_air = true;
            }
            if projectile.ag && !projectile.aa_only {
                can_hit_ground = true;
            }
        } else {
            can_hit_ground = true;
        }
    }
    (can_hit_air, can_hit_ground)
}

/// Select the weapon `actor` would use against `target` for damage and warhead
/// effectiveness estimation.
fn actor_weapon_against<'r>(
    sim: &Simulation,
    rules: &'r RuleSet,
    actor: &GameEntity,
    actor_obj: &'r ObjectType,
    target_id: u64,
) -> Option<&'r WeaponType> {
    let facts = combat_weapon::attacker_facts(actor, actor_obj);
    let target_kind = TargetKind::Entity(target_id);
    if let Some((_, Some(selected))) = combat_weapon::select_weapon_against_in_query(
        rules,
        actor,
        actor_obj,
        &facts,
        Some(&target_kind),
        sim,
        sim.interner(),
        None,
        Some(sim.house_alliances()),
    ) && let Some(weapon) = rules.weapon(selected.weapon_id)
    {
        return Some(weapon);
    }
    combat_weapon::current_weapon(actor, actor_obj, sim.entities(), rules, sim.interner()).or_else(
        || combat_weapon::get_weapon(actor, actor_obj, 0, sim.entities(), rules, sim.interner()),
    )
}

/// Estimate `actor`'s expected salvo damage against `target` and warhead
/// effectiveness percentage (0..400).
fn expected_salvo_and_effectiveness(
    sim: &Simulation,
    rules: &RuleSet,
    actor: &GameEntity,
    actor_obj: &ObjectType,
    target: &GameEntity,
    target_obj: &ObjectType,
) -> (i64, i32) {
    let Some(weapon) = actor_weapon_against(sim, rules, actor, actor_obj, target.stable_id())
    else {
        return (1, 100);
    };
    let base_damage = weapon.damage.max(1);
    let burst = i64::from(weapon.burst.max(1));
    let versus_mult = rules.weapon_warhead(weapon).map_or(1.0, |warhead| {
        let bits = warhead
            .interaction(target_obj.armor_id())
            .multiplier()
            .bits();
        let mult = f64::from_bits(bits);
        if mult.is_finite() {
            mult.clamp(0.0, 4.0)
        } else {
            1.0
        }
    });
    let effectiveness_pct = (versus_mult * 100.0).round() as i32;
    let per_shot = ((f64::from(base_damage) * versus_mult).round() as i64).max(1);
    let shots = if actor.category() == EntityCategory::Aircraft && actor_obj.ammo > 0 {
        let ammo_cur = i64::from(
            actor
                .ammo()
                .map_or(actor_obj.ammo, |ammo| ammo.current())
                .max(1),
        );
        burst * ammo_cur.min(4)
    } else {
        // Two volleys per engagement window spreads ground fire naturally
        // across squads without under-committing against heavy armor.
        burst * 2
    };
    ((per_shot * shots).max(1), effectiveness_pct)
}

/// Check whether `candidate_id` is a live, visible, hostile, attackable enemy
/// inside `radius_cells` of `center`.
#[allow(clippy::too_many_arguments)]
fn enemy_valid_in_radius(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    viewer: InternedId,
    actor_id: u64,
    actor: &GameEntity,
    actor_obj: &ObjectType,
    candidate_id: u64,
    center: Cell,
    radius_cells: i64,
) -> bool {
    if candidate_id == actor_id {
        return false;
    }
    let Some(candidate) = sim.entities().get(candidate_id) else {
        return false;
    };
    if !candidate.is_alive()
        || candidate.death.is_dying()
        || candidate.lifecycle.in_limbo()
        || candidate.passenger_role().is_inside_transport()
        || candidate.is_warped_out()
    {
        return false;
    }
    if combat_weapon::is_ally_by_object(
        Some(sim.house_alliances()),
        sim.interner(),
        actor.owner(),
        candidate.owner(),
    ) {
        return false;
    }
    if sim
        .houses()
        .get(&candidate.owner())
        .is_some_and(|house| house.multiplay_passive())
    {
        return false;
    }
    let Some(candidate_obj) = sim.interner().object_type(candidate.type_ref(), rules) else {
        return false;
    };
    if !candidate_obj.legal_target {
        return false;
    }
    if candidate.category() == EntityCategory::Structure && candidate_obj.invisible_in_game {
        return false;
    }
    if candidate_obj.insignificant && !candidate.seldom.mind_control.is_mind_controlled() {
        return false;
    }
    let cell = (candidate.position.rx(), candidate.position.ry());
    if !within(cell, center, radius_cells) {
        return false;
    }

    // Respect fog of war, shroud, cloak, and disguise so guard never cheats
    // visibility.
    if sim.clicked_cell_is_shrouded(viewer, cell) == Ok(true) {
        return false;
    }
    if sim.fog().is_object_fogged(viewer, candidate_id) {
        return false;
    }
    let fully_cloaked = candidate
        .cloak
        .as_ref()
        .is_some_and(|cloak| cloak.is_fully_cloaked());
    let sensed = sim
        .houses()
        .index_of(viewer)
        .and_then(|idx| u8::try_from(idx).ok())
        .is_some_and(|idx| sim.fog().is_cloaked_by_house(idx, cell.0, cell.1));
    if cloak_rejects_candidate(fully_cloaked, sensed, false) {
        return false;
    }
    if !actor_obj.detect_disguise
        && candidate.is_disguised_to(
            actor.owner(),
            Some(sim.fog()),
            Some(sim.house_alliances()),
            sim.interner(),
        )
    {
        return false;
    }

    attack_action_with(
        sim,
        control,
        rules,
        actor_id,
        &TargetKind::Entity(candidate_id),
        false,
        Some(rules.overlay_registry()),
    ) == AttackAction::Attack
}

/// Whether there is any valid enemy inside `radius_cells` of `center` already
/// within `profile.range_cells` (and outside `min_range_cells`) of `actor`.
#[allow(clippy::too_many_arguments)]
fn has_any_in_range_enemy(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    viewer: InternedId,
    actor_id: u64,
    actor: &GameEntity,
    actor_obj: &ObjectType,
    center: Cell,
    radius_cells: i64,
    profile: WeaponProfile,
) -> bool {
    let actor_cell = (actor.position.rx(), actor.position.ry());
    sim.entities().values().any(|candidate| {
        let candidate_id = candidate.stable_id();
        let cell = (candidate.position.rx(), candidate.position.ry());
        if !within(actor_cell, cell, profile.range_cells) {
            return false;
        }
        if profile.min_range_cells > 0 && within(actor_cell, cell, profile.min_range_cells) {
            return false;
        }
        enemy_valid_in_radius(
            sim,
            control,
            rules,
            viewer,
            actor_id,
            actor,
            actor_obj,
            candidate_id,
            center,
            radius_cells,
        )
    })
}

/// Compute threat priority tier (lower is higher priority) for `candidate`
/// given whether the guard unit is `Air` or `Ground`.
fn threat_priority_tier(
    guard_kind: GuardKind,
    candidate: &GameEntity,
    candidate_obj: &ObjectType,
    can_hit_air: bool,
    can_hit_ground: bool,
    effectiveness_pct: i32,
) -> (u8, i32) {
    let value_weight = candidate_obj
        .cost
        .max(candidate_obj.threat_posed.saturating_mul(20))
        .max(0);
    match guard_kind {
        GuardKind::Air => {
            if can_hit_air {
                // Tier 0: Anti-air defenses and AA units that can shoot down
                // our aircraft. Prefer high-value AA defenses/vehicles first.
                let sub_tier = if candidate.category() == EntityCategory::Structure
                    || candidate.category() == EntityCategory::Unit
                {
                    0
                } else {
                    1
                };
                (sub_tier, -(value_weight + effectiveness_pct * 4))
            } else if can_hit_ground && effectiveness_pct >= 35 {
                // Tier 2: Armed combat threats (tanks, base defenses, siege)
                // that our aircraft damages effectively.
                (2, -(value_weight + effectiveness_pct * 4))
            } else if candidate_obj.cost >= 500
                || candidate_obj.factory_type().is_some()
                || candidate_obj.construction_yard
                || candidate_obj.harvester
                || can_hit_ground
            {
                // Tier 3: High-value economic/production targets or low-versus
                // armed targets (e.g. infantry vs anti-armor missiles).
                (3, -(value_weight + effectiveness_pct * 2))
            } else {
                // Tier 4: Cheap/low-effectiveness targets.
                (4, -(value_weight + effectiveness_pct))
            }
        }
        GuardKind::Ground => {
            if can_hit_ground {
                // Tier 0: Armed threats capable of hitting ground units (both
                // mobile combatants AND armed base defenses such as Prism
                // Towers, Tesla Coils, Pillboxes, Gattling Cannons).
                let tier = if effectiveness_pct >= 25 { 0 } else { 1 };
                (tier, -(value_weight / 4 + effectiveness_pct * 3))
            } else if can_hit_air {
                (2, -(value_weight / 4 + effectiveness_pct * 2))
            } else if candidate.category() != EntityCategory::Structure {
                (3, -(value_weight / 4))
            } else {
                (4, -(value_weight / 4))
            }
        }
    }
}

/// Find the best visible, hostile, attackable enemy within `radius_cells` of
/// `center`, combining:
/// 1. Overkill prevention (uncovered targets always beat saturated ones; extra
///    finite-ammo aircraft skip heavily oversaturated targets).
/// 2. Ranged/siege standoff (for long-range ground units, prefer enemies already
///    inside weapon range over enemies that force diving into defenses).
/// 3. Threat priority & warhead effectiveness (aircraft prioritize AA first;
///    ground units prioritize armed ground threats including defense turrets).
/// 4. Distance & deterministic stable-ID tie-breaking.
#[allow(clippy::too_many_arguments)]
fn find_guard_enemy(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    viewer: InternedId,
    actor_id: u64,
    actor: &GameEntity,
    actor_obj: &ObjectType,
    center: Cell,
    radius_cells: i64,
    guard_kind: GuardKind,
    profile: WeaponProfile,
    finite_ammo_air: bool,
    assigned_damage: &BTreeMap<u64, i64>,
) -> Option<u64> {
    let actor_cell = (actor.position.rx(), actor.position.ry());
    let ranged_ground = guard_kind == GuardKind::Ground && profile.is_ranged_standoff();
    let mut best: Option<((bool, i64, bool, u8, i32, i64, i64, u64), u64)> = None;

    for candidate in sim.entities().values() {
        let candidate_id = candidate.stable_id();
        if !enemy_valid_in_radius(
            sim,
            control,
            rules,
            viewer,
            actor_id,
            actor,
            actor_obj,
            candidate_id,
            center,
            radius_cells,
        ) {
            continue;
        }
        let Some(candidate_obj) = sim.interner().object_type(candidate.type_ref(), rules) else {
            continue;
        };

        let hp = candidate.health.current().max(1);
        let (soft_cap, hard_cap) = overkill_caps(hp, finite_ammo_air);
        let already = assigned_damage.get(&candidate_id).copied().unwrap_or(0);

        // Finite-ammo aircraft hold their payload in orbit rather than piling
        // onto a target already heavily oversaturated by allied aircraft.
        if finite_ammo_air && already >= hard_cap {
            continue;
        }
        let saturated = already >= soft_cap;
        let saturation_pct = if saturated {
            (already * 100) / i64::from(hp)
        } else {
            0
        };

        let cell = (candidate.position.rx(), candidate.position.ry());
        let dist_actor_sq = cell_dist_sq(actor_cell, cell);
        let dist_center_sq = cell_dist_sq(center, cell);

        // Long-range ground units prefer targets already inside their weapon
        // envelope (and outside minimum range) so they hold standoff distance.
        let needs_advance = if ranged_ground {
            !within(actor_cell, cell, profile.range_cells)
                || (profile.min_range_cells > 0
                    && within(actor_cell, cell, profile.min_range_cells))
        } else {
            false
        };

        let (can_hit_air, can_hit_ground) =
            candidate_threat_capabilities(sim, rules, candidate, candidate_obj);
        let (_, effectiveness_pct) = expected_salvo_and_effectiveness(
            sim,
            rules,
            actor,
            actor_obj,
            candidate,
            candidate_obj,
        );
        let (tier, neg_priority_score) = threat_priority_tier(
            guard_kind,
            candidate,
            candidate_obj,
            can_hit_air,
            can_hit_ground,
            effectiveness_pct,
        );

        let key = (
            saturated,
            saturation_pct,
            needs_advance,
            tier,
            neg_priority_score,
            dist_actor_sq,
            dist_center_sq,
            candidate_id,
        );
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, candidate_id));
        }
    }
    best.map(|(_, id)| id)
}

/// Find the nearest friendly `UnitReload` dock building matching the aircraft's
/// `Dock=` list, preferring docks with a free radio slot (or already linked).
fn find_friendly_dock(
    sim: &Simulation,
    rules: &RuleSet,
    aircraft_id: u64,
    aircraft: &GameEntity,
    aircraft_obj: &ObjectType,
) -> Option<u64> {
    if aircraft_obj.dock.is_empty() {
        return None;
    }
    let ac_cell = (aircraft.position.rx(), aircraft.position.ry());
    let mut best: Option<((bool, i64, u64), u64)> = None;
    for candidate in sim.entities().values() {
        if candidate.category() != EntityCategory::Structure
            || !candidate.is_alive()
            || candidate.death.is_dying()
            || candidate.lifecycle.in_limbo()
            || candidate.owner() != aircraft.owner()
        {
            continue;
        }
        let type_name = sim.interner().resolve(candidate.type_ref());
        if !aircraft_obj
            .dock
            .iter()
            .any(|dock| dock.eq_ignore_ascii_case(type_name))
        {
            continue;
        }
        let Some(building_obj) = sim.interner().object_type(candidate.type_ref(), rules) else {
            continue;
        };
        if !building_obj.unit_reload {
            continue;
        }
        let has_slot = candidate.seldom.radio_contacts.has_free_or(aircraft_id);
        let cell = (candidate.position.rx(), candidate.position.ry());
        let key = (
            !has_slot,
            cell_dist_sq(ac_cell, cell),
            candidate.stable_id(),
        );
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, candidate.stable_id()));
        }
    }
    best.map(|(_, id)| id)
}

/// Build the six hexagonal patrol waypoints around `center`, clamped safely
/// inside the playfield when map bounds are known.
pub(crate) fn build_air_orbit(sim: &Simulation, center: Cell) -> [Cell; 6] {
    let clamp_point = |dx: i32, dy: i32| -> Cell {
        let rx = (i32::from(center.0) + dx).clamp(0, i32::from(i16::MAX)) as u16;
        let ry = (i32::from(center.1) + dy).clamp(0, i32::from(i16::MAX)) as u16;
        if sim.playfield_bounds().is_some() {
            sim.clamped_click_cell((rx, ry))
        } else {
            (rx, ry)
        }
    };
    std::array::from_fn(|index| {
        let (dx, dy) = AIR_ORBIT_OFFSETS[index];
        clamp_point(dx, dy)
    })
}

/// Build one guard assignment for `entity_id` at `clicked`.
pub(crate) fn assignment_for(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    entity_id: u64,
    clicked: Cell,
    now: u64,
) -> Option<GuardAssignment> {
    let (entity, object) = guard_unit_alive(sim, control, rules, entity_id, owner)?;
    let center = if sim.playfield_bounds().is_some() {
        sim.clamped_click_cell(clicked)
    } else {
        clicked
    };
    match guard_kind_for(entity) {
        GuardKind::Ground => {
            let post =
                ordinary_cell_move_goal_with(sim, control, rules, owner, entity_id, center, false)
                    .unwrap_or(center);
            Some(GuardAssignment::Ground(GroundGuard::new(
                entity_id, center, post, now,
            )))
        }
        GuardKind::Air => {
            let orbit = build_air_orbit(sim, center);
            let start_phase =
                if object.ammo > 0 && entity.ammo().is_some_and(|ammo| ammo.current() <= 0) {
                    AirPhase::Rearming
                } else {
                    AirPhase::Patrolling
                };
            Some(GuardAssignment::Air(AirGuard::new(
                entity_id,
                center,
                orbit,
                start_phase,
                now,
            )))
        }
    }
}

/// Classify a [`SuperWeaponKind`] into its support-guard automation mode.
/// Defensive/two-click/toggle powers return `None`.
fn support_mode_for_kind(kind: SuperWeaponKind) -> Option<SupportMode> {
    match kind {
        SuperWeaponKind::ParaDrop
        | SuperWeaponKind::AmerParaDrop
        | SuperWeaponKind::UnitDelivery
        | SuperWeaponKind::DropPod => Some(SupportMode::Reinforcement),
        SuperWeaponKind::MultiMissile
        | SuperWeaponKind::LightningStorm
        | SuperWeaponKind::PsychicDominator
        | SuperWeaponKind::GeneticConverter
        | SuperWeaponKind::GenericWarhead
        | SuperWeaponKind::IonCannon
        | SuperWeaponKind::EMPulse
        | SuperWeaponKind::HunterSeeker => Some(SupportMode::OffensiveStrike),
        SuperWeaponKind::SpyPlane
        | SuperWeaponKind::PsychicReveal
        | SuperWeaponKind::SonarPulse => Some(SupportMode::Recon),
        _ => None,
    }
}

/// Whether an offensive superweapon can cause significant friendly fire around
/// its detonation point and must avoid cells near friendly/allied forces.
fn support_needs_friendly_clearance(kind: SuperWeaponKind) -> bool {
    matches!(
        kind,
        SuperWeaponKind::MultiMissile
            | SuperWeaponKind::LightningStorm
            | SuperWeaponKind::PsychicDominator
            | SuperWeaponKind::GeneticConverter
            | SuperWeaponKind::GenericWarhead
            | SuperWeaponKind::IonCannon
    )
}

/// Whether `id` is a friendly support/superweapon building whose attached
/// superweapon(s) can automatically operate on a guard zone.
fn guard_support_building_alive<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<(
    &'a GameEntity,
    &'a ObjectType,
    Vec<(String, SuperWeaponKind, SupportMode)>,
)> {
    let entity = sim.entities().get(id)?;
    if entity.category() != EntityCategory::Structure
        || !entity.is_alive()
        || entity.death.is_dying()
        || entity.lifecycle.in_limbo()
        || !control.can_order_from(entity.owner(), owner)
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let mut supported = Vec::new();
    for sw_name in [
        object.super_weapon.as_deref(),
        object.super_weapon2.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        let Some(sw_type) = rules.super_weapon(sw_name) else {
            continue;
        };
        let Some(mode) = support_mode_for_kind(sw_type.kind) else {
            continue;
        };
        if !supported
            .iter()
            .any(|(name, _, _): &(String, SuperWeaponKind, SupportMode)| {
                name.eq_ignore_ascii_case(sw_name)
            })
        {
            supported.push((sw_name.to_string(), sw_type.kind, mode));
        }
    }
    if supported.is_empty() {
        return None;
    }
    Some((entity, object, supported))
}

/// Choose the highest-value visible enemy cluster inside `GUARD_RADIUS_CELLS`
/// of `center` for an offensive superweapon, skipping aim cells with friendly
/// or allied units/buildings within [`SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS`].
fn find_support_strike_cell(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    viewer: InternedId,
    center: Cell,
    kind: SuperWeaponKind,
) -> Option<Cell> {
    let infantry_only = kind == SuperWeaponKind::GeneticConverter;
    let check_friendly_fire = support_needs_friendly_clearance(kind);

    let mut enemies: Vec<(u64, Cell, i64)> = Vec::new();
    let mut friendlies: Vec<Cell> = Vec::new();

    for entity in sim.entities().values() {
        if !entity.is_alive()
            || entity.death.is_dying()
            || entity.lifecycle.in_limbo()
            || entity.passenger_role().is_inside_transport()
            || entity.is_warped_out()
        {
            continue;
        }
        let cell = (entity.position.rx(), entity.position.ry());
        if combat_weapon::is_ally_by_object(
            Some(sim.house_alliances()),
            sim.interner(),
            owner,
            entity.owner(),
        ) {
            if check_friendly_fire
                && within(
                    cell,
                    center,
                    GUARD_RADIUS_CELLS + SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS,
                )
            {
                friendlies.push(cell);
            }
            continue;
        }
        if sim
            .houses()
            .get(&entity.owner())
            .is_some_and(|house| house.multiplay_passive())
        {
            continue;
        }
        if !within(cell, center, GUARD_RADIUS_CELLS) {
            continue;
        }
        if infantry_only && entity.category() != EntityCategory::Infantry {
            continue;
        }
        let Some(obj) = sim.interner().object_type(entity.type_ref(), rules) else {
            continue;
        };
        if !obj.legal_target
            || (entity.category() == EntityCategory::Structure && obj.invisible_in_game)
            || (obj.insignificant && !entity.seldom.mind_control.is_mind_controlled())
        {
            continue;
        }
        if sim.clicked_cell_is_shrouded(viewer, cell) == Ok(true)
            || sim.fog().is_object_fogged(viewer, entity.stable_id())
        {
            continue;
        }
        let fully_cloaked = entity
            .cloak
            .as_ref()
            .is_some_and(|cloak| cloak.is_fully_cloaked());
        let sensed = sim
            .houses()
            .index_of(viewer)
            .and_then(|idx| u8::try_from(idx).ok())
            .is_some_and(|idx| sim.fog().is_cloaked_by_house(idx, cell.0, cell.1));
        if cloak_rejects_candidate(fully_cloaked, sensed, false) {
            continue;
        }
        let weight = i64::from(obj.cost.max(obj.strength).max(100));
        enemies.push((entity.stable_id(), cell, weight));
    }

    if enemies.is_empty() {
        return None;
    }

    let mut best: Option<((i64, i64, u64), Cell)> = None;
    for &(id, cell, _) in &enemies {
        if check_friendly_fire
            && friendlies
                .iter()
                .any(|&fcell| within(cell, fcell, SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS))
        {
            continue;
        }
        let cluster_score: i64 = enemies
            .iter()
            .filter(|&&(_, other_cell, _)| within(cell, other_cell, 3))
            .map(|&(_, _, weight)| weight)
            .sum();
        let key = (-cluster_score, cell_dist_sq(center, cell), id);
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, cell));
        }
    }
    best.map(|(_, cell)| cell)
}

/// Build one factory guard binding for `building_id` at `clicked`.
pub(crate) fn factory_guard_for(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    building_id: u64,
    clicked: Cell,
) -> Option<FactoryGuard> {
    let (_, _, kind) = guard_factory_alive(sim, control, rules, building_id, owner)?;
    let center = if sim.playfield_bounds().is_some() {
        sim.clamped_click_cell(clicked)
    } else {
        clicked
    };
    Some(FactoryGuard {
        building_id,
        center,
        kind,
    })
}

/// Build one or more support/superweapon deployment bindings for `building_id`
/// at `clicked` (one per guard-compatible superweapon attached to the building).
pub(crate) fn support_guards_for(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    building_id: u64,
    clicked: Cell,
) -> Vec<SupportGuard> {
    let Some((_, building_obj, sw_list)) =
        guard_support_building_alive(sim, control, rules, building_id, owner)
    else {
        return Vec::new();
    };
    let center = if sim.playfield_bounds().is_some() {
        sim.clamped_click_cell(clicked)
    } else {
        clicked
    };
    let per_building = building_obj.super_weapon_per_building;
    sw_list
        .into_iter()
        .map(|(sw_name, sw_kind, mode)| SupportGuard {
            building_id,
            sw_name,
            sw_kind,
            mode,
            per_building,
            center,
            last_fired_at: None,
            enroll_until: None,
        })
        .collect()
}

/// The selected armed mobile units, production buildings, and support
/// buildings that can accept a Guard (`Ctrl+G`) or Support (`G`) click.
fn selected_guard_candidates(match_state: &MatchState) -> Vec<GuardCandidate> {
    crate::app::match_runtime::sim_host::home_answer(
        &match_state.sim_runtime,
        &match_state.input.guard_zone.candidates_seen,
        || find_selected_guard_candidates(match_state),
    )
}

fn find_selected_guard_candidates(match_state: &MatchState) -> Vec<GuardCandidate> {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return Vec::new();
    };
    let sim = &runtime.simulation;
    let rules = &runtime.resources.rules;
    let Some(owner) =
        preferred_local_owner_name(match_state).and_then(|name| sim.interner().get(&name))
    else {
        return Vec::new();
    };
    let control = sim.control_projection();
    selected_stable_ids_in_order(
        Some(sim),
        Some(rules),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    )
    .into_iter()
    .filter_map(|id| {
        if let Some((entity, _)) = guard_unit_alive(sim, &control, rules, id, owner)
            && guard_unit_orderable_now(sim, &control, rules, id, entity)
        {
            return Some(GuardCandidate {
                entity_id: id,
                unit_kind: Some(guard_kind_for(entity)),
                factory_kind: None,
                is_support: false,
            });
        }
        let factory_kind =
            guard_factory_alive(sim, &control, rules, id, owner).map(|(_, _, kind)| kind);
        let is_support = guard_support_building_alive(sim, &control, rules, id, owner).is_some();
        if factory_kind.is_some() || is_support {
            return Some(GuardCandidate {
                entity_id: id,
                unit_kind: None,
                factory_kind,
                is_support,
            });
        }
        None
    })
    .collect()
}

/// The Guard Zone key (`Ctrl+G`): arm the guard-area click for armed combat
/// units and production buildings (`FactoryGuard`); a second press disarms it.
/// Does NOT bind building support superweapons (those use `G`).
pub(crate) fn hotkey_pressed(match_state: &mut MatchState) {
    if match_state.input.guard_zone.armed == Some(ArmedMode::Guard) {
        match_state.input.guard_zone.disarm();
        return;
    }
    match_state.input.guard_zone.disarm();
    match_state.input.ferry.disarm();
    let eligible = selected_guard_candidates(match_state)
        .into_iter()
        .any(|c| c.matches(ArmedMode::Guard));
    if eligible {
        match_state.input.guard_zone.armed = Some(ArmedMode::Guard);
    }
}

/// The retail Guard key (`G`, `HotkeyCommand::GuardObject`): when NO selected
/// entity can accept retail AreaGuard (i.e. only buildings are selected) and at
/// least one selected building provides a guard-compatible support superweapon,
/// arm Support Deploy Zone mode (`ArmedMode::Support`) instead of doing nothing.
/// Returns `true` if `G` was consumed by support-zone mode, `false` to let
/// retail Guard run untouched.
pub(crate) fn try_support_hotkey_pressed(match_state: &mut MatchState) -> bool {
    if match_state.input.guard_zone.armed == Some(ArmedMode::Support) {
        match_state.input.guard_zone.disarm();
        return true;
    }
    let has_retail_guard_unit = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return false;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        selected_stable_ids_in_order(
            Some(sim),
            Some(rules),
            &match_state.input.selection_order,
            match_state.input.selection_order_pending,
        )
        .into_iter()
        .any(|id| sim.area_guard_key_command(id, rules).is_some())
    };
    if has_retail_guard_unit {
        return false;
    }
    let eligible = selected_guard_candidates(match_state)
        .into_iter()
        .any(|c| c.matches(ArmedMode::Support));
    if !eligible {
        return false;
    }
    match_state.input.ferry.disarm();
    match_state.input.guard_zone.armed = Some(ArmedMode::Support);
    true
}

/// The armed left click: assign selected eligible entities according to the
/// armed mode (`ArmedMode::Guard` -> units & production factories;
/// `ArmedMode::Support` -> building support/superweapon deploy zones).
/// Returns whether the click was consumed.
pub(crate) fn zone_click(match_state: &mut MatchState) -> bool {
    let Some(mode) = match_state.input.guard_zone.armed.take() else {
        return false;
    };
    let candidates: Vec<GuardCandidate> = selected_guard_candidates(match_state)
        .into_iter()
        .filter(|c| c.matches(mode))
        .collect();
    if candidates.is_empty() {
        return false;
    }
    let clicked = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
        match_state,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return true;
    };
    let (assignments, factories, supports, guard_sound) = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return true;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let Some(owner) = sim.interner().get(&owner_name) else {
            return true;
        };
        let now = sim.session().tick();
        let control = sim.control_projection();
        let mut assignments = Vec::new();
        let mut factories = Vec::new();
        let mut supports = Vec::new();
        for candidate in &candidates {
            match mode {
                ArmedMode::Guard => {
                    if candidate.unit_kind.is_some()
                        && let Some(assignment) = assignment_for(
                            sim,
                            &control,
                            rules,
                            owner,
                            candidate.entity_id,
                            clicked,
                            now,
                        )
                    {
                        assignments.push(assignment);
                    }
                    if candidate.factory_kind.is_some()
                        && let Some(fg) = factory_guard_for(
                            sim,
                            &control,
                            rules,
                            owner,
                            candidate.entity_id,
                            clicked,
                        )
                    {
                        factories.push(fg);
                    }
                }
                ArmedMode::Support => {
                    if candidate.is_support {
                        supports.extend(support_guards_for(
                            sim,
                            &control,
                            rules,
                            owner,
                            candidate.entity_id,
                            clicked,
                        ));
                    }
                }
            }
        }
        let sound = rules.general.guard_sound.as_deref().map(|sound_id| {
            crate::audio::events::GameSoundEvent::UiSound {
                sound_id: rules.sound_name(sound_id),
            }
        });
        (assignments, factories, supports, sound)
    };
    if assignments.is_empty() && factories.is_empty() && supports.is_empty() {
        return true;
    }
    let voice_event = assignments.first().and_then(|first| {
        let first_id = first.entity_id();
        match_state
            .sim_runtime
            .write_sim(crate::app::match_runtime::sim_host::SimWrite::Command)
            .and_then(|runtime| {
                crate::app::match_runtime::sound_dispatch::default_order_voice_event(
                    &mut runtime.simulation,
                    &runtime.resources.rules,
                    first_id,
                    match_state.input.selection_voice_enabled,
                )
            })
    });
    let unit_ids: Vec<u64> = assignments.iter().map(GuardAssignment::entity_id).collect();
    // Guarding overrides any active ferry route on those units.
    match_state.input.ferry.end_for(&unit_ids);
    for assignment in assignments {
        match_state.input.guard_zone.add(assignment);
    }
    if !factories.is_empty() || !supports.is_empty() {
        let mut guard_zone = std::mem::take(&mut match_state.input.guard_zone);
        if let Some(runtime) = match_state.sim_runtime.runtime()
            && let Some(owner) = runtime.simulation.interner().get(&owner_name)
        {
            let sim = &runtime.simulation;
            let control = sim.control_projection();
            for fg in factories {
                guard_zone.add_factory(fg, sim, &control, &runtime.resources.rules, owner);
            }
            for sg in supports {
                guard_zone.add_support(sg, sim, &control, &runtime.resources.rules, owner);
            }
        }
        match_state.input.guard_zone = guard_zone;
    }
    if let Some(voice) = voice_event {
        match_state.match_audio.sound_events.push(voice);
    } else {
        crate::app::input::dispatch::push_local_eva(
            &mut match_state.match_audio,
            crate::app::match_runtime::eva_producers::EVA_NEW_RALLY_POINT_ESTABLISHED,
        );
    }
    if let Some(sound) = guard_sound {
        match_state.match_audio.sound_events.push(sound);
    }
    // Kick off the first orders immediately rather than waiting for the next
    // CHECK_INTERVAL tick.
    dispatch_check(match_state, &owner_name, true);
    true
}

/// Cancel guard assignments, factory bindings, and support bindings for the
/// given entities (Stop, manual orders, manual SetRally, etc.).
pub(crate) fn stop_selected(input: &mut MatchInputState, selected: &[u64]) {
    input.guard_zone.end_for(selected);
}

/// Collect every actor or producer entity ID affected by a synchronized command
/// so manual player orders end any active guard assignment, factory binding, or
/// support binding on those entities.
pub(crate) fn collect_command_actor_ids(cmd: &Command, out: &mut Vec<u64>) {
    match cmd {
        Command::Move { entity_id, .. }
        | Command::MoveToObject { entity_id, .. }
        | Command::AttackMove { entity_id, .. }
        | Command::Guard { entity_id, .. }
        | Command::Stop { entity_id }
        | Command::Scatter { entity_id }
        | Command::DeployMcv { entity_id }
        | Command::ToggleInfantryDeploy { entity_id }
        | Command::MegaMission { entity_id, .. }
        | Command::SellBuilding { entity_id } => out.push(*entity_id),
        Command::Attack { attacker_id, .. }
        | Command::ForceAttackCell { attacker_id, .. }
        | Command::PlantC4 { attacker_id, .. } => out.push(*attacker_id),
        Command::UnloadPassengers { transport_id } => out.push(*transport_id),
        Command::CaptureBuilding { engineer_id, .. } => out.push(*engineer_id),
        Command::SetRally { producer_ids, .. } => out.extend(producer_ids.iter().copied()),
        _ => {}
    }
}

/// Once per logic frame: every [`CHECK_INTERVAL`] frames evaluate active guard
/// assignments, factory bindings, and support bindings, emitting ordinary
/// synchronized orders.
pub(crate) fn frame_pass(match_state: &mut MatchState) {
    if match_state.input.guard_zone.assignments.is_empty()
        && match_state.input.guard_zone.factories.is_empty()
        && match_state.input.guard_zone.supports.is_empty()
    {
        return;
    }
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return;
    };
    dispatch_check(match_state, &owner_name, false);
}

fn dispatch_check(match_state: &mut MatchState, owner_name: &str, immediate: bool) {
    let mut guard_zone = std::mem::take(&mut match_state.input.guard_zone);
    let orders = match match_state.sim_runtime.runtime() {
        Some(runtime) => {
            let sim = &runtime.simulation;
            let now = sim.session().tick();
            match sim.interner().get(owner_name) {
                Some(owner) if immediate || now % CHECK_INTERVAL == 0 => {
                    guard_zone.check(sim, &runtime.resources.rules, owner, now)
                }
                _ => Vec::new(),
            }
        }
        None => Vec::new(),
    };
    match_state.input.guard_zone = guard_zone;
    for order in orders {
        let _ = try_schedule_command(match_state, owner_name, order);
    }
}

/// Preview of the armed Guard Zone click under the cursor:
/// `(cell, ring_kind, accepted)`.
fn armed_preview(match_state: &MatchState) -> Option<(Cell, GuardRingKind, bool)> {
    if !match_state.input.guard_zone.armed() {
        return None;
    }
    crate::app::match_runtime::sim_host::home_answer(
        &match_state.sim_runtime,
        &match_state.input.guard_zone.preview_seen,
        || find_armed_preview(match_state),
    )
}

fn find_armed_preview(match_state: &MatchState) -> Option<(Cell, GuardRingKind, bool)> {
    let mode = match_state.input.guard_zone.armed?;
    let candidates: Vec<GuardCandidate> = selected_guard_candidates(match_state)
        .into_iter()
        .filter(|c| c.matches(mode))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let runtime = match_state.sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    let clicked = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
        match_state,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let ring_kind = match mode {
        ArmedMode::Support => GuardRingKind::Support,
        ArmedMode::Guard => {
            if candidates
                .iter()
                .all(|c| c.ring_kind(mode) == GuardRingKind::Air)
            {
                GuardRingKind::Air
            } else {
                GuardRingKind::Ground
            }
        }
    };
    let accepted = sim.playfield_bounds().is_none_or(|bounds| {
        crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(clicked.0), i32::from(clicked.1)),
            Some(bounds),
            sim.resolved_terrain(),
        )
    });
    Some((clicked, ring_kind, accepted))
}

/// Whether the armed Guard Zone click would be accepted under the cursor;
/// `None` while not armed.
pub(crate) fn armed_click_accepted(match_state: &MatchState) -> Option<bool> {
    armed_preview(match_state).map(|(_, _, accepted)| accepted)
}

/// One circle of the guard zone's ground marks: 64 corners in leptons at ground
/// height under its center.
#[derive(Debug, Clone)]
pub(crate) struct GuardZoneRing {
    pub points: Vec<DriveCoord>,
    /// Visual ring style: ground (green), air (sky blue), or support (amber).
    pub kind: GuardRingKind,
    /// True when previewing an armed click over a refused cell.
    pub refused: bool,
}

/// Guard zone circles to draw: one for each distinct guarded area of currently
/// selected guarding units, production buildings, or support buildings, plus
/// the preview ring under the cursor when armed.
pub(crate) fn marks(match_state: &MatchState) -> Vec<GuardZoneRing> {
    use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

    let frame = match_state.sim_runtime.frame();
    let mut shown: Vec<(Cell, GuardRingKind)> = Vec::new();
    for assignment in &match_state.input.guard_zone.assignments {
        let selected = frame
            .and_then(|frame| frame.object(assignment.entity_id()))
            .is_some_and(|entity| entity.selection.is_selected());
        if !selected {
            continue;
        }
        let kind = match assignment.kind() {
            GuardKind::Ground => GuardRingKind::Ground,
            GuardKind::Air => GuardRingKind::Air,
        };
        let key = (assignment.center(), kind);
        if !shown.contains(&key) {
            shown.push(key);
        }
    }
    for factory in &match_state.input.guard_zone.factories {
        let selected = frame
            .and_then(|frame| frame.object(factory.building_id))
            .is_some_and(|entity| entity.selection.is_selected());
        if !selected {
            continue;
        }
        let kind = match factory.kind {
            GuardKind::Ground => GuardRingKind::Ground,
            GuardKind::Air => GuardRingKind::Air,
        };
        let key = (factory.center, kind);
        if !shown.contains(&key) {
            shown.push(key);
        }
    }
    for support in &match_state.input.guard_zone.supports {
        let selected = frame
            .and_then(|frame| frame.object(support.building_id))
            .is_some_and(|entity| entity.selection.is_selected());
        if !selected {
            continue;
        }
        let key = (support.center, GuardRingKind::Support);
        if !shown.contains(&key) {
            shown.push(key);
        }
    }
    let preview = armed_preview(match_state);
    if shown.is_empty() && preview.is_none() {
        return Vec::new();
    }
    let cells = match_state
        .sim_view()
        .and_then(|view| crate::app::match_runtime::sim_tick::tactical_cells(view.simulation()));
    let radius = (GUARD_RADIUS_CELLS as f32 + 0.5) * LEPTONS_PER_CELL_I32 as f32;
    let ring = |at: Cell, kind: GuardRingKind, refused: bool| {
        let level = cells
            .and_then(|cells| cells.cell_level(at.0, at.1))
            .unwrap_or(0);
        let x = (i32::from(at.0) * LEPTONS_PER_CELL_I32 + LEPTONS_PER_CELL_I32 / 2) as f32;
        let y = (i32::from(at.1) * LEPTONS_PER_CELL_I32 + LEPTONS_PER_CELL_I32 / 2) as f32;
        let z = i32::from(level) * GROUND_LEVEL_HEIGHT_LEPTONS;
        GuardZoneRing {
            points: (0..64)
                .map(|corner| {
                    let angle = std::f32::consts::TAU * corner as f32 / 64.0;
                    DriveCoord {
                        x: (x + radius * angle.cos()) as i32,
                        y: (y + radius * angle.sin()) as i32,
                        z,
                    }
                })
                .collect(),
            kind,
            refused,
        }
    };

    let mut rings = Vec::new();
    for (center, kind) in shown {
        rings.push(ring(center, kind, false));
    }
    if let Some((clicked, kind, accepted)) = preview {
        rings.push(ring(clicked, kind, !accepted));
    }
    rings
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "guard_zone_tests.rs"]
mod tests;
