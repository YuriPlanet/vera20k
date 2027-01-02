//! VERA guard zone order (inspired by Command & Conquer: Generals / Zero Hour):
//! assign selected ground units, aircraft, production buildings, or support
//! buildings to guard or deploy onto a circular area until given another order.
//!
//! - **Combat units & production buildings (`Ctrl+G`)**:
//!   - **Ground units** (infantry and vehicles) attack-move toward the guarded
//!     area (fighting enemies encountered along the way), hold position at a
//!     range-appropriate standoff distance, and engage enemies entering the
//!     guard radius with threat prioritization, target commitment, and overkill
//!     prevention.
//!   - **Air units** (aircraft) take off and continuously orbit over the
//!     guarded area while they have ammo, prioritizing anti-air threats and
//!     distributing fire across targets. When finite ammo runs out, they return
//!     to a friendly airfield to reload to full and automatically fly back to
//!     resume patrolling.
//!   - **Production buildings** (barracks, war factories, naval yards,
//!     airfields) automatically enroll newly produced combat units exiting that
//!     building into the building's guard zone.
//! - **Support / superweapon buildings (`G` when only buildings are selected)**:
//!   - Automatically launch ready reinforcement (`ParaDrop`, `AmerParaDrop`,
//!     `UnitDelivery`, `DropPod`), offensive strike (`MultiMissile`,
//!     `LightningStorm`, `PsychicDominator`, `GeneticConverter`, `IonCannon`,
//!     etc. with friendly-fire clearance), or recon (`SpyPlane`,
//!     `PsychicReveal`, `SonarPulse`) powers onto the deployment zone, enrolling
//!     landed reinforcements into ground guard.
//!   - Shared house-unique powers (`SuperWeaponPerBuilding=no`) keep one global
//!     deployment zone (last-set wins); VERA20k per-building superweapons
//!     (`SuperWeaponPerBuilding=yes`) keep independent per-building zones and
//!     fire each building's own `charge_owner()` shot.
//!
//! Like Ferry (`input::ferry`) and Auto Repair (`input::auto_repair`), this is
//! local input policy. It emits only ordinary synchronized engine orders
//! (`Move`, `Attack`, `AttackMove`, `Guard`, `Enter`, `LaunchSuperWeapon`), so
//! nothing new goes over the network and replays or other peers see the same
//! commands without needing support for this feature.
//!
//! Assignments belong to the local player's match state: they are not saved,
//! computer houses do not use them, and an assignment ends when the unit is
//! destroyed, changes owner, boards a transport, is stopped or manually ordered
//! elsewhere, gets a new guard zone, or another match starts.

mod buildings;
mod targeting;

use std::collections::{BTreeMap, HashSet};

use buildings::{
    FactoryGuard, SupportGuard, SupportMode, factory_guard_for, find_nearest_compatible_factory,
    find_support_strike_cell, guard_factory_alive, guard_support_building_alive,
    support_guards_for,
};
use targeting::{
    ActorRef, EnemySearch, TargetScanCtx, enemy_valid_in_radius, expected_salvo_and_effectiveness,
    find_friendly_dock, find_guard_enemy, guard_kind_for, guard_unit_alive,
    guard_unit_orderable_now, has_any_in_range_enemy, overkill_caps, record_assigned_damage,
    unit_weapon_profile,
};

