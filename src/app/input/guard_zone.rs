//! VERA guard zone order (inspired by Command & Conquer: Generals / Zero Hour):
//! assign selected ground or air units to guard a circular area until given
//! another order.
//!
//! The player selects one or more armed mobile units, presses the **Guard Zone**
//! key (`Alt+G` by default) and left clicks the area to guard:
//!
//! - **Ground units** (infantry and vehicles) move to the guarded area, enter
//!   area guard, and actively engage enemies that enter the guard radius. When
//!   enemies are destroyed or retreat beyond the leash, the units return to the
//!   guarded area.
//! - **Air units** (aircraft) take off and continuously orbit over the guarded
//!   area while they have ammo, attacking enemies that enter the area. Once an
//!   aircraft runs out of finite ammo, it returns to its airfield to reload, and
//!   automatically flies back to resume patrolling the guarded area once fully
//!   rearmed.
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

use crate::app::input::commands::{
    ordinary_cell_move_goal_with, preferred_local_owner_name, try_schedule_command,
};
use crate::app::input::context_order::{AttackAction, attack_action_with};
use crate::app::input::dispatch::selected_stable_ids_in_order;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::cloak_disguise::cloak_rejects_candidate;
use crate::sim::combat::{TargetKind, combat_weapon};
use crate::sim::command::Command;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::movement::{air_movement, motion_query};
use crate::sim::world::{ControlProjection, Simulation};

/// A map cell `(rx, ry)`.
type Cell = (u16, u16);