use crate::app::input::commands::{ordinary_cell_move_goal_with, try_schedule_command_parts};
use crate::app::input::dispatch::selected_stable_ids_in_order;
use crate::app::input::state::MatchInputState;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::net::live_commands::LiveCommandSession;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::DriveCoord;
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
const CHECK_INTERVAL: u64 = 4;
/// Radius of the guarded area in cells, measured between cell centres.
const GUARD_RADIUS_CELLS: i64 = 8;
/// Short-range ground units inside this radius of their guard post hold
/// position rather than moving back.
const GROUND_HOLD_RADIUS_CELLS: i64 = 4;
/// Short-range ground units break off pursuit when a target moves farther than
/// this from the guard center. Ranged/siege units tighten their leash to
/// [`GUARD_RADIUS_CELLS`] so they do not walk past the perimeter into defenses.
const GROUND_LEASH_RADIUS_CELLS: i64 = GUARD_RADIUS_CELLS + 2;
/// Minimum weapon range in cells to treat a ground unit as a ranged/siege unit
/// that holds standoff distance at the perimeter (while staying locked onto a
/// valid target for [`TARGET_LOCK_TICKS`] so it never oscillates).
const RANGED_STANDOFF_THRESHOLD_CELLS: i64 = 6;
/// Radius of an aircraft's hexagonal patrol orbit around the guard center.
const AIR_ORBIT_RADIUS_CELLS: i32 = 5;
/// An orbiting aircraft advances to the next waypoint once within this many
/// cells of the current one, staying at full flight level and cruise speed.
const AIR_WAYPOINT_ADVANCE_CELLS: i64 = 3;
/// Aircraft break off pursuit when a target moves farther than this from the
/// guard center.
const AIR_LEASH_RADIUS_CELLS: i64 = GUARD_RADIUS_CELLS + 4;
/// Maximum distance from a production building's cell within which a newly
/// appeared mobile unit is attributed to that factory.
const FACTORY_EXIT_RADIUS_CELLS: i64 = 10;
/// Logic frames a newly sent order is given to show on the unit before the
/// state machine re-evaluates whether it failed to take effect.
const ORDER_GRACE_TICKS: u64 = 20;
/// Minimum commitment frames once a unit locks onto a valid target before any
/// optional target switch (overkill redistribution or siege range-switch) is
/// considered. Prevents units that need to turn/orient (such as Siege Choppers
/// or tanks) from hesitating or spinning in place.
const TARGET_LOCK_TICKS: u64 = 45;
/// Logic frames before re-sending an apparently stalled Move or Enter order.
const RESEND_TICKS: u64 = 45;
/// Cooldown between automatic support superweapon launches so a refused or
/// in-flight launch is never spammed.
const SUPPORT_LAUNCH_COOLDOWN_TICKS: u64 = 60;
/// Window (in logic frames, ~30 s at 15 FPS) after launching a reinforcement
/// superweapon (e.g. ParaDrop) during which newly landed friendly combat units
/// near the guard zone are automatically enrolled into GroundGuard.
const SUPPORT_DROP_ENROLL_TICKS: u64 = 450;
/// Safety radius in cells around an offensive superweapon aim point: if any
/// friendly/allied unit or building is inside this radius, avoid firing there
/// to prevent friendly fire.
const SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS: i64 = 4;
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

fn within(a: Cell, b: Cell, cells: i64) -> bool {
    cell_dist_sq(a, b) <= cells * cells
}