/// Logic frames between two looks at active guard assignments.
/// Four frames (~0.27 s at 15 FPS) lets fast aircraft advance to the next orbit
/// waypoint before reaching `nav_cell_is_own` or slowing down to land.
pub(crate) const CHECK_INTERVAL: u64 = 4;
/// Radius of the guarded area in cells, measured between cell centres.
pub(crate) const GUARD_RADIUS_CELLS: i64 = 8;
/// Ground units inside this radius of their guard post hold position rather
/// than moving back.
pub(crate) const GROUND_HOLD_RADIUS_CELLS: i64 = 4;
/// Ground units break off pursuit when a target moves farther than this from
/// the guard center.
pub(crate) const GROUND_LEASH_RADIUS_CELLS: i64 = GUARD_RADIUS_CELLS + 3;
/// Radius of an aircraft's hexagonal patrol orbit around the guard center.
pub(crate) const AIR_ORBIT_RADIUS_CELLS: i32 = 5;
/// An orbiting aircraft advances to the next waypoint once within this many
/// cells of the current one, staying at full flight level and cruise speed.
pub(crate) const AIR_WAYPOINT_ADVANCE_CELLS: i64 = 3;
/// Aircraft break off pursuit when a target moves farther than this from the
/// guard center.
pub(crate) const AIR_LEASH_RADIUS_CELLS: i64 = GUARD_RADIUS_CELLS + 4;
/// Logic frames a newly sent order is given to show on the unit before the
/// state machine re-evaluates whether it failed to take effect.
pub(crate) const ORDER_GRACE_TICKS: u64 = 20;
/// Logic frames before re-sending an apparently stalled Move or Enter order.
pub(crate) const RESEND_TICKS: u64 = 45;
/// Upper bounds on active assignments and orders emitted in one check pass.
const MAX_ASSIGNMENTS: usize = 256;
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
    /// `Some(id)` when the currently engaged target is still alive, visible,
    /// attackable, and inside `GROUND_LEASH_RADIUS_CELLS` of the guard center.
    pub target_in_leash: Option<u64>,
    /// Best visible, hostile, attackable enemy inside `GUARD_RADIUS_CELLS` of
    /// the guard center.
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
    /// attackable, and inside `AIR_LEASH_RADIUS_CELLS` of the guard center.
    pub target_in_leash: Option<u64>,
    /// Best visible, hostile, attackable enemy inside `GUARD_RADIUS_CELLS` of
    /// the guard center.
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

        // Engage any visible enemy that entered the guard zone.
        if let Some(enemy) = facts.nearest_enemy {
            self.phase = GroundPhase::Engaging { target: enemy };
            self.ordered_at = now;
            self.initial_dispatched = true;
            return GuardAction::Attack(enemy);
        }

        // No enemy in the zone (and prior target gone or out of leash):
        // return to the guard post or hold AreaGuard there.
        if !within(facts.cell, self.post, GROUND_HOLD_RADIUS_CELLS) {
            let needs_move = !self.initial_dispatched
                || self.phase != GroundPhase::MovingToZone
                || (!in_grace && !facts.is_moving && !facts.has_nav_com)
                || (waited >= RESEND_TICKS
                    && !facts.is_moving
                    && facts.mission != Some(MissionType::Move));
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

        // 4. Engage any visible enemy inside the guard radius.
        if let Some(enemy) = facts.nearest_enemy {
            self.phase = AirPhase::Engaging { target: enemy };
            self.ordered_at = now;
            self.ordered_waypoint = None;
            return GuardAction::Attack(enemy);
        }

        // 5. No enemy: continuously orbit over the guarded zone.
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

/// The local player's active guard zones and armed Guard Zone click state.
#[derive(Debug, Default)]
pub(crate) struct GuardZoneState {
    /// The Guard Zone key was pressed: the next left click names the area to
    /// guard.
    armed: bool,
    assignments: Vec<GuardAssignment>,
    /// Cached answers for draw reads while a simulation tick may be lent.
    candidates_seen: std::cell::RefCell<Vec<(u64, GuardKind)>>,
    preview_seen: std::cell::RefCell<Option<(Cell, bool, bool)>>,
}

impl GuardZoneState {
    pub(crate) fn armed(&self) -> bool {
        self.armed
    }

    /// Drop the armed click; returns whether it had been armed.
    pub(crate) fn disarm(&mut self) -> bool {
        std::mem::take(&mut self.armed)
    }

    /// End guard assignments for the given entities (e.g. on Stop or manual
    /// player order).
    pub(crate) fn end_for(&mut self, entities: &[u64]) {
        if entities.is_empty() {
            return;
        }
        self.assignments
            .retain(|assignment| !entities.contains(&assignment.entity_id()));
    }

    /// Add or replace an entity's guard assignment.
    pub(crate) fn add(&mut self, assignment: GuardAssignment) {
        self.end_for(&[assignment.entity_id()]);
        if self.assignments.len() < MAX_ASSIGNMENTS {
            self.assignments.push(assignment);
        }
    }

    #[cfg(test)]
    pub(crate) fn assignment_count(&self) -> usize {
        self.assignments.len()
    }

    /// Evaluate all active assignments and return the synchronized commands to
    /// schedule. Assignments whose units are no longer alive or controllable
    /// are dropped.
    pub(crate) fn check(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        now: u64,
    ) -> Vec<Command> {
        let control = sim.control_projection();
        let viewer = sim.session().current_house().unwrap_or(owner);
        let mut orders = Vec::new();
        self.assignments.retain_mut(|assignment| {
            let id = assignment.entity_id();
            let Some((entity, object)) = guard_unit(sim, &control, rules, id, owner) else {
                return false;
            };
            if orders.len() >= MAX_ORDERS_PER_CHECK {
                return true;
            }
            let action = match assignment {
                GuardAssignment::Ground(guard) => {
                    let target_in_leash = match guard.phase {
                        GroundPhase::Engaging { target }
                            if enemy_valid_in_radius(
                                sim,
                                &control,
                                rules,
                                viewer,
                                id,
                                entity,
                                object,
                                target,
                                guard.center,
                                GROUND_LEASH_RADIUS_CELLS,
                            ) =>
                        {
                            Some(target)
                        }
                        _ => None,
                    };
                    let nearest_enemy = if target_in_leash.is_some() {
                        None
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
                        )
                    };
                    let facts = GroundFacts {
                        cell: (entity.position.rx(), entity.position.ry()),
                        mission: entity.mission.current().known(),
                        has_nav_com: entity.navigation.nav_com().is_some(),
                        current_target: entity.attack_target.target().and_then(
                            |target| match target {
                                TargetKind::Entity(id) => Some(id),
                                TargetKind::Cell(_, _) => None,
                            },
                        ),
                        is_moving: motion_query::is_moving(entity) == Some(true),
                        can_attack_move: sim.techno_can_attack_move(id, rules),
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
                    let target_in_leash = if has_ammo {
                        match guard.phase {
                            AirPhase::Engaging { target }
                                if enemy_valid_in_radius(
                                    sim,
                                    &control,
                                    rules,
                                    viewer,
                                    id,
                                    entity,
                                    object,
                                    target,
                                    guard.center,
                                    AIR_LEASH_RADIUS_CELLS,
                                ) =>
                            {
                                Some(target)
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let nearest_enemy = if has_ammo && target_in_leash.is_none() {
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
                        )
                    } else {
                        None
                    };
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
            true
        });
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

/// Whether `id` is an armed, controllable mobile unit belonging to `owner`
/// that can guard a zone.
fn guard_unit<'a>(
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
        || entity.berserk.is_active()
        || entity.is_warped_out()
        || entity.is_mission_only()
        || !control.can_order_from(entity.owner(), owner)
        || entity.passenger_role().is_inside_transport()
        || !matches!(
            entity.category(),
            EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
        )
        || !sim.local_techno_controllable_with(control, id, rules)
        || !sim.local_techno_is_active_with(control, id, rules)
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let armed = combat_weapon::is_armed(entity, object, sim.entities(), rules, sim.interner());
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

fn guard_kind_for(entity: &GameEntity) -> GuardKind {
    if entity.category() == EntityCategory::Aircraft {
        GuardKind::Air
    } else {
        GuardKind::Ground
    }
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

/// Find the best visible, hostile, attackable enemy within `radius_cells` of
/// `center`. Active mobile threats take priority over enemy structures, then
/// nearest to the guard unit, then nearest to the zone center, then lowest
/// stable ID for deterministic ordering.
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
) -> Option<u64> {
    let actor_cell = (actor.position.rx(), actor.position.ry());
    let mut best: Option<((bool, i64, i64, u64), u64)> = None;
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
        let cell = (candidate.position.rx(), candidate.position.ry());
        let key = (
            candidate.category() == EntityCategory::Structure,
            cell_dist_sq(actor_cell, cell),
            cell_dist_sq(center, cell),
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
    let (entity, object) = guard_unit(sim, control, rules, entity_id, owner)?;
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

/// The selected armed mobile units that can accept a Guard Zone order.
fn selected_guard_units(match_state: &MatchState) -> Vec<(u64, GuardKind)> {
    crate::app::match_runtime::sim_host::home_answer(
        &match_state.sim_runtime,
        &match_state.input.guard_zone.candidates_seen,
        || find_selected_guard_units(match_state),
    )
}

fn find_selected_guard_units(match_state: &MatchState) -> Vec<(u64, GuardKind)> {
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
        let (entity, _) = guard_unit(sim, &control, rules, id, owner)?;
        Some((id, guard_kind_for(entity)))
    })
    .collect()
}

/// The Guard Zone key: arm the guard-area click when at least one eligible
/// armed unit is selected; a second press disarms it.
pub(crate) fn hotkey_pressed(match_state: &mut MatchState) {
    if match_state.input.guard_zone.disarm() {
        return;
    }
    match_state.input.ferry.disarm();
    match_state.input.guard_zone.armed = !selected_guard_units(match_state).is_empty();
}

/// The armed left click: assign every selected eligible unit to guard the
/// clicked area. Returns whether the click was consumed.
pub(crate) fn zone_click(match_state: &mut MatchState) -> bool {
    if !match_state.input.guard_zone.disarm() {
        return false;
    }
    let units = selected_guard_units(match_state);
    if units.is_empty() {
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
    let (assignments, guard_sound) = {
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
        let assignments: Vec<GuardAssignment> = units
            .iter()
            .filter_map(|&(id, _)| assignment_for(sim, &control, rules, owner, id, clicked, now))
            .collect();
        let sound = rules.general.guard_sound.as_deref().map(|sound_id| {
            crate::audio::events::GameSoundEvent::UiSound {
                sound_id: rules.sound_name(sound_id),
            }
        });
        (assignments, sound)
    };
    if assignments.is_empty() {
        return true;
    }
    let first_id = assignments[0].entity_id();
    let voice_event = match_state
        .sim_runtime
        .write_sim(crate::app::match_runtime::sim_host::SimWrite::Command)
        .and_then(|runtime| {
            crate::app::match_runtime::sound_dispatch::default_order_voice_event(
                &mut runtime.simulation,
                &runtime.resources.rules,
                first_id,
                match_state.input.selection_voice_enabled,
            )
        });
    let ids: Vec<u64> = assignments.iter().map(GuardAssignment::entity_id).collect();
    // Guarding overrides any active ferry route on those units.
    match_state.input.ferry.end_for(&ids);
    for assignment in assignments {
        match_state.input.guard_zone.add(assignment);
    }
    if let Some(voice) = voice_event {
        match_state.match_audio.sound_events.push(voice);
    }
    if let Some(sound) = guard_sound {
        match_state.match_audio.sound_events.push(sound);
    }
    // Kick off the first orders immediately rather than waiting for the next
    // CHECK_INTERVAL tick.
    dispatch_check(match_state, &owner_name, true);
    true
}

/// Cancel guard assignments for the given entities (Stop, manual orders, etc.).
pub(crate) fn stop_selected(input: &mut MatchInputState, selected: &[u64]) {
    input.guard_zone.end_for(selected);
}

/// Extract the actor entity ID from a synchronized or semantic command so
/// manual player orders end any active guard assignment on that unit.
pub(crate) fn command_actor_id(cmd: &Command) -> Option<u64> {
    match cmd {
        Command::Move { entity_id, .. }
        | Command::MoveToObject { entity_id, .. }
        | Command::AttackMove { entity_id, .. }
        | Command::Guard { entity_id, .. }
        | Command::Stop { entity_id }
        | Command::Scatter { entity_id }
        | Command::DeployMcv { entity_id }
        | Command::ToggleInfantryDeploy { entity_id }
        | Command::MegaMission { entity_id, .. } => Some(*entity_id),
        Command::Attack { attacker_id, .. }
        | Command::ForceAttackCell { attacker_id, .. }
        | Command::PlantC4 { attacker_id, .. } => Some(*attacker_id),
        Command::UnloadPassengers { transport_id } => Some(*transport_id),
        Command::CaptureBuilding { engineer_id, .. } => Some(*engineer_id),
        _ => None,
    }
}

/// Once per logic frame: every [`CHECK_INTERVAL`] frames evaluate active guard
/// assignments and emit ordinary synchronized orders.
pub(crate) fn frame_pass(match_state: &mut MatchState) {
    if match_state.input.guard_zone.assignments.is_empty() {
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

/// Preview of the armed Guard Zone click under the cursor: `(cell, air_only, accepted)`.
fn armed_preview(match_state: &MatchState) -> Option<(Cell, bool, bool)> {
    if !match_state.input.guard_zone.armed() {
        return None;
    }
    crate::app::match_runtime::sim_host::home_answer(
        &match_state.sim_runtime,
        &match_state.input.guard_zone.preview_seen,
        || find_armed_preview(match_state),
    )
}

fn find_armed_preview(match_state: &MatchState) -> Option<(Cell, bool, bool)> {
    let units = selected_guard_units(match_state);
    if units.is_empty() {
        return None;
    }
    let runtime = match_state.sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    let clicked = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
        match_state,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let air_only = units.iter().all(|&(_, kind)| kind == GuardKind::Air);
    let accepted = sim.playfield_bounds().is_none_or(|bounds| {
        crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(clicked.0), i32::from(clicked.1)),
            Some(bounds),
            sim.resolved_terrain(),
        )
    });
    Some((clicked, air_only, accepted))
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
    /// True for air patrol zones; false for ground guard zones.
    pub air: bool,
    /// True when previewing an armed click over a refused cell.
    pub refused: bool,
}

/// Guard zone circles to draw: one for each distinct guarded area of currently
/// selected guarding units, plus the preview ring under the cursor when armed.
pub(crate) fn marks(match_state: &MatchState) -> Vec<GuardZoneRing> {
    use crate::util::lepton::{GROUND_LEVEL_HEIGHT_LEPTONS, LEPTONS_PER_CELL_I32};

    let frame = match_state.sim_runtime.frame();
    let mut shown: Vec<(Cell, bool)> = Vec::new();
    for assignment in &match_state.input.guard_zone.assignments {
        let selected = frame
            .and_then(|frame| frame.object(assignment.entity_id()))
            .is_some_and(|entity| entity.selection.is_selected());
        if !selected {
            continue;
        }
        let key = (assignment.center(), assignment.kind() == GuardKind::Air);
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
    let ring = |at: Cell, air: bool, refused: bool| {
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
            air,
            refused,
        }
    };

    let mut rings = Vec::new();
    for (center, air) in shown {
        rings.push(ring(center, air, false));
    }
    if let Some((clicked, air_only, accepted)) = preview {
        rings.push(ring(clicked, air_only, !accepted));
    }
    rings
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "guard_zone_tests.rs"]
mod tests;