/// Whether an assignment guards on the ground or patrols in the air.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardKind {
    Ground,
    Air,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroundPhase {
    MovingToZone,
    Guarding,
    Engaging { target: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AirPhase {
    Patrolling,
    Engaging { target: u64 },
    Rearming,
}

/// What one look reads from a live ground guard unit.
#[derive(Debug, Clone, Copy)]
struct GroundFacts {
    cell: Cell,
    mission: Option<MissionType>,
    has_nav_com: bool,
    current_target: Option<u64>,
    is_moving: bool,
    can_attack_move: bool,
    /// Standoff hold radius around `post`. Larger for ranged/siege units so
    /// they stop near the outer perimeter instead of diving into defenses.
    hold_radius: i64,
    /// True while the unit is still marching from far away toward the guard
    /// zone; units that support `AttackMove` keep advancing with `AttackMove`
    /// so they automatically fight enemies encountered along the road.
    far_from_zone: bool,
    /// `Some(id)` when the currently engaged target is still alive, visible,
    /// attackable, and inside the unit's leash around the guard center (and
    /// not superseded by a post-lock in-range threat switch).
    target_in_leash: Option<u64>,
    /// Best visible, hostile, attackable enemy to engage now.
    nearest_enemy: Option<u64>,
}

/// What one look reads from a live air guard unit.
#[derive(Debug, Clone, Copy)]
struct AirFacts {
    cell: Cell,
    mission: Option<MissionType>,
    height: i32,
    is_moving: bool,
    /// True when the aircraft type has a positive `Ammo=` pool.
    finite_ammo: bool,
    ammo_current: i32,
    ammo_max: i32,
    in_radio_contact: bool,
    /// `Some(id)` when the currently engaged target is still alive, visible,
    /// attackable, inside `AIR_LEASH_RADIUS_CELLS`, and not over-committed.
    target_in_leash: Option<u64>,
    /// Best visible, hostile, attackable enemy inside `GUARD_RADIUS_CELLS` of
    /// the guard center after threat priority and overkill filtering.
    nearest_enemy: Option<u64>,
    /// Friendly `UnitReload` dock building matching the aircraft's `Dock=` list.
    preferred_dock: Option<u64>,
}

/// The order one step of a guard assignment asks the scheduler to emit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardAction {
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
struct GroundGuard {
    entity_id: u64,
    center: Cell,
    post: Cell,
    phase: GroundPhase,
    ordered_at: u64,
    initial_dispatched: bool,
}

impl GroundGuard {
    fn new(entity_id: u64, center: Cell, post: Cell, now: u64) -> Self {
        Self {
            entity_id,
            center,
            post,
            phase: GroundPhase::MovingToZone,
            ordered_at: now,
            initial_dispatched: false,
        }
    }

    fn step(&mut self, facts: &GroundFacts, now: u64) -> GuardAction {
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
        if let GroundPhase::Engaging { target } = self.phase
            && facts.target_in_leash == Some(target)
        {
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
struct AirGuard {
    entity_id: u64,
    center: Cell,
    orbit: [Cell; 6],
    waypoint_idx: usize,
    phase: AirPhase,
    ordered_at: u64,
    ordered_waypoint: Option<Cell>,
}

impl AirGuard {
    fn new(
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

    fn step(&mut self, facts: &AirFacts, now: u64) -> GuardAction {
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
        if let AirPhase::Engaging { target } = self.phase
            && facts.target_in_leash == Some(target)
        {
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
enum GuardAssignment {
    Ground(GroundGuard),
    Air(AirGuard),
}

impl GuardAssignment {
    fn entity_id(&self) -> u64 {
        match self {
            Self::Ground(g) => g.entity_id,
            Self::Air(a) => a.entity_id,
        }
    }

    fn center(&self) -> Cell {
        match self {
            Self::Ground(g) => g.center,
            Self::Air(a) => a.center,
        }
    }

    fn kind(&self) -> GuardKind {
        match self {
            Self::Ground(_) => GuardKind::Ground,
            Self::Air(_) => GuardKind::Air,
        }
    }
}

/// Which click mode is currently armed on the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArmedMode {
    /// `Ctrl+G`: assign combat units and/or production buildings (FactoryGuard).
    Guard,
    /// `G` on support building(s): assign support/superweapon deployment zones.
    Support,
}

/// Visual ring category rendered on the ground pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardRingKind {
    Ground,
    Air,
    Support,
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

/// The local player's active guard zones, factory guard bindings, support
/// building bindings, and armed click state (`Ctrl+G` Guard or `G` Support).
#[derive(Debug, Default)]
pub struct GuardZoneState {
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
    pub fn armed(&self) -> bool {
        self.armed.is_some()
    }

    /// Drop the armed click; returns whether it had been armed.
    pub fn disarm(&mut self) -> bool {
        self.armed.take().is_some()
    }

    /// End guard assignments, factory bindings, and support bindings for the
    /// given entities (e.g. on Stop, manual player order, or SellBuilding).
    pub fn end_for(&mut self, entities: &[u64]) {
        if entities.is_empty() {
            return;
        }
        self.assignments
            .retain(|assignment| !entities.contains(&assignment.entity_id()));
        self.factories
            .retain(|factory| !entities.contains(&factory.building_id));
        self.supports
            .retain(|support| !entities.contains(&support.building_id));
        self.reset_seen_if_unused();
    }

    /// End only production-factory bindings for the given buildings (e.g. on
    /// manual `SetRally`, leaving any independent support deploy zone intact).
    fn end_factories_for(&mut self, buildings: &[u64]) {
        if buildings.is_empty() {
            return;
        }
        self.factories
            .retain(|factory| !buildings.contains(&factory.building_id));
        self.reset_seen_if_unused();
    }

    fn reset_seen_if_unused(&mut self) {
        if self.factories.is_empty() && self.supports.is_empty() {
            self.seen_owned_units.clear();
            self.seen_initialized = false;
        }
    }

    /// Add or replace an entity's guard assignment.
    fn add(&mut self, assignment: GuardAssignment) {
        self.end_for(&[assignment.entity_id()]);
        if self.assignments.len() < MAX_ASSIGNMENTS {
            self.assignments.push(assignment);
        }
    }

    /// Add or replace a production building's guard binding, snapshotting
    /// already-existing owned mobile units on first activation so only newly
    /// produced units are enrolled.
    fn add_factory(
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
    fn add_support(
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
    fn support_count(&self) -> usize {
        self.supports.len()
    }

    #[cfg(test)]
    fn support_centers(&self) -> Vec<(u64, Cell)> {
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
            self.reset_seen_if_unused();
            return;
        }
        if !self.seen_initialized {
            self.snapshot_owned_units(sim, control, rules, owner);
            return;
        }

        // Keep `seen_owned_units` bounded to live entities.
        self.seen_owned_units
            .retain(|&id| sim.entities().is_alive(id));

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
    fn step_supports(&mut self, ctx: TargetScanCtx<'_>, now: u64, orders: &mut Vec<Command>) {
        if self.supports.is_empty() {
            return;
        }
        let Some(house_sws) = ctx.sim.super_weapons().get(&ctx.owner) else {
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
            if guard_support_building_alive(
                ctx.sim,
                ctx.control,
                ctx.rules,
                support.building_id,
                ctx.owner,
            )
            .is_none()
            {
                continue;
            }
            let Some((&sw_type_id, sw_inst)) = house_sws.iter().find(|(id, _)| {
                ctx.sim
                    .interner()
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
                SupportMode::OffensiveStrike => {
                    find_support_strike_cell(ctx, support.center, support.sw_kind)
                }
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
    fn check(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        now: u64,
    ) -> Vec<Command> {
        let control = sim.control_projection();
        let viewer = sim.session().current_house().unwrap_or(owner);
        let ctx = TargetScanCtx {
            sim,
            control: &control,
            rules,
            owner,
            viewer,
        };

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
            let actor = ActorRef { id, entity, object };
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

            if !enemy_valid_in_radius(ctx, actor, current_target, center, leash) {
                continue;
            }

            let Some((target_entity, target_core)) = sim.entities().get_with_core(current_target)
            else {
                continue;
            };
            let Some(target_obj) = sim.interner().object_type(target_entity.type_ref(), rules)
            else {
                continue;
            };

            let (salvo, _) =
                expected_salvo_and_effectiveness(sim, rules, actor, target_entity, target_obj);
            let (_, hard_cap) =
                overkill_caps(target_core.health().current(), is_air_finite_ammo);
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

            // Ranged/siege units (Range >= RANGED_STANDOFF_THRESHOLD_CELLS)
            // whose target moved out of weapon range after TARGET_LOCK_TICKS
            // switch to an enemy already inside weapon range instead of
            // marching into defenses.
            let siege_target_out_of_range = match assignment {
                GuardAssignment::Ground(guard) if engaged_for >= TARGET_LOCK_TICKS => {
                    let profile = unit_weapon_profile(sim, rules, entity, object);
                    if profile.is_ranged_standoff() {
                        let actor_cell = (entity.position.rx(), entity.position.ry());
                        let target_cell =
                            (target_entity.position.rx(), target_entity.position.ry());
                        !within(actor_cell, target_cell, profile.range_cells)
                            && has_any_in_range_enemy(
                                ctx,
                                actor,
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

        // 3. Pass 2: step support buildings and every orderable assignment,
        //    dynamically assigning uncovered high-priority threats and updating
        //    `assigned_damage`.
        let mut orders = Vec::new();
        self.step_supports(ctx, now, &mut orders);

        for (index, assignment) in self.assignments.iter_mut().enumerate() {
            if orders.len() >= MAX_ORDERS_PER_CHECK {
                break;
            }
            let id = assignment.entity_id();
            let blocks_landing = sim.entities().flight_attitude(id).blocks_landing();
            let Some((entity, object)) = guard_unit_alive(sim, &control, rules, id, owner) else {
                continue;
            };
            if !guard_unit_orderable_now(sim, &control, rules, id, entity) {
                continue;
            }
            let actor = ActorRef { id, entity, object };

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
                                ctx,
                                actor,
                                EnemySearch {
                                    center: actor_cell,
                                    radius_cells: profile.range_cells + 2,
                                    guard_kind: GuardKind::Ground,
                                    profile,
                                    finite_ammo_air: false,
                                },
                                &assigned_damage,
                            )
                        } else {
                            find_guard_enemy(
                                ctx,
                                actor,
                                EnemySearch {
                                    center: guard.center,
                                    radius_cells: GUARD_RADIUS_CELLS,
                                    guard_kind: GuardKind::Ground,
                                    profile,
                                    finite_ammo_air: false,
                                },
                                &assigned_damage,
                            )
                        };
                    if let Some(chosen) = nearest_enemy {
                        record_assigned_damage(sim, rules, actor, chosen, &mut assigned_damage);
                    }
                    let facts = GroundFacts {
                        cell: actor_cell,
                        mission: sim
                            .entities()
                            .mission(id)
                            .and_then(|mission| mission.current().known()),
                        has_nav_com: entity.navigation.nav_com().is_some(),
                        current_target: sim
                            .entities()
                            .attack_target_of(entity.stable_id())
                            .and_then(|target| match target {
                                TargetKind::Entity(id) => Some(id),
                                TargetKind::Cell(_, _) => None,
                            },
                        ),
                        is_moving: motion_query::is_moving(entity, blocks_landing) == Some(true),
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
                            ctx,
                            actor,
                            EnemySearch {
                                center: guard.center,
                                radius_cells: GUARD_RADIUS_CELLS,
                                guard_kind: GuardKind::Air,
                                profile,
                                finite_ammo_air: finite_ammo,
                            },
                            &assigned_damage,
                        )
                    } else {
                        None
                    };
                    if let Some(chosen) = nearest_enemy {
                        record_assigned_damage(sim, rules, actor, chosen, &mut assigned_damage);
                    }
                    let preferred_dock = if finite_ammo && ammo_current < ammo_max {
                        find_friendly_dock(sim, rules, actor)
                    } else {
                        None
                    };
                    let facts = AirFacts {
                        cell: (entity.position.rx(), entity.position.ry()),
                        mission: sim
                            .entities()
                            .mission(id)
                            .and_then(|mission| mission.current().known()),
                        height: {
                            let cells = sim
                                .resolved_terrain()
                                .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
                            air_movement::queried_flight_height(
                                entity,
                                sim.entities().on_bridge(id),
                                cells.as_ref(),
                            )
                        },
                        is_moving: motion_query::is_moving(entity, blocks_landing) == Some(true),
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

/// Build the six hexagonal patrol waypoints around `center`, clamped safely
/// inside the playfield when map bounds are known.
fn build_air_orbit(sim: &Simulation, center: Cell) -> [Cell; 6] {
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
fn assignment_for(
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

/// The selected armed mobile units, production buildings, and support
/// buildings that can accept a Guard (`Ctrl+G`) or Support (`G`) click.
fn selected_guard_candidates(
    input: &MatchInputState,
    sim_runtime: &SimHost,
) -> Vec<GuardCandidate> {
    crate::app::match_runtime::sim_host::home_answer(
        sim_runtime,
        &input.guard_zone().candidates_seen,
        || find_selected_guard_candidates(input, sim_runtime),
    )
}

/// Whether this field unit can take a guard assignment at the moment.
pub fn can_assign_unit(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    id: u64,
    owner: InternedId,
) -> bool {
    guard_unit_alive(sim, control, rules, id, owner)
        .is_some_and(|(entity, _)| guard_unit_orderable_now(sim, control, rules, id, entity))
}

fn find_selected_guard_candidates(
    input: &MatchInputState,
    sim_runtime: &SimHost,
) -> Vec<GuardCandidate> {
    let Some(runtime) = sim_runtime.runtime() else {
        return Vec::new();
    };
    let sim = &runtime.simulation;
    let rules = &runtime.resources.rules;
    let Some(owner) = sim_runtime
        .local_player_owner()
        .and_then(|name| sim.interner().get(name))
    else {
        return Vec::new();
    };
    let control = sim.control_projection();
    selected_stable_ids_in_order(
        Some(sim),
        Some(rules),
        input.selection_order(),
        input.selection_order_pending(),
    )
    .into_iter()
    .filter_map(|id| {
        if can_assign_unit(sim, &control, rules, id, owner)
            && let Some(entity) = sim.entities().get(id)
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
pub fn hotkey_pressed(input: &mut MatchInputState, sim_runtime: &SimHost) {
    if input.guard_zone().armed == Some(ArmedMode::Guard) {
        input.guard_zone_mut().disarm();
        return;
    }
    input.guard_zone_mut().disarm();
    input.ferry_mut().disarm();
    let eligible = selected_guard_candidates(input, sim_runtime)
        .into_iter()
        .any(|c| c.matches(ArmedMode::Guard));
    if eligible {
        input.guard_zone_mut().armed = Some(ArmedMode::Guard);
    }
}

/// The retail Guard key (`G`, `HotkeyCommand::GuardObject`): when NO selected
/// entity can accept retail AreaGuard (i.e. only buildings are selected) and at
/// least one selected building provides a guard-compatible support superweapon,
/// arm Support Deploy Zone mode (`ArmedMode::Support`) instead of doing nothing.
/// Returns `true` if `G` was consumed by support-zone mode, `false` to let
/// retail Guard run untouched.
pub fn try_support_hotkey_pressed(
    input: &mut MatchInputState,
    sim_runtime: &SimHost,
) -> bool {
    if input.guard_zone().armed == Some(ArmedMode::Support) {
        input.guard_zone_mut().disarm();
        return true;
    }
    let has_retail_guard_unit = {
        let Some(runtime) = sim_runtime.runtime() else {
            return false;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        selected_stable_ids_in_order(
            Some(sim),
            Some(rules),
            input.selection_order(),
            input.selection_order_pending(),
        )
        .into_iter()
        .any(|id| sim.area_guard_key_command(id, rules).is_some())
    };
    if has_retail_guard_unit {
        return false;
    }
    let eligible = selected_guard_candidates(input, sim_runtime)
        .into_iter()
        .any(|c| c.matches(ArmedMode::Support));
    if !eligible {
        return false;
    }
    input.ferry_mut().disarm();
    input.guard_zone_mut().armed = Some(ArmedMode::Support);
    true
}

/// The armed left click: assign selected eligible entities according to the
/// armed mode (`ArmedMode::Guard` -> units & production factories;
/// `ArmedMode::Support` -> building support/superweapon deploy zones).
/// Returns whether the click was consumed.
pub fn zone_click(
    input: &mut MatchInputState,
    sim_runtime: &mut SimHost,
    match_audio: &mut MatchAudioState,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
) -> bool {
    let Some(mode) = input.guard_zone_mut().armed.take() else {
        return false;
    };
    let candidates: Vec<GuardCandidate> = selected_guard_candidates(input, sim_runtime)
        .into_iter()
        .filter(|c| c.matches(mode))
        .collect();
    if candidates.is_empty() {
        return false;
    }
    let clicked = crate::app::input::camera::screen_point_to_world_cell(
        input,
        sim_runtime,
        input.cursor_x(),
        input.cursor_y(),
    );
    let Some(owner_name) = sim_runtime.local_player_owner().map(str::to_owned) else {
        return true;
    };
    let (assignments, factories, supports, guard_sound) = {
        let Some(runtime) = sim_runtime.runtime() else {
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
        sim_runtime
            .write_sim(crate::app::match_runtime::sim_host::SimWrite::Command)
            .and_then(|runtime| {
                crate::app::match_runtime::sound_dispatch::default_order_voice_event(
                    &mut runtime.simulation,
                    &runtime.resources.rules,
                    first_id,
                    None,
                    input.selection_voice_enabled(),
                )
            })
    });
    let unit_ids: Vec<u64> = assignments.iter().map(GuardAssignment::entity_id).collect();
    // Guarding overrides any active ferry route on those units.
    input.ferry_mut().end_for(&unit_ids);
    for assignment in assignments {
        input.guard_zone_mut().add(assignment);
    }
    if !factories.is_empty() || !supports.is_empty() {
        let mut guard_zone = std::mem::take(input.guard_zone_mut());
        if let Some(runtime) = sim_runtime.runtime()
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
        *input.guard_zone_mut() = guard_zone;
    }
    if let Some(voice) = voice_event {
        match_audio.sound_events_mut().push(voice);
    } else {
        match_audio.push_local_eva(
            crate::app::match_runtime::eva_producers::EVA_NEW_RALLY_POINT_ESTABLISHED,
        );
    }
    if let Some(sound) = guard_sound {
        match_audio.sound_events_mut().push(sound);
    }
    // Kick off the first orders immediately rather than waiting for the next
    // CHECK_INTERVAL tick.
    dispatch_check(
        input,
        sim_runtime,
        match_diagnostics,
        live_network,
        &owner_name,
        true,
    );
    true
}

/// Cancel guard assignments, factory bindings, and support bindings for the
/// given entities (Stop, Guard, Scatter, Deploy), and disarm any pending
/// click mode.
pub fn stop_selected(input: &mut MatchInputState, selected: &[u64]) {
    input.guard_zone_mut().disarm();
    input.guard_zone_mut().end_for(selected);
}

/// Cancel guard/factory/support bindings superseded by accepted manual context
/// commands. `Command::SetRally` clears only production-factory bindings so an
/// independent support deployment zone on the same building stays intact.
pub fn cancel_for_commands(input: &mut MatchInputState, commands: &[CommandEnvelope]) {
    let mut full_cancel = Vec::new();
    let mut factory_only = Vec::new();
    for env in commands {
        match &env.payload {
            Command::Move { entity_id, .. }
            | Command::MoveToObject { entity_id, .. }
            | Command::AttackMove { entity_id, .. }
            | Command::Guard { entity_id, .. }
            | Command::Stop { entity_id }
            | Command::Scatter { entity_id }
            | Command::DeployMcv { entity_id }
            | Command::ToggleInfantryDeploy { entity_id }
            | Command::MegaMission { entity_id, .. }
            | Command::SellBuilding { entity_id } => full_cancel.push(*entity_id),
            Command::Attack { attacker_id, .. }
            | Command::ForceAttackCell { attacker_id, .. }
            | Command::PlantC4 { attacker_id, .. } => full_cancel.push(*attacker_id),
            Command::UnloadPassengers { transport_id } => full_cancel.push(*transport_id),
            Command::CaptureBuilding { engineer_id, .. } => full_cancel.push(*engineer_id),
            Command::SetRally { producer_ids, .. } => {
                factory_only.extend(producer_ids.iter().copied())
            }
            _ => {}
        }
    }
    if !full_cancel.is_empty() || !factory_only.is_empty() {
        input.guard_zone_mut().disarm();
    }
    input.guard_zone_mut().end_for(&full_cancel);
    input.guard_zone_mut().end_factories_for(&factory_only);
}

/// Once per logic frame: every [`CHECK_INTERVAL`] frames evaluate active guard
/// assignments, factory bindings, and support bindings, emitting ordinary
/// synchronized orders.
pub fn frame_pass(
    input: &mut MatchInputState,
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
) {
    if input.guard_zone().assignments.is_empty()
        && input.guard_zone().factories.is_empty()
        && input.guard_zone().supports.is_empty()
    {
        return;
    }
    let Some(owner_name) = sim_runtime.local_player_owner().map(str::to_owned) else {
        return;
    };
    dispatch_check(
        input,
        sim_runtime,
        match_diagnostics,
        live_network,
        &owner_name,
        false,
    );
}

fn dispatch_check(
    input: &mut MatchInputState,
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
    owner_name: &str,
    immediate: bool,
) {
    let mut guard_zone = std::mem::take(input.guard_zone_mut());
    let orders = match sim_runtime.runtime() {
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
    *input.guard_zone_mut() = guard_zone;
    for order in orders {
        let _ = try_schedule_command_parts(
            sim_runtime,
            match_diagnostics,
            live_network,
            owner_name,
            order,
        );
    }
}

/// Preview of the armed Guard Zone click under the cursor:
/// `(cell, ring_kind, accepted)`.
fn armed_preview(
    input: &MatchInputState,
    sim_runtime: &SimHost,
) -> Option<(Cell, GuardRingKind, bool)> {
    if !input.guard_zone().armed() {
        return None;
    }
    crate::app::match_runtime::sim_host::home_answer(
        sim_runtime,
        &input.guard_zone().preview_seen,
        || find_armed_preview(input, sim_runtime),
    )
}

fn find_armed_preview(
    input: &MatchInputState,
    sim_runtime: &SimHost,
) -> Option<(Cell, GuardRingKind, bool)> {
    let mode = input.guard_zone().armed?;
    let candidates: Vec<GuardCandidate> = selected_guard_candidates(input, sim_runtime)
        .into_iter()
        .filter(|c| c.matches(mode))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let runtime = sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    let clicked = crate::app::input::camera::screen_point_to_world_cell(
        input,
        sim_runtime,
        input.cursor_x(),
        input.cursor_y(),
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
    // The cursor asks this of the live world: an off-map click stamps the
    // query's own Dummy, never the simulation's.
    let cells = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let accepted = sim.playfield_bounds().is_none_or(|bounds| {
        crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
            (i32::from(clicked.0), i32::from(clicked.1)),
            Some(bounds),
            sim.resolved_terrain(),
            cells.as_ref(),
        )
    });
    Some((clicked, ring_kind, accepted))
}

/// Whether the armed Guard Zone click would be accepted under the cursor;
/// `None` while not armed.
pub fn armed_click_accepted(input: &MatchInputState, sim_runtime: &SimHost) -> Option<bool> {
    armed_preview(input, sim_runtime).map(|(_, _, accepted)| accepted)
}

/// One circle of the guard zone's ground marks: 64 corners in leptons at ground
/// height under its center.
#[derive(Debug, Clone)]
pub struct GuardZoneRing {
    pub points: Vec<DriveCoord>,
    /// Visual ring style: ground (green), air (sky blue), or support (amber).
    pub kind: GuardRingKind,
    /// True when previewing an armed click over a refused cell.
    pub refused: bool,
}

/// Guard zone circles to draw: one for each distinct guarded area of currently
/// selected guarding units, production buildings, or support buildings, plus
/// the preview ring under the cursor when armed.
pub fn marks(
    input: &MatchInputState,
    sim_runtime: &SimHost,
    is_selected: impl Fn(u64) -> bool,
) -> Vec<GuardZoneRing> {
    use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

    let mut shown: Vec<(Cell, GuardRingKind)> = Vec::new();
    for assignment in &input.guard_zone().assignments {
        if !is_selected(assignment.entity_id()) {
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
    for factory in &input.guard_zone().factories {
        if !is_selected(factory.building_id) {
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
    for support in &input.guard_zone().supports {
        if !is_selected(support.building_id) {
            continue;
        }
        let key = (support.center, GuardRingKind::Support);
        if !shown.contains(&key) {
            shown.push(key);
        }
    }
    let preview = armed_preview(input, sim_runtime);
    if shown.is_empty() && preview.is_none() {
        return Vec::new();
    }
    let cells = sim_runtime
        .runtime()
        .and_then(|rt| crate::app::match_runtime::sim_tick::tactical_cells(&rt.simulation));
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
