//! How VERA AI's commander leads its army (docs/en/vera-ai.md).
//!
//! A land unit goes where its `MovementZone=` takes it, so the commander
//! sorts its land units into bands that reach the same places; fliers reach
//! everything. An attack aims at an enemy building some of them reach and
//! goes with the bands that reach it and the fliers. The army gathers at a
//! rally point between its base and the enemy. It sets out when the units
//! that reach the target outweigh what defends it, the enemy's whole known
//! army and the defenses around the target, by `AttackPercent=`; it advances
//! in steps, waiting for its units at each, and falls back once the enemy
//! around it outweighs it. At the target it breaks the defenses first, then
//! the buildings, while it fights every unit that comes. Units near an enemy
//! inside the base turn on it; a big enough raid calls the army home.
//!
//! Where no land path leads to the enemy, transports carry land units over
//! the water to a landing place near the target ([`ferry`]) and fliers
//! attack on their own. Aircraft that reload at airfields strike targets
//! with little anti-air fire around; ships fight where water reaches the
//! enemy; engineers take the tech buildings near the base. Every order is a
//! player's command, given again only when it changes or the unit stands
//! idle.
//!
//! Terror drones hunt enemy vehicles on purpose, miners first, one drone to
//! a victim, where the fire around it would not kill the drone before it
//! latches on ([`hunt_with_drones`]); jets that reload at an airfield strike
//! what one load of their weapons hurts most, away from strong anti-air.
//!
//! Each attack has its own leaning ([`ArmyState::lean`], rolled with the
//! think's [`Dice`] after each launch): among targets about as good as the
//! best it takes the one it leans to, it gathers a few cells to one side,
//! sets out at odds a little above or below `AttackPercent=`, and on a long
//! way may come in from a flank where no more defenses guard it.

use std::collections::{BTreeMap, BTreeSet};

mod transports;
use transports::{air_drops, ferry};
mod strikes;
use strikes::{hold_drones, hunt_with_drones, lead_navy, strike_air};
mod bridges;
mod cooperation;
pub(crate) mod expand;
pub(super) mod last_stand;
mod liquidation;
pub(super) mod strategy;
mod objective;
pub(crate) mod obstacles;
mod scouting;
mod superweapons;
pub(super) mod tactics;
pub(crate) use obstacles::StructureAvoidance;
use scouting::{ore_fields, scout};
pub(crate) use bridges::{blew, hut_given_up};
#[cfg(all(test, tests_sim_commander))]
use bridges::{HUT_SHUN_FRAMES, HUT_STALL_FRAMES, follow_hut_trips};
use bridges::{blow_bridges, engineers};

use super::Dice;
use super::groups::{self, EnemyGroup, Hunt};
use super::model::{
    Force, Kind, Part, Profile, Profiles, carried_hp, distance_sq, edge, isqrt, ratio, toward,
};
use super::route::{self, Dangers, Way};
use super::view::{Memory, Own, Seen, View};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::ext_modules::module_claims;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::pathfinding::zone_map::{ZONE_INVALID, ZoneId, ZoneMap};
use crate::sim::world::Simulation;

pub(crate) use crate::sim::commander_state::{
    ArmyState, AttackRecord, Drop, HutTrip, LastOrder, Leg, Mode, Repulse, Trip,
};
// Enemies destroyed this close to an attack's middle count as its
// progress, as they do for kill credit (`commander_bridge`).
use crate::sim::commander_state::{Approach, PROGRESS_CELLS};

const MOVE: u8 = 1;
const ATTACK_MOVE: u8 = 2;
const ATTACK: u8 = 3;
const CAPTURE: u8 = 4;
const ENTER: u8 = 5;
const DEPLOY: u8 = 6;
const FIRE_CELL: u8 = 7;
const DEPLOY_MCV: u8 = 8;
const UNDEPLOY_BUILDING: u8 = 9;
const PLANT_C4: u8 = 10;
pub(super) const SIEGE_IDLE: u8 = 11;

/// Frames after a retreat before the army sets out again.
const RETREAT_COOLDOWN: u32 = 450;

/// An enemy the army cannot hit makes it fall back once it would take
/// `HARM_PERCENT` of the army's health in `HARM_FRAMES` frames.
const HARM_FRAMES: i64 = 600;
const HARM_PERCENT: i64 = 50;

/// How much one attack moves [`ArmyState::doubt`], its most, and the frames
/// of waiting that take one step off.
const DOUBT_STEP: i64 = 25;
const DOUBT_MOST: i64 = 100;
const DOUBT_FRAMES: u32 = 3600;
/// The most [`ArmyState::distrust`] grows to, and how much of it waiting
/// `DOUBT_FRAMES` takes off. Under `GroupForces=yes`, distrust floors trust
/// higher (`DISTRUST_GROUP_MOST`) and wears off twice as fast so one rough
/// early wave cannot paralyze overwhelming armies for the rest of the match.
const DISTRUST_MOST: i64 = 80;
const DISTRUST_GROUP_MOST: i64 = 55;
const DISTRUST_STEP: i64 = 10;

/// The frames a place where an attack was beaten back is remembered, how
/// many such places, and how many of the enemy units there.
const REPULSE_FRAMES: u32 = 9000;
const REPULSE_MOST: usize = 4;
const REPULSE_UNITS: usize = 48;
/// Enemy units seen within this many frames count about a target
/// (`ShunArmy=`).
const SHUN_FRAMES: u32 = 1800;

/// The frames a terror drone takes to close in and latch on under the fire
/// around its victim and along its way, and how far it goes after one.
const DRONE_EXPOSURE_FRAMES: i64 = 90;
const DRONE_HUNT_CELLS: i32 = 45;
/// Defenses this close to its way fire on a drone going after a victim
/// (without `Routes=`).
const DRONE_WAY_CELLS: i32 = 5;
/// The most drones whose ways one think looks for, and how close to its
/// victim a drone leaves its way and jumps.
const DRONE_WAYS: usize = 16;
const DRONE_JUMP_CELLS: i32 = 8;
/// A unit following a way heads for the first turn farther than this.
const ROUTE_NEAR: i32 = 4;
/// An engineer takes no way that costs it this much of its health, per
/// mille, and leaves its way for the building this close to it.
const ENGINEER_LOSS: i64 = 500;
const ENGINEER_NEAR_CELLS: i32 = 8;
/// A scout takes no way that costs it this much of its health, per mille;
/// it weighs the places whose blocks it has not seen for at least
/// `SCOUT_FRESH` frames, by up to `SCOUT_STALE_MOST` frames unseen, and
/// tries the ways to the `SCOUT_TRIES` best.
const SCOUT_LOSS: i64 = 400;
const SCOUT_FRESH: u32 = 1500;
const SCOUT_STALE_MOST: u32 = 9000;
const SCOUT_TRIES: usize = 4;
/// Cells past the enemy base's farthest known building its watch places lie.
const SCOUT_BASE_MARGIN: i32 = 10;
const SCOUT_BASE_MARGIN_SAFE: i32 = 16;
/// The dearest unit that watches the map, and the fewest units the army has
/// before one does.
const WATCH_COST: i32 = 700;
const WATCH_CHEAP_COST: i32 = 300;
const WATCH_ARMY: usize = 6;
/// Gates: the most ways in it finds, how much longer than the shortest a
/// way in may be, how wide a gate shuts its way for the next search, the
/// cells past the base's farthest building a way counts as coming in, and
/// how often they are found again.
const GATES_MOST: usize = 3;
const GATE_DETOUR_PERCENT: usize = 160;
const GATE_SHUT: i32 = 14;
const GATE_MARGIN: i32 = 6;
const GATE_FRAMES: u32 = 1800;
/// An enemy this close to a gate raids the base.
const GATE_WARN: i32 = 10;
/// A gate this close to the rally point is watched by the army; the dearest
/// unit that keeps watch at one; the fewest frames between two posted.
const PICKET_SKIP: i32 = 14;
const PICKET_COST: i32 = 400;
const PICKET_FRAMES: u32 = 900;
/// A raid counts towards the guard for this many frames; the guard takes at
/// most this share of an attack, in percent.
const GUARD_FRAMES: u32 = 6000;
const GUARD_MOST_PERCENT: i64 = 33;
/// Ore cells a block needs to count as an ore field, the fewest cells apart
/// two fields lie (and a field from the base), and how often they are found
/// again.
const ORE_CELLS: u16 = 6;
const ORE_APART: i32 = 16;
const ORE_FRAMES: u32 = 3000;

/// The frames a strike stays within reach of the anti-air around its
/// target.
const STRIKE_EXPOSURE_FRAMES: i64 = 150;

/// Fresh units this close to the wave join it.
const JOIN_CELLS: i32 = 12;

/// An attack that neither breaks anything nor comes closer to its target
/// for `STALL_FRAMES` leaves that target be for `AVOID_FRAMES`.
const STALL_FRAMES: u32 = 2400;
const AVOID_FRAMES: u32 = 4500;

/// The fewest frames between two times the commander forgets what it
/// explored.
pub(crate) const EXPLORE_FRAMES: u32 = 3000;

/// A target scoring at least this percent of the best counts as about as
/// good.
const NEAR_TARGET_PERCENT: i64 = 85;
/// The leaning moves the odds an attack sets out at by up to this percent
/// of themselves, the frames an army gathers by up to `GATHER_SPREAD`, and
/// the rally point by up to `RALLY_SPREAD` cells to either side.
const TIMING_SPREAD: i64 = 6;
const GATHER_SPREAD: i64 = 300;
const RALLY_SPREAD: i32 = 4;
/// A way at least `FLANK_FROM` cells long may bend to a flank by a quarter
/// of its length, at most `FLANK_MOST` cells, where the defenses along it
/// are at most `FLANK_PERCENT` of the straight way's.
const FLANK_FROM: i32 = 30;
const FLANK_MOST: i32 = 12;
const FLANK_PERCENT: i64 = 110;

/// One kind of choice (`salt`) the leaning makes: a number in `0..n`.
fn lean_pick(lean: u32, salt: u64, n: u64) -> u64 {
    if n == 0 {
        return 0;
    }
    lean_hash(lean, salt) % n
}

/// The leaning's mix of `lean` and `key` (SplitMix64's finalizer).
fn lean_hash(lean: u32, key: u64) -> u64 {
    let mut z = (u64::from(lean) << 32) ^ key.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The leaning's shift, in percent, of the odds an attack sets out at.
fn timing_shift(lean: u32) -> i64 {
    lean_pick(lean, 1, (2 * TIMING_SPREAD + 1) as u64) as i64 - TIMING_SPREAD
}

/// `cell` moved `cells` to the right of the way from `from` to `to`
/// (left when negative).
fn sideways(cell: (u16, u16), from: (u16, u16), to: (u16, u16), cells: i32) -> (u16, u16) {
    let length = isqrt(distance_sq(from, to));
    if length == 0 || cells == 0 {
        return cell;
    }
    let dx = i32::from(to.0) - i32::from(from.0);
    let dy = i32::from(to.1) - i32::from(from.1);
    (
        (i32::from(cell.0) - dy * cells / length).clamp(0, i32::from(u16::MAX)) as u16,
        (i32::from(cell.1) + dx * cells / length).clamp(0, i32::from(u16::MAX)) as u16,
    )
}

/// Asks the commander to forget what it explored, unless it did so lately.
fn explore_again(state: &mut ArmyState, frame: u32) {
    if frame.saturating_sub(state.explore_frame) >= EXPLORE_FRAMES {
        state.explore_again = true;
    }
}

/// The orders of one think.
pub(crate) struct Orders<'a> {
    owner: InternedId,
    tick: u64,
    frame: u32,
    commander_control: bool,
    avoid: Option<StructureAvoidance<'a>>,
    pub groups: Vec<Vec<CommandEnvelope>>,
    /// Units that hold where they stand this think: deployed infantry with
    /// an enemy in reach. Other orders pass them by.
    hold: BTreeSet<u64>,
}

impl Orders<'static> {
    pub(crate) fn new(owner: InternedId, tick: u64, frame: u32) -> Self {
        Self {
            owner,
            tick,
            frame,
            commander_control: true,
            avoid: None,
            groups: Vec::new(),
            hold: BTreeSet::new(),
        }
    }
}

impl<'a> Orders<'a> {
    pub(crate) fn with_commander_control(mut self, enabled: bool) -> Self {
        self.commander_control = enabled;
        self
    }

    pub(crate) fn with_structure_avoidance<'b>(
        self,
        avoid: StructureAvoidance<'b>,
    ) -> Orders<'b> {
        Orders {
            owner: self.owner,
            tick: self.tick,
            frame: self.frame,
            commander_control: self.commander_control,
            avoid: Some(avoid),
            groups: self.groups,
            hold: self.hold,
        }
    }

    pub(crate) fn without_structure_avoidance(self) -> Orders<'static> {
        Orders {
            owner: self.owner,
            tick: self.tick,
            frame: self.frame,
            commander_control: self.commander_control,
            avoid: None,
            groups: self.groups,
            hold: self.hold,
        }
    }

    pub(crate) fn blocks_ground_cell(&self, cell: (u16, u16), infantry: bool) -> bool {
        self.avoid
            .as_ref()
            .is_some_and(|avoid| avoid.cell_blocks_ground_move(cell, infantry))
    }

    pub(crate) fn snap_rally_cell(&self, cell: (u16, u16), home_reach: Option<Reach>) -> (u16, u16) {
        self.avoid
            .as_ref()
            .map_or(cell, |avoid| avoid.snap_rally_cell(cell, home_reach))
    }

    /// The units of `units` that need the order (`kind`, `target`): it is
    /// new to them, or they stand idle away from it.
    fn needing(
        &self,
        state: &mut ArmyState,
        units: &[&Own],
        kind: u8,
        target: u64,
        destination: Option<(u16, u16)>,
    ) -> Vec<u64> {
        const PASSIVE_BREAKOUT_COOLDOWN: u32 = 30;
        let mut ids = Vec::new();
        for unit in units {
            if unit.docked || self.hold.contains(&unit.id) {
                continue;
            }
            // Deployed infantry stands where it was sent: it is not idle,
            // and near the place it is sent again it stays deployed.
            if unit.deployed && destination.is_some_and(|cell| distance_sq(cell, unit.cell) <= 25) {
                state.orders.insert(
                    unit.id,
                    LastOrder {
                        kind,
                        target,
                        frame: self.frame,
                    },
                );
                continue;
            }
            let last_order = state.orders.get(&unit.id).copied();
            // A ground unit that latched onto a neutral building/bunker via
            // `Override(Attack)` (`Can_Enter_Cell == 5`) or after an evacuated
            // garrison reverted to Neutral has `MissionType::Attack` despite
            // never being ordered to attack it. Re-issue its movement order
            // (rate-limited) so it stops shooting the passive structure.
            let stuck_on_passive = matches!(kind, MOVE | ATTACK_MOVE)
                && !unit.deployed
                && !last_order.is_some_and(|last| last.kind == ATTACK)
                && self
                    .avoid
                    .as_ref()
                    .is_some_and(|avoid| avoid.unit_attacking_passive_structure(unit.id));
            let idle = !unit.deployed
                && (matches!(
                    unit.mission,
                    None | Some(
                        MissionType::Guard
                            | MissionType::AreaGuard
                            | MissionType::Sleep
                            | MissionType::Stop
                            | MissionType::None
                    )
                ) || (self.commander_control
                    && matches!(
                        unit.mission,
                        Some(MissionType::Rescue | MissionType::Hunt)
                    )));
            let away = destination.is_none_or(|cell| distance_sq(cell, unit.cell) > 9);
            let fresh = last_order
                .is_some_and(|last| last.kind == kind && last.target == target && (!idle || !away));
            let stale = last_order.is_some_and(|last| {
                last.kind == kind
                    && last.target == target
                    && idle
                    && away
                    && self.frame.saturating_sub(last.frame) > 150
            });
            let breakout = stuck_on_passive
                && !last_order.is_some_and(|last| {
                    last.kind == kind
                        && last.target == target
                        && self.frame.saturating_sub(last.frame) < PASSIVE_BREAKOUT_COOLDOWN
                });
            if !fresh || stale || breakout {
                ids.push(unit.id);
                state.orders.insert(
                    unit.id,
                    LastOrder {
                        kind,
                        target,
                        frame: self.frame,
                    },
                );
            }
        }
        ids
    }

    fn push(&mut self, commands: Vec<Command>) {
        if commands.is_empty() {
            return;
        }
        self.groups.push(
            commands
                .into_iter()
                .map(|command| CommandEnvelope::new(self.owner, self.tick, command))
                .collect(),
        );
    }

    fn group_by_snapped_cell<'u>(
        &self,
        units: &[&'u Own],
        cell: (u16, u16),
    ) -> BTreeMap<(u16, u16), Vec<&'u Own>> {
        let mut by_dest: BTreeMap<(u16, u16), Vec<&'u Own>> = BTreeMap::new();
        let Some(avoid) = self.avoid.as_ref() else {
            if !units.is_empty() {
                by_dest.insert(cell, units.to_vec());
            }
            return by_dest;
        };
        for &unit in units {
            if let Some(dest) = avoid.snap_cell_for_unit(unit, cell) {
                by_dest.entry(dest).or_default().push(unit);
            }
        }
        by_dest
    }

    pub(crate) fn attack_move(&mut self, state: &mut ArmyState, units: &[&Own], cell: (u16, u16)) {
        for (dest, group) in self.group_by_snapped_cell(units, cell) {
            let ids = self.needing(state, &group, ATTACK_MOVE, cell_key(dest), Some(dest));
            self.push(
                ids.into_iter()
                    .map(|entity_id| Command::AttackMove {
                        entity_id,
                        target: None,
                        destination: Some(TargetKind::Cell(dest.0, dest.1)),
                    })
                    .collect(),
            );
        }
    }

    pub(crate) fn move_to(&mut self, state: &mut ArmyState, units: &[&Own], cell: (u16, u16)) {
        for (dest, group) in self.group_by_snapped_cell(units, cell) {
            let ids = self.needing(state, &group, MOVE, cell_key(dest), Some(dest));
            self.push(
                ids.into_iter()
                    .map(|entity_id| Command::Move {
                        entity_id,
                        target_rx: dest.0,
                        target_ry: dest.1,
                    })
                    .collect(),
            );
        }
    }

    pub(crate) fn attack(&mut self, state: &mut ArmyState, units: &[&Own], enemy: &Seen) {
        self.issue_attack(state, units, enemy.id);
    }

    fn issue_attack(&mut self, state: &mut ArmyState, units: &[&Own], target: u64) {
        let ids = self.needing(state, units, ATTACK, target, None);
        self.push(
            ids.into_iter()
                .map(|attacker_id| Command::Attack {
                    attacker_id,
                    target_id: target,
                })
                .collect(),
        );
    }

    /// `unit` holds where it stands this think.
    fn hold(&mut self, unit: u64) {
        self.hold.insert(unit);
    }

    /// Whether `unit` holds where it stands this think.
    pub(super) fn held(&self, unit: u64) -> bool {
        self.hold.contains(&unit)
    }

    /// Infantry `unit` deploys to fire its deployed weapon.
    fn deploy(&mut self, state: &mut ArmyState, unit: &Own) {
        state.orders.insert(
            unit.id,
            LastOrder {
                kind: DEPLOY,
                target: 0,
                frame: self.frame,
            },
        );
        self.push(vec![Command::ToggleInfantryDeploy { entity_id: unit.id }]);
    }

    /// MCV `unit` deploys into a Construction Yard (throttled per cell so an
    /// active deploy animation is not spammed every think).
    pub(crate) fn deploy_mcv(&mut self, state: &mut ArmyState, unit: &Own) {
        let key = cell_key(unit.cell);
        if state.orders.get(&unit.id).is_some_and(|last| {
            last.kind == DEPLOY_MCV
                && last.target == key
                && self.frame.saturating_sub(last.frame) < 90
        }) {
            return;
        }
        state.orders.insert(
            unit.id,
            LastOrder {
                kind: DEPLOY_MCV,
                target: key,
                frame: self.frame,
            },
        );
        self.push(vec![Command::DeployMcv { entity_id: unit.id }]);
    }

    /// Construction Yard `building` packs up into an MCV (throttled per
    /// building so an active pack-up animation is not re-issued every think).
    pub(crate) fn undeploy_building(&mut self, state: &mut ArmyState, building: &Own) {
        if state.orders.get(&building.id).is_some_and(|last| {
            last.kind == UNDEPLOY_BUILDING
                && last.target == building.id
                && self.frame.saturating_sub(last.frame) < 90
        }) {
            return;
        }
        state.orders.insert(
            building.id,
            LastOrder {
                kind: UNDEPLOY_BUILDING,
                target: building.id,
                frame: self.frame,
            },
        );
        self.push(vec![Command::UndeployBuilding {
            entity_id: building.id,
        }]);
    }

    pub(crate) fn capture(&mut self, state: &mut ArmyState, unit: &Own, target: u64) {
        let ids = self.needing(state, &[unit], CAPTURE, target, None);
        self.push(
            ids.into_iter()
                .map(|engineer_id| Command::CaptureBuilding {
                    engineer_id,
                    target_building_id: target,
                })
                .collect(),
        );
    }

    pub(crate) fn plant_c4(&mut self, state: &mut ArmyState, unit: &Own, target: u64) -> bool {
        let ids = self.needing(state, &[unit], PLANT_C4, target, None);
        self.hold(unit.id);
        let issued = !ids.is_empty();
        self.push(
            ids.into_iter()
                .map(|attacker_id| Command::PlantC4 {
                    attacker_id,
                    target_building_id: target,
                })
                .collect(),
        );
        issued
    }

    pub(crate) fn toggle_simple_deploy(&mut self, state: &mut ArmyState, unit: &Own) -> bool {
        if state.orders.get(&unit.id).is_some_and(|last| {
            last.kind == DEPLOY_MCV
                && last.target == unit.id
                && self.frame.saturating_sub(last.frame) < 90
        }) {
            self.hold(unit.id);
            return false;
        }
        state.orders.insert(
            unit.id,
            LastOrder {
                kind: DEPLOY_MCV,
                target: unit.id,
                frame: self.frame,
            },
        );
        self.hold(unit.id);
        self.push(vec![Command::DeployMcv { entity_id: unit.id }]);
        true
    }

    pub(crate) fn launch_super_weapon(&mut self, sw_type_id: InternedId, cell: (u16, u16)) {
        self.push(vec![Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx: cell.0,
            target_ry: cell.1,
        }]);
    }

    /// `units` fire on `cell`, as a player's force-fire there, and hold to
    /// it for the rest of this think.
    pub(crate) fn fire_at_cell(&mut self, state: &mut ArmyState, units: &[&Own], cell: (u16, u16)) {
        let ids = self.needing(state, units, FIRE_CELL, cell_key(cell), None);
        for unit in units {
            self.hold(unit.id);
        }
        self.push(
            ids.into_iter()
                .map(|attacker_id| Command::ForceAttackCell {
                    attacker_id,
                    target_rx: cell.0,
                    target_ry: cell.1,
                })
                .collect(),
        );
    }

    /// `units` board `transport`, as a player's click on it.
    pub(crate) fn enter(&mut self, state: &mut ArmyState, units: &[&Own], transport: u64) {
        let ids = self.needing(state, units, ENTER, transport, None);
        self.push(
            ids.into_iter()
                .map(|entity_id| {
                    Command::clicked_mission(
                        entity_id,
                        MissionType::Enter,
                        TargetKind::Entity(transport),
                    )
                })
                .collect(),
        );
    }

    pub(crate) fn unload(&mut self, transport: u64) {
        self.push(vec![Command::UnloadPassengers {
            transport_id: transport,
        }]);
    }

    pub(crate) fn rally(&mut self, producers: Vec<u64>, cell: (u16, u16)) {
        if producers.is_empty() {
            return;
        }
        let cell = self.avoid.as_ref().map_or(cell, |avoid| {
            if avoid.all_land_producers(&producers) {
                avoid.snap_rally_cell(cell, None)
            } else {
                cell
            }
        });
        self.push(vec![Command::SetRally {
            rx: cell.0,
            ry: cell.1,
            producer_ids: producers,
        }]);
    }
}

fn cell_key(cell: (u16, u16)) -> u64 {
    (1 << 40) | (u64::from(cell.0) << 16) | u64::from(cell.1)
}

/// A routine regroup or a change of scout route can wait for a recent
/// move to finish. Defense and retreat orders always take precedence.
fn keep_heading(state: &ArmyState, unit: &Own, next: (u16, u16), frame: u32) -> bool {
    let Some(last) = state.orders.get(&unit.id) else {
        return false;
    };
    if !matches!(last.kind, MOVE | ATTACK_MOVE)
        || frame.saturating_sub(last.frame) >= 210
        || !matches!(unit.mission, Some(MissionType::Move | MissionType::Attack))
    {
        return false;
    }
    let prior = ((last.target >> 16) as u16, last.target as u16);
    if distance_sq(prior, unit.cell) <= 25 {
        return false;
    }
    let delta = |(x, y): (u16, u16)| {
        (
            i64::from(x) - i64::from(unit.cell.0),
            i64::from(y) - i64::from(unit.cell.1),
        )
    };
    let (a, b) = delta(prior);
    let (c, d) = delta(next);
    a * c + b * d < 0
}

/// The middle of `units`, stragglers left out.
pub(crate) fn centroid(units: &[&Own]) -> Option<(u16, u16)> {
    let mean = |list: &[&Own]| -> Option<(u16, u16)> {
        if list.is_empty() {
            return None;
        }
        let n = list.len() as i64;
        let x: i64 = list.iter().map(|unit| i64::from(unit.cell.0)).sum();
        let y: i64 = list.iter().map(|unit| i64::from(unit.cell.1)).sum();
        Some(((x / n) as u16, (y / n) as u16))
    };
    let first = mean(units)?;
    let near: Vec<&Own> = units
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, first) <= 20 * 20)
        .collect();
    mean(&near).or(Some(first))
}

/// On a long detour a slower second group can pull the mean all the
/// way back to its side of the obstacle. Reinforce a viable column that
/// reached the waypoint. Never let a lone scout tow the whole army.
fn column_center(
    group: &[&Own],
    step: (u16, u16),
    target: (u16, u16),
    advancing: bool,
) -> Option<(u16, u16)> {
    let bulk = centroid(group)?;
    if !advancing || group.len() < 4 || distance_sq(bulk, step) <= 24 * 24 {
        return Some(bulk);
    }
    let near: Vec<_> = group
        .iter()
        .copied()
        .filter(|u| distance_sq(u.cell, step) <= 20 * 20)
        .collect();
    if near.len() >= 3
        && near.len() * 4 >= group.len()
        && let Some(front) = centroid(&near)
        && distance_sq(front, target) < distance_sq(bulk, target)
    {
        return Some(front);
    }
    Some(bulk)
}

/// Where a ground unit can go: its `MovementZone=` and the connected zone of
/// its cell, as the path finder's zone map has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reach {
    zone: MovementZone,
    component: ZoneId,
}

impl Reach {
    pub(crate) fn new(zone: MovementZone, component: ZoneId) -> Self {
        Self { zone, component }
    }

    pub(crate) fn zone(self) -> MovementZone {
        self.zone
    }

    pub(crate) fn component(self) -> ZoneId {
        self.component
    }

    /// Whether a unit of this reach stands on `cell` of `map` (its zone's),
    /// on the ground or on a bridge's deck.
    pub(crate) fn stands(self, map: &ZoneMap, x: u16, y: u16) -> bool {
        map.zone_at(x, y, MovementLayer::Ground) == self.component
            || map.zone_at(x, y, MovementLayer::Bridge) == self.component
    }
}

/// The reach of a unit of `zone` at `cell`: none for a flier, which goes
/// anywhere, or off the zone map.
pub(crate) fn reach_at(sim: &Simulation, zone: MovementZone, cell: (u16, u16)) -> Option<Reach> {
    if zone == MovementZone::Fly {
        return None;
    }
    let map = sim.zone_grid()?.map_for(zone)?;
    let component = map.zone_at(cell.0, cell.1, MovementLayer::Ground);
    (component != ZONE_INVALID).then_some(Reach { zone, component })
}

/// `unit`'s reach; a unit on a bridge reaches what the bridge's ends do.
pub(crate) fn reach_of(sim: &Simulation, profiles: &Profiles, unit: &Own) -> Option<Reach> {
    let zone = profiles.get(unit.type_id)?.zone;
    if zone == MovementZone::Fly {
        return None;
    }
    let map = sim.zone_grid()?.map_for(zone)?;
    let layers = if unit.on_bridge {
        [MovementLayer::Bridge, MovementLayer::Ground]
    } else {
        [MovementLayer::Ground, MovementLayer::Ground]
    };
    layers.into_iter().find_map(|layer| {
        let component = map.zone_at(unit.cell.0, unit.cell.1, layer);
        (component != ZONE_INVALID).then_some(Reach { zone, component })
    })
}

/// A cell within `radius` cells of `around` that `reach` gets to, nearest
/// first.
pub(crate) fn reach_cell(
    sim: &Simulation,
    reach: Reach,
    around: (u16, u16),
    radius: i32,
) -> Option<(u16, u16)> {
    let Some(map) = sim.zone_grid().and_then(|grid| grid.map_for(reach.zone)) else {
        return Some(around);
    };
    for r in 0..=radius {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let x = i32::from(around.0) + dx;
                let y = i32::from(around.1) + dy;
                if x < 0 || y < 0 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                    continue;
                }
                if map.zone_at(x as u16, y as u16, MovementLayer::Ground) == reach.component {
                    return Some((x as u16, y as u16));
                }
            }
        }
    }
    None
}

/// Whether `reach` gets within `radius` cells of `cell`.
pub(crate) fn reaches(sim: &Simulation, reach: Reach, cell: (u16, u16), radius: i32) -> bool {
    reach_cell(sim, reach, cell, radius).is_some()
}

/// A cell near `around`, within `radius`, that `zone` reaches from `from`.
pub(crate) fn reachable_near(
    sim: &Simulation,
    zone: MovementZone,
    from: (u16, u16),
    around: (u16, u16),
    radius: i32,
) -> Option<(u16, u16)> {
    match reach_at(sim, zone, from) {
        Some(reach) => reach_cell(sim, reach, around, radius),
        None if zone == MovementZone::Fly => Some(around),
        None => None,
    }
}

/// Infantry reach from a valid infantry cell near `around`.
pub(crate) fn infantry_reach_near(sim: &Simulation, around: (u16, u16)) -> Option<Reach> {
    let cell = zone_cell(sim, MovementZone::Infantry, around)?;
    reach_at(sim, MovementZone::Infantry, cell)
}

/// A cell of `zone` near `around`, for a unit of that zone to start from.
fn zone_cell(sim: &Simulation, zone: MovementZone, around: (u16, u16)) -> Option<(u16, u16)> {
    let grid = sim.zone_grid()?;
    let map = grid.map_for(zone)?;
    for r in 0..=8i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let x = i32::from(around.0) + dx;
                let y = i32::from(around.1) + dy;
                if x < 1 || y < 1 {
                    continue;
                }
                let cell = (x as u16, y as u16);
                if map.zone_at(cell.0, cell.1, MovementLayer::Ground) != ZONE_INVALID {
                    return Some(cell);
                }
            }
        }
    }
    None
}

/// Land units that reach the same places.
struct Band<'a> {
    reach: Reach,
    units: Vec<&'a Own>,
    value: i64,
    center: (u16, u16),
}

fn bands<'a>(sim: &Simulation, profiles: &Profiles, walkers: &[&'a Own]) -> Vec<Band<'a>> {
    let mut bands: Vec<Band<'a>> = Vec::new();
    for &unit in walkers {
        let Some(reach) = reach_of(sim, profiles, unit) else {
            continue;
        };
        match bands.iter_mut().find(|band| band.reach == reach) {
            Some(band) => band.units.push(unit),
            None => bands.push(Band {
                reach,
                units: vec![unit],
                value: 0,
                center: unit.cell,
            }),
        }
    }
    for band in &mut bands {
        band.value = force_of(&band.units, profiles).value;
        band.center = centroid(&band.units).unwrap_or(band.center);
    }
    bands
}

/// The units that go for `cell`: the bands that reach it and the fliers.
fn assault<'a>(
    sim: &Simulation,
    bands: &[Band<'a>],
    fliers: &[&'a Own],
    cell: (u16, u16),
) -> Vec<&'a Own> {
    let mut group: Vec<&'a Own> = Vec::new();
    for band in bands {
        if reaches(sim, band.reach, cell, 5) {
            group.extend(band.units.iter().copied());
        }
    }
    group.extend(fliers.iter().copied());
    group
}

/// Whether `unit` reaches `cell`: a flier always.
pub(super) fn unit_reaches(
    sim: &Simulation,
    profiles: &Profiles,
    unit: &Own,
    cell: (u16, u16),
    radius: i32,
) -> bool {
    if unit.kind == Kind::Air {
        return true;
    }
    reach_of(sim, profiles, unit).is_some_and(|reach| reaches(sim, reach, cell, radius))
}

/// One enemy building as a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    id: u64,
    cell: (u16, u16),
    score: i64,
    /// The worth of the enemy defenses that stop once the buildings around
    /// it are broken: the enemy then draws more power than it makes.
    unpowers: i64,
}

/// A target's note in the log when breaking it stops enemy defenses.
fn unpowering(unpowers: i64) -> String {
    if unpowers > 0 {
        format!(", to cut the power of defenses worth {}", unpowers * 2)
    } else {
        String::new()
    }
}

/// What a building is worth breaking: factories and the construction
/// yard most, defenses next, the rest by cost.
fn building_worth(sim: &Simulation, rules: &RuleSet, type_id: InternedId) -> i64 {
    let Some(object) = sim.interner().object_type(type_id, rules) else {
        return 0;
    };
    let cost = i64::from(object.cost.max(100));
    if object.construction_yard {
        cost * 4
    } else if object.factory_type().is_some() {
        cost * 3
    } else if super::model::is_refinery(rules, object) || object.is_base_defense {
        cost * 2
    } else if object.wall {
        0
    } else {
        cost
    }
}

/// The enemy force within `radius` cells of `cell`, as remembered.
fn enemy_near(
    memory: &Memory,
    profiles: &Profiles,
    cell: (u16, u16),
    radius: i32,
    units: bool,
) -> Force {
    let mut force = Force::default();
    for object in memory.objects.values() {
        if distance_sq(object.cell, cell) > radius * radius {
            continue;
        }
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        if profile.kind == Kind::Defense || (units && profile.kind.fights()) {
            force.add(object.type_id, profile, object.hp);
        } else if super::view::is_garrisoned(object, profile) {
            force.add_loaded(profiles, object.type_id, object.hp, &object.cargo);
        }
    }
    force
}

/// The enemy defenses, as remembered, within `radius` cells of the way from
/// `from` to `to`, a straight line: what an attack meets on its way in.
fn defenses_on_way(
    memory: &Memory,
    profiles: &Profiles,
    from: (u16, u16),
    to: (u16, u16),
    radius: i32,
) -> Force {
    let mut force = Force::default();
    for object in memory.objects.values() {
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        if distance_to_way_sq(object.cell, from, to) > radius * radius {
            continue;
        }
        if profile.kind == Kind::Defense {
            force.add(object.type_id, profile, object.hp);
        } else if super::view::is_garrisoned(object, profile) {
            force.add_loaded(profiles, object.type_id, object.hp, &object.cargo);
        }
    }
    force
}

/// The share of its infantry at home, in percent, that may stand in its own
/// buildings infantry fires out of (`RateGarrisons=`), and how far from the
/// base center such a building may stand, past `BaseRadius=`, in cells.
const MANNED_PERCENT: usize = 34;
const MANNED_REACH: i32 = 8;
/// Frames infantry sent into such a building has to get in; one that does
/// not goes back to the army and is not sent again.
const MAN_FRAMES: u32 = 900;

/// Assign up to a third of the infantry at home to defend nearby garrisons. Fill
/// owned bunkers first, then send one soldier to claim each visible civilian building.
/// Once a building joins the house it can receive reinforcements on the next think.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn man_bunkers(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    walkers: &[&Own],
    home_radius: i32,
    log: &mut Vec<String>,
) -> Vec<u64> {
    let reach = tuning.base_radius + MANNED_REACH;
    let own_sites = view
        .own
        .iter()
        .filter(|object| object.kind.building())
        .map(|object| (object.id, object.cell));
    let bunkers: Vec<_> = own_sites
        .chain(view.neutral_garrisons.iter().copied())
        .filter(|&(_, cell)| distance_sq(cell, view.base_center) <= reach * reach)
        .filter_map(|(id, cell)| {
            let building = sim.entities().get(id)?;
            let profile = profiles.get(building.type_ref())?;
            if !profile.occupy_fire {
                return None;
            }
            let free = if building.owner() == view.owner {
                profile
                    .occupants_most
                    .saturating_sub(building.passenger_role().occupants().count())
            } else {
                1
            };
            (free > 0).then_some((building, cell, free as usize))
        })
        .collect();
    if bunkers.is_empty() {
        return Vec::new();
    }
    let inside: usize = view
        .own
        .iter()
        .filter(|object| {
            profiles
                .get(object.type_id)
                .is_some_and(|profile| profile.occupy_fire)
        })
        .map(|object| object.cargo.len())
        .sum();
    let home: Vec<&Own> = walkers
        .iter()
        .copied()
        .filter(|unit| {
            unit.kind == Kind::Infantry
                && !unit.docked
                && Some(unit.id) != state.scout
                && distance_sq(unit.cell, view.base_center) <= home_radius * home_radius
        })
        .collect();
    // Those already on their way in, by building.
    let frame = view.frame;
    let mut coming: BTreeMap<u64, Vec<&Own>> = BTreeMap::new();
    for unit in walkers {
        if let Some(order) = state.orders.get(&unit.id)
            && order.kind == CAPTURE
            && frame.saturating_sub(order.frame) < MAN_FRAMES
            && bunkers
                .iter()
                .any(|(bunker, _, _)| bunker.stable_id() == order.target)
        {
            coming.entry(order.target).or_default().push(*unit);
        }
    }
    let on_way: usize = coming.values().map(Vec::len).sum();
    let mut room = ((home.len() + inside) * MANNED_PERCENT / 100).saturating_sub(inside + on_way);
    let mut sent: Vec<u64> = coming.values().flatten().map(|unit| unit.id).collect();
    for &(bunker, cell, free) in &bunkers {
        if room == 0 {
            break;
        }
        let bunker_id = bunker.stable_id();
        let mut open = free.saturating_sub(coming.get(&bunker_id).map_or(0, Vec::len));
        if open == 0 {
            continue;
        }
        let mut able: Vec<&Own> = home
            .iter()
            .copied()
            .filter(|unit| {
                !unit.deployed
                    && !sent.contains(&unit.id)
                    && !orders.held(unit.id)
                    && !state.orders.get(&unit.id).is_some_and(|last| {
                        last.kind == CAPTURE && frame.saturating_sub(last.frame) >= MAN_FRAMES
                    })
                    && !state.boarding.contains_key(&unit.id)
                    && !state.raiders.contains_key(&unit.id)
                    && !state.pickets.iter().any(|&(picket, _)| picket == unit.id)
                    && !state
                        .drops
                        .iter()
                        .any(|drop| drop.passengers.contains(&unit.id))
                    && !state
                        .trips
                        .iter()
                        .any(|trip| trip.passengers.contains(&unit.id))
            })
            .filter(|unit| {
                profiles
                    .part(Part::Rider(bunker.type_ref(), unit.type_id))
                    .is_some()
                    && crate::sim::commander_bridge::occupant_can_enter(
                        sim, rules, bunker_id, unit.id,
                    )
                    && reach_of(sim, profiles, unit)
                        .is_none_or(|reach| reaches(sim, reach, cell, 2))
            })
            .collect();
        able.sort_by_key(|unit| (distance_sq(unit.cell, cell), unit.id));
        let mut chosen = Vec::new();
        for unit in able {
            if open == 0 || room == 0 {
                break;
            }
            chosen.push(unit);
            open -= 1;
            room -= 1;
        }
        if chosen.is_empty() {
            continue;
        }
        log.push(format!(
            "{} infantry go into {} at {:?}",
            chosen.len(),
            sim.interner().resolve(bunker.type_ref()),
            cell
        ));
        sent.extend(chosen.iter().map(|unit| unit.id));
        // A player garrisons a building with the click that captures one.
        for unit in chosen {
            orders.capture(state, unit, bunker_id);
        }
    }
    // Those already on their way keep going.
    for (&bunker, units) in &coming {
        for unit in units {
            orders.capture(state, unit, bunker);
        }
    }
    sent
}

/// Squared distance in cells from `cell` to the line from `from` to `to`.
pub(crate) fn distance_to_way_sq(cell: (u16, u16), from: (u16, u16), to: (u16, u16)) -> i32 {
    let (px, py) = (i64::from(cell.0), i64::from(cell.1));
    let (ax, ay) = (i64::from(from.0), i64::from(from.1));
    let (bx, by) = (i64::from(to.0), i64::from(to.1));
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let (nx, ny) = if length == 0 {
        (ax, ay)
    } else {
        // The nearest point of the line, in whole cells.
        let t = ((px - ax) * dx + (py - ay) * dy).clamp(0, length);
        (ax + dx * t / length, ay + dy * t / length)
    };
    i32::try_from((px - nx) * (px - nx) + (py - ny) * (py - ny)).unwrap_or(i32::MAX)
}

/// The share of the enemy's spending it has not seen that it counts as
/// fighting strength; the rest went into buildings.
const HIDDEN_FIGHT_PERCENT: i64 = 50;
/// The frames at the start of a match within which it notes the army it
/// started with (`HiddenArmy=`).
const START_ARMY_FRAMES: u32 = 300;

/// The enemy strength the commander has not seen: it counts each enemy to
/// have spent `EnemySpendPercent=` of what it spent itself; of that, less
/// what it knows of the enemy and what it destroyed, [`HIDDEN_FIGHT_PERCENT`]
/// fights, made like the enemy units it has seen (`PriorEnemy=` before it
/// has seen any). With `HiddenArmy=` it counts units alone: each enemy
/// started with `start_army`, the army the house started with, and spent
/// `EnemySpendPercent=` of what the house spent other than on its
/// buildings; less the enemy units it knows of and destroyed.
pub(crate) fn hidden_enemy(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    enemy_units: &Force,
    start_army: i64,
) -> Force {
    let spent = sim
        .houses()
        .get(&view.owner)
        .map_or(0, |house| i64::from(house.economy().spent_credits().max(0)));
    let enemies = view.enemies.len().max(1) as i64;
    let hidden = if tuning.smart_macro {
        let known: i64 = memory
            .objects
            .values()
            .filter_map(|object| profiles.get(object.type_id))
            .map(|profile| i64::from(profile.cost))
            .sum::<i64>()
            + memory.destroyed;
        let spent_hidden = (spent * i64::from(tuning.enemy_spend_percent) / 100 - known / enemies)
            .max(0)
            * HIDDEN_FIGHT_PERCENT
            / 100;
        // Early in a match, spotting the enemy's free starting Construction
        // Yard shouldn't erase their unseen starting army and trigger a blind
        // rush into their full home force.
        let opening_floor = if view.frame < 4500
            && start_army > 0
            && enemy_units.value * 2 < start_army
            && memory.destroyed_units * 2 < start_army
        {
            ((start_army - enemy_units.value - memory.destroyed_units) / 2).max(0)
        } else {
            0
        };
        let own_army = super::production::own_force(view, profiles).value;
        let seen_base = memory.objects.values().any(|object| object.building);
        let max_hidden = if seen_base {
            (own_army * 35 / 100).min(4000)
        } else {
            own_army * i64::from(tuning.enemy_spend_percent) / 100
        };
        let cap = (max_hidden - enemy_units.value).max(0);
        spent_hidden.max(opening_floor).min(cap)
    } else if tuning.hidden_army {
        // Its own buildings bar the construction yard it may have started
        // with: what it spent on other than units.
        let buildings: i64 = view
            .own
            .iter()
            .filter(|object| object.kind.building())
            .filter_map(|object| profiles.get(object.type_id))
            .filter(|profile| {
                profile.factory != Some(crate::rules::object_type::FactoryType::BuildingType)
            })
            .map(|profile| i64::from(profile.cost))
            .sum();
        let units = (spent - buildings).max(0);
        let known: i64 = memory
            .objects
            .values()
            .filter(|object| !object.building)
            .filter_map(|object| profiles.get(object.type_id))
            .map(|profile| i64::from(profile.cost))
            .sum::<i64>()
            + memory.destroyed_units;
        (start_army + units * i64::from(tuning.enemy_spend_percent) / 100 - known / enemies).max(0)
    } else {
        let known: i64 = memory
            .objects
            .values()
            .filter_map(|object| profiles.get(object.type_id))
            .map(|profile| i64::from(profile.cost))
            .sum::<i64>()
            + memory.destroyed;
        (spent * i64::from(tuning.enemy_spend_percent) / 100 - known / enemies).max(0)
            * HIDDEN_FIGHT_PERCENT
            / 100
    };
    if hidden <= 0 {
        return Force::default();
    }
    let template = if enemy_units.value > 0 {
        enemy_units.clone()
    } else {
        let mut prior = Force::default();
        for name in &tuning.prior_enemy {
            if let Some(type_id) = sim.interner().get(name)
                && let Some(profile) = profiles.get(type_id)
            {
                prior.add(type_id, profile, profile.hp);
            }
        }
        prior
    };
    if template.value <= 0 {
        return Force::default();
    }
    template.scaled(hidden * 100 / template.value)
}

pub(super) fn force_of(units: &[&Own], profiles: &Profiles) -> Force {
    let mut force = Force::default();
    for unit in units {
        force.add_loaded(profiles, unit.type_id, unit.hp, &unit.cargo);
    }
    force
}

fn airport_bound(profiles: &Profiles, unit: &Own) -> bool {
    profiles.get(unit.type_id).is_some_and(|p| p.airport_bound)
}

/// The reach a group's way follows: a vehicle's, else any land unit's; none
/// for fliers alone.
fn group_reach(sim: &Simulation, profiles: &Profiles, units: &[&Own]) -> Option<Reach> {
    units
        .iter()
        .find(|unit| unit.kind == Kind::Vehicle)
        .or(units.iter().find(|unit| unit.kind != Kind::Air))
        .and_then(|unit| reach_of(sim, profiles, unit))
}

/// The way `units` take from `from` to `to` around the enemy defenses
/// `dangers` knows, weighed by how hard those hit the units' mix and health.
fn army_way(
    sim: &Simulation,
    profiles: &Profiles,
    dangers: &Dangers,
    units: &[&Own],
    from: (u16, u16),
    to: (u16, u16),
) -> Option<Way> {
    let force = force_of(units, profiles);
    let fire = dangers.defense_fire_at(profiles, &force);
    route::find(
        sim,
        dangers,
        &fire,
        force.hp,
        group_reach(sim, profiles, units),
        from,
        to,
        &[],
    )
}

/// The way's turns before its end: the cells an attack passes on its way.
fn turns_before_end(way: &Way) -> Vec<(u16, u16)> {
    way.turns[..way.turns.len().saturating_sub(1)].to_vec()
}

/// The enemy defenses an attack meets on `way` to `target`: those whose
/// fire reaches the way, and those within `radius` of the target.
fn defenses_met(
    memory: &Memory,
    profiles: &Profiles,
    dangers: &Dangers,
    way: &Way,
    target: (u16, u16),
    radius: i32,
) -> Force {
    let mut force = Force::default();
    let mut counted: BTreeSet<(u16, u16)> = BTreeSet::new();
    for &index in &way.passes {
        if let Some(threat) = dangers.threats.get(usize::from(index))
            && threat.defense
            && counted.insert(threat.cell)
        {
            force.add_loaded(profiles, threat.type_id, threat.hp, &threat.cargo);
        }
    }
    for object in memory.objects.values() {
        if distance_sq(object.cell, target) <= radius * radius
            && let Some(profile) = profiles.get(object.type_id)
            && (profile.kind == Kind::Defense || super::view::is_garrisoned(object, profile))
            && counted.insert(object.cell)
        {
            force.add_loaded(profiles, object.type_id, object.hp, &object.cargo);
        }
    }
    force
}

/// The commander's army decisions of one think.
/// What its units answer at home: a raid, or an enemy group on its way to
/// its buildings or miners (`ReadGroups=`).
struct Alarm<'a> {
    /// Where its units go.
    cell: (u16, u16),
    /// What its units meet: the whole group.
    force: Force,
    /// What raids: the units of the group at its buildings, miners and ways
    /// in. Only they call an attack home.
    raiders: Force,
    enemies: Vec<&'a Seen>,
    /// For a group on its way: what it heads for, its type and cell.
    approach: Option<(InternedId, (u16, u16))>,
}

/// The alarms of `ReadGroups=`: each enemy group some unit of which raids
/// (`intruders`), at its raider nearest the base, the biggest first; then
/// each group on its way to its buildings or miners, at the place to meet
/// it ([`groups::approaching`]), the biggest first.
fn group_alarms<'a>(
    view: &'a View,
    profiles: &Profiles,
    groups: &[EnemyGroup],
    intruders: &[&'a Seen],
) -> Vec<Alarm<'a>> {
    let worth = |enemies: &[&Seen]| {
        let mut force = Force::default();
        for enemy in enemies {
            if let Some(profile) = profiles.get(enemy.type_id) {
                force.add(enemy.type_id, profile, enemy.hp);
            }
        }
        force
    };
    let members = |index: usize| -> Vec<&'a Seen> {
        view.seen
            .iter()
            .filter(|enemy| groups[index].members.binary_search(&enemy.id).is_ok())
            .collect()
    };
    let nearest = |enemies: &[&Seen]| {
        enemies
            .iter()
            .min_by_key(|enemy| (distance_sq(enemy.cell, view.base_center), enemy.id))
            .map(|enemy| enemy.cell)
    };
    let mut raiding: Vec<usize> = Vec::new();
    let mut loose: Vec<&'a Seen> = Vec::new();
    for &enemy in intruders {
        match groups.iter().position(|group| {
            group.seen == view.frame && group.members.binary_search(&enemy.id).is_ok()
        }) {
            Some(index) => {
                if !raiding.contains(&index) {
                    raiding.push(index);
                }
            }
            None => loose.push(enemy),
        }
    }
    let mut raids: Vec<Alarm<'a>> = Vec::new();
    for &index in &raiding {
        let at: Vec<&Seen> = intruders
            .iter()
            .copied()
            .filter(|enemy| groups[index].members.binary_search(&enemy.id).is_ok())
            .collect();
        let enemies = members(index);
        raids.push(Alarm {
            cell: nearest(&at).unwrap_or(groups[index].cell),
            force: worth(&enemies),
            raiders: worth(&at),
            enemies,
            approach: None,
        });
    }
    if let Some(cell) = nearest(&loose) {
        raids.push(Alarm {
            cell,
            force: worth(&loose),
            raiders: worth(&loose),
            enemies: loose,
            approach: None,
        });
    }
    raids.sort_by_key(|alarm| (std::cmp::Reverse(alarm.force.value), alarm.cell));
    let mut coming: Vec<Alarm<'a>> = groups::approaching(view, groups, &raiding)
        .into_iter()
        .map(|approach| {
            let enemies = members(approach.group);
            let force = worth(&enemies);
            Alarm {
                cell: approach.meet,
                raiders: force.clone(),
                force,
                enemies,
                approach: Some(approach.asset),
            }
        })
        .collect();
    coming.sort_by_key(|alarm| (std::cmp::Reverse(alarm.force.value), alarm.cell));
    raids.extend(coming);
    raids
}

/// Logs what it reads of the enemy groups it sees.
fn note_groups(view: &View, groups: &[EnemyGroup], log: &mut Vec<String>) {
    let seen: Vec<&EnemyGroup> = groups
        .iter()
        .filter(|group| group.seen == view.frame)
        .collect();
    let Some(biggest) = seen
        .iter()
        .max_by_key(|group| (group.value, std::cmp::Reverse(group.cell)))
    else {
        return;
    };
    let closing = biggest.closing_on(view.base_center);
    let heading = if closing >= groups::CLOSING_CELLS {
        format!(", coming its way ({} cells closer)", closing)
    } else if closing <= -groups::CLOSING_CELLS {
        format!(", going away ({} cells farther)", -closing)
    } else {
        String::new()
    };
    log.push(format!(
        "reads the enemy: {} groups in sight worth {}; the biggest, {} units worth {}, at {:?}, {} cells from its base{}",
        seen.len(),
        seen.iter().map(|group| group.value).sum::<i64>(),
        biggest.members.len(),
        biggest.value,
        biggest.cell,
        isqrt(distance_sq(biggest.cell, view.base_center)),
        heading
    ));
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(crate) fn think(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    destroyed_at: &[(u16, u16)],
    dice: &mut Dice,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    // The army it started with, as each enemy is taken to have.
    if state.start_army == 0 && frame < START_ARMY_FRAMES {
        let army: Vec<&Own> = view.army().collect();
        state.start_army = force_of(&army, profiles).value;
    }
    // Doubt and distrust wear off while the army waits.
    let decay_frames = if tuning.group_forces {
        DOUBT_FRAMES / 2
    } else {
        DOUBT_FRAMES
    };
    if state.mode == Mode::Gather
        && (state.doubt > 0 || state.distrust > 0)
        && frame.saturating_sub(state.doubt_frame) >= decay_frames
    {
        state.doubt = (state.doubt - DOUBT_STEP).max(0);
        state.distrust = (state.distrust - DISTRUST_STEP).max(0);
        state.doubt_frame = frame;
    }
    state
        .orders
        .retain(|id, _| view.own.iter().any(|object| object.id == *id));
    state.avoid.retain(|&(_, until)| frame < until);
    state.stalled.retain(|id| memory.objects.contains_key(id));
    state
        .unreachable
        .retain(|id| memory.objects.contains_key(id));
    if tuning.deploy_infantry {
        deploy_infantry(sim, view, profiles, state, orders, log);
    }
    tactics::manage_siege_choppers(sim, view, profiles, tuning, state, orders, log);
    // The enemy fire its units go around (`Routes=`).
    if tuning.repulses {
        state
            .repulses
            .retain(|repulse| frame.saturating_sub(repulse.frame) < REPULSE_FRAMES);
    } else {
        state.repulses.clear();
    }
    let dangers = tuning
        .routes
        .then(|| Dangers::new(view, memory, profiles, &state.repulses));
    let dangers = dangers.as_ref();
    // The enemy groups it sees, followed from think to think.
    if tuning.read_groups || tuning.strike_away || tuning.hunt_exposed {
        state.groups = groups::track(view, profiles, &state.groups);
        if frame % 900 < tuning.think_frames.max(1) as u32 {
            note_groups(view, &state.groups, log);
        }
    } else {
        state.groups.clear();
    }
    if state.lean == 0 {
        state.lean = dice.next() | 1;
    }
    // Land units on the ground, fliers that stay with the army, aircraft
    // that strike from airfields, ships, and transports.
    let walkers: Vec<&Own> = view
        .army()
        .filter(|unit| matches!(unit.kind, Kind::Infantry | Kind::Vehicle))
        .collect();
    let mut fliers: Vec<&Own> = view
        .army()
        .filter(|unit| unit.kind == Kind::Air && !airport_bound(profiles, unit))
        .collect();
    let naval: Vec<&Own> = view
        .army()
        .filter(|unit| unit.kind == Kind::Naval)
        .collect();
    let strike: Vec<&Own> = view
        .army()
        .filter(|unit| unit.kind == Kind::Air && airport_bound(profiles, unit))
        .collect();
    let transports: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| unit.kind == Kind::Transport && !unit.in_team)
        .filter(|unit| {
            profiles.get(unit.type_id).is_some_and(|p| {
                matches!(
                    p.zone,
                    MovementZone::Amphibious
                        | MovementZone::AmphibiousCrusher
                        | MovementZone::AmphibiousDestroyer
                )
            })
        })
        .collect();
    let (enemy_units, enemy_defenses) = view.known_enemy(memory, profiles);

    // Where the enemy is: its known buildings, else the start places not yet
    // seen.
    let enemy_buildings: Vec<(u64, (u16, u16), InternedId)> = memory
        .objects
        .iter()
        .filter(|(_, object)| object.building)
        .filter(|(_, object)| {
            sim.interner()
                .object_type(object.type_id, rules)
                .is_some_and(|ty| !ty.wall && !ty.insignificant)
        })
        .map(|(&id, object)| (id, object.cell, object.type_id))
        .collect();
    let unexplored: Vec<(u16, u16)> = view
        .starts
        .iter()
        .skip(1)
        .copied()
        .filter(|&cell| !memory.start_seen(cell))
        .collect();
    let enemy_home = enemy_buildings
        .iter()
        .min_by_key(|(_, cell, _)| distance_sq(*cell, view.base_center))
        .map(|&(_, cell, _)| cell)
        .or_else(|| {
            unexplored
                .iter()
                .copied()
                .min_by_key(|&cell| distance_sq(cell, view.base_center))
        })
        .or_else(|| view.starts.get(1).copied());
    if tuning.next_gen && tuning.search_map && !tuning.turtle {
        scouting::check_perimeter(
            sim,
            view,
            profiles,
            state,
            orders,
            &fliers,
            !enemy_buildings.is_empty(),
        );
    }
    if tuning.next_gen {
        fliers.retain(|unit| !orders.held(unit.id));
    }
    let land: Vec<&Own> = walkers.iter().chain(fliers.iter()).copied().collect();
    // No enemy building known and every start place seen: the enemy is
    // where its units have not looked. Its fliers search the map for it,
    // where the land army may not get, and leave the army meanwhile.
    let searching = tuning.search_map && enemy_buildings.is_empty() && unexplored.is_empty();
    let land = match searching
        .then(|| centroid(&fliers))
        .flatten()
        .map(|from| unexplored_blocks(sim, view, memory, from))
    {
        Some(blocks) if !blocks.is_empty() => {
            let cell = blocks[0];
            if frame % 900 < tuning.think_frames.max(1) as u32 {
                log.push(format!(
                    "{} fliers search the map for the enemy towards {:?}",
                    fliers.len(),
                    cell
                ));
            }
            orders.attack_move(state, &fliers, cell);
            walkers.clone()
        }
        Some(_) => {
            explore_again(state, frame);
            land
        }
        None => land,
    };

    // The rally point lies towards the enemy, past the base's buildings, so
    // the army gathers where the base does not build; home reaches it.
    let rally_distance = enemy_home.map_or(tuning.rally_distance, |home| {
        rally_distance(view, tuning, home)
    });
    let home_radius = rally_distance + tuning.base_radius;
    // The land units at home, vehicles first, and what they reach.
    let mut at_home: Vec<&Own> = walkers
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, view.base_center) <= home_radius * home_radius)
        .collect();
    at_home.sort_by_key(|unit| (unit.kind != Kind::Vehicle, unit.id));
    // A unit that swims or hovers over the water (a Navy SEAL, a Robot Tank)
    // gets there by itself, so it does not say where the land army reaches.
    let home_reaches: Vec<Reach> = {
        let mut list: Vec<Reach> = Vec::new();
        for unit in &at_home {
            if let Some(reach) = reach_of(sim, profiles, unit)
                && !matches!(
                    reach.zone,
                    MovementZone::Amphibious
                        | MovementZone::AmphibiousCrusher
                        | MovementZone::AmphibiousDestroyer
                        | MovementZone::Water
                        | MovementZone::WaterBeach
                )
                && !list.contains(&reach)
            {
                list.push(reach);
            }
        }
        if list.is_empty()
            && let Some(reach) = zone_cell(sim, MovementZone::Normal, view.base_center)
                .and_then(|cell| reach_at(sim, MovementZone::Normal, cell))
        {
            list.push(reach);
        }
        list
    };
    let home_reach = home_reaches.first().copied();
    if frame < tuning.think_frames.max(1) as u32 {
        let reached: Vec<String> = view
            .starts
            .iter()
            .skip(1)
            .map(|&cell| {
                let land = home_reaches
                    .iter()
                    .any(|&reach| reaches(sim, reach, cell, 5));
                format!("{:?}:{}", cell, if land { "land" } else { "over water" })
            })
            .collect();
        log.push(format!("start places from home: {}", reached.join(" ")));
    }

    // Reach, looked at again every 900 frames or when the enemy base moves.
    if let Some(home) = enemy_home
        && (state.land_reach.is_none()
            || frame.saturating_sub(state.reach_frame) > 900
            || distance_sq(home, state.reach_cell) > 100)
    {
        // Where the land army cannot get at any building it knows of, it does
        // not reach the enemy: ships, fliers and transports go.
        let blocked = !enemy_buildings.is_empty()
            && enemy_buildings
                .iter()
                .all(|(id, _, _)| state.unreachable.contains(id));
        let land_reach = !blocked
            && home_reaches
                .iter()
                .take(3)
                .any(|&reach| reaches(sim, reach, home, 5));
        let yard = view
            .own
            .iter()
            .find(|object| {
                profiles
                    .get(object.type_id)
                    .is_some_and(|p| p.naval_factory)
            })
            .map(|object| object.cell);
        let naval_reach = yard
            .and_then(|yard| zone_cell(sim, MovementZone::Water, yard))
            .is_some_and(|from| reachable_near(sim, MovementZone::Water, from, home, 14).is_some());
        if state.land_reach != Some(land_reach) || state.naval_reach != Some(naval_reach) {
            log.push(format!(
                "reach enemy base {:?}: land={} water={}",
                home, land_reach, naval_reach
            ));
        }
        state.land_reach = Some(land_reach);
        state.naval_reach = Some(naval_reach);
        state.reach_frame = frame;
        state.reach_cell = home;
    }

    // The ways into the base from the enemy (`Guard=`), found again now and
    // then; the army gathers towards the shortest.
    if tuning.guard
        && let (Some(home), Some(reach)) = (enemy_home, home_reach)
        && (state.gates_frame == 0 || frame.saturating_sub(state.gates_frame) >= GATE_FRAMES)
    {
        let extent = view
            .own
            .iter()
            .filter(|object| object.kind.building())
            .filter(|object| !tuning.next_gen || near_base(view, object.cell))
            .map(|object| isqrt(distance_sq(object.cell, view.base_center)))
            .max()
            .unwrap_or(0)
            .min(40);
        let ring = (extent + GATE_MARGIN).max(tuning.base_radius);
        let local;
        let grid = match dangers {
            Some(dangers) => dangers,
            None => {
                local = Dangers::new(view, memory, profiles, &state.repulses);
                &local
            }
        };
        let gates = find_gates(sim, view, grid, reach, home, ring);
        if gates != state.gates {
            log.push(format!(
                "ways into the base from the enemy at {:?}: {:?}",
                home, gates
            ));
        }
        state.gates = gates;
        state.gates_frame = frame.max(1);
    }
    if !tuning.guard {
        state.gates.clear();
    }
    let aim = match (enemy_home, state.gates.first()) {
        (Some(home), Some(&gate)) => Some(beyond(
            view.base_center,
            gate,
            isqrt(distance_sq(view.base_center, home)),
        )),
        _ => enemy_home,
    };
    let gather_distance = aim.map_or(tuning.rally_distance, |aim| {
        self::rally_distance(view, tuning, aim)
    });
    let rally_goal = aim.map_or(view.base_center, |home| {
        let shift = lean_pick(state.lean, 3, (2 * RALLY_SPREAD + 1) as u64) as i32 - RALLY_SPREAD;
        sideways(
            toward(view.base_center, home, gather_distance),
            view.base_center,
            home,
            shift,
        )
    });
    let rally = home_reach
        .and_then(|reach| reach_cell(sim, reach, rally_goal, 6))
        .unwrap_or(rally_goal);
    let rally = orders.snap_rally_cell(rally, home_reach);
    if distance_sq(rally, state.rally) > 16 || orders.blocks_ground_cell(state.rally, true) {
        state.rally = rally;
    }
    let producers: Vec<u64> = view
        .own
        .iter()
        .filter(|object| {
            profiles.get(object.type_id).is_some_and(|p| {
                matches!(
                    p.factory,
                    Some(
                        crate::rules::object_type::FactoryType::InfantryType
                            | crate::rules::object_type::FactoryType::UnitType
                    )
                ) && !p.naval_factory
            })
        })
        .map(|object| object.id)
        .collect();
    if !module_claims(
        sim.houses(),
        sim.ext_modules(),
        view.owner,
        vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
    ) && (state.factories_rally != state.rally
        || frame % 900 < tuning.think_frames.max(1) as u32)
    {
        state.factories_rally = state.rally;
        orders.rally(producers, state.rally);
    }

    // A bridge with the enemy on its deck falls under its fire
    // (`BlowBridges=`).
    if tuning.blow_bridges {
        blow_bridges(
            sim, view, profiles, state, orders, dangers, home_reach, enemy_home, &land, log,
        );
    } else {
        state.blowing = None;
    }

    // Nearby garrisons get infantry from home (`RateGarrisons=`).
    let manning = if tuning.rate_garrisons
        && !module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
        ) {
        man_bunkers(
            sim,
            rules,
            view,
            profiles,
            tuning,
            state,
            orders,
            &walkers,
            home_radius,
            log,
        )
    } else {
        Vec::new()
    };
    let walkers: Vec<&Own> = walkers
        .into_iter()
        .filter(|unit| !manning.contains(&unit.id))
        .collect();
    let land: Vec<&Own> = land
        .into_iter()
        .filter(|unit| !manning.contains(&unit.id))
        .collect();

    // Pickets keep watch at the ways in the army does not watch; they leave
    // the army meanwhile.
    let pickets = if tuning.guard {
        post_pickets(sim, view, profiles, tuning, state, orders, &land, home_radius, log)
    } else {
        state.pickets.clear();
        Vec::new()
    };
    let walkers: Vec<&Own> = walkers
        .into_iter()
        .filter(|unit| !pickets.contains(&unit.id))
        .collect();
    let land: Vec<&Own> = land
        .into_iter()
        .filter(|unit| !pickets.contains(&unit.id))
        .collect();

    state
        .guard
        .retain(|id| land.iter().any(|unit| unit.id == *id));

    // Raids on the base: enemies near its buildings or harvesters, or at a
    // way in.
    let own_buildings: Vec<&Own> = view
        .own
        .iter()
        .filter(|object| object.kind.building())
        .filter(|object| {
            !tuning.next_gen
                || near_base(view, object.cell)
                || profiles
                    .get(object.type_id)
                    .is_some_and(|p| p.refinery || p.factory.is_some())
        })
        .collect();
    let harvesters: Vec<&Own> = view
        .own
        .iter()
        .filter(|object| object.kind == Kind::Harvester)
        .collect();
    let radius = tuning.base_radius;
    // An aircraft that reloads at an airfield strikes and flies home before
    // anyone sent after it arrives: it raids nothing the army can answer.
    let intruders: Vec<&Seen> = view
        .seen
        .iter()
        .filter(|enemy| enemy.kind.fights())
        .filter(|enemy| !profiles.get(enemy.type_id).is_some_and(|p| p.airport_bound))
        .filter(|enemy| {
            own_buildings
                .iter()
                .any(|own| distance_sq(own.cell, enemy.cell) <= radius * radius)
                || harvesters
                    .iter()
                    .any(|own| distance_sq(own.cell, enemy.cell) <= 36)
                || state
                    .gates
                    .iter()
                    .any(|&gate| distance_sq(gate, enemy.cell) <= GATE_WARN * GATE_WARN)
        })
        .collect();
    let mut threat = Force::default();
    for enemy in &intruders {
        if let Some(profile) = profiles.get(enemy.type_id) {
            threat.add(enemy.type_id, profile, enemy.hp);
        }
    }
    let threat_cell = intruders
        .iter()
        .min_by_key(|enemy| distance_sq(enemy.cell, view.base_center))
        .map(|enemy| enemy.cell);
    // The biggest raid lately, for the guard an attack leaves home.
    if threat.value > 0
        && (frame.saturating_sub(state.raid_frame) > GUARD_FRAMES || threat.value >= state.raid)
    {
        state.raid = threat.value;
        state.raid_frame = frame;
    }
    let army_force = force_of(&land, profiles);

    // What its units answer: the raid; with `ReadGroups=`, each enemy group
    // raiding apart, and each group on its way to its buildings or miners.
    let alarms: Vec<Alarm<'_>> = if tuning.read_groups {
        group_alarms(view, profiles, &state.groups, &intruders)
    } else {
        threat_cell
            .map(|cell| Alarm {
                cell,
                force: threat.clone(),
                raiders: threat.clone(),
                enemies: intruders.clone(),
                approach: None,
            })
            .into_iter()
            .collect()
    };

    // Defenders: the army while it is home; while it is away, the units
    // still home, and the whole army back if a raid is too big.
    let mut defenders: Vec<&Own> = Vec::new();
    // A raid the units at home cannot hold and worth a third of the army:
    // no attack sets out while it lasts.
    let mut raided = false;
    // Whether the active advance was called home to defend our own base (not
    // repulsed in combat), so `TrustOdds=` does not penalize it.
    let mut recalled_for_raid = false;
    // A group worth a third of the army on its way in: no attack sets out
    // either.
    let mut threatened = false;
    if tuning.next_gen && state.mode == Mode::Gather {
        // Meet an approaching column before committing elsewhere. Large
        // garrisons and stationary enemies across the map don't count.
        threatened = state.groups.iter().any(|g| {
            g.seen == frame
                && g.value >= 1800
                && g.value * 3 >= army_force.value
                && distance_sq(g.cell, view.base_center) <= 42 * 42
                && g.closing_on(view.base_center) >= 3
        });
    }
    if !alarms.is_empty() {
        // The combat ratio only compares units able to engage each
        // other. With nobody defending, both sides of that comparison
        // are empty. The base still needs a first responder.
        let coverage = |sent: &Force, threat: &Force| {
            if tuning.next_gen
                && !threat.is_empty()
                && (sent.is_empty() || sent.rate_vs(threat, profiles) == 0)
            {
                0
            } else {
                ratio(sent, threat, profiles)
            }
        };
        let home: Vec<&Own> = land
            .iter()
            .copied()
            // Don't count departing units in the guard, or strip a wave
            // one unit at a time. A serious raid can still recall it.
            .filter(|unit| !tuning.next_gen || !out_with_attack(state, unit.id))
            .filter(|unit| distance_sq(unit.cell, view.base_center) <= home_radius * home_radius)
            .collect();
        let home_value = force_of(&home, profiles);
        for alarm in &alarms {
            let cell = alarm.cell;
            let mut static_defense = Force::default();
            for object in &own_buildings {
                if let Some(profile) = profiles.get(object.type_id)
                    && (object.kind == Kind::Defense
                        || (profile.occupy_fire && !object.cargo.is_empty()))
                {
                    let reach_sq = if tuning.group_forces {
                        let cargo_range = object
                            .cargo
                            .iter()
                            .filter_map(|&id| profiles.get(id))
                            .map(|p| p.range)
                            .max()
                            .unwrap_or(0);
                        let reach = profile.range.max(cargo_range) + 1;
                        reach * reach
                    } else {
                        100
                    };
                    if distance_sq(object.cell, cell) <= reach_sq {
                        static_defense.add_loaded(profiles, object.type_id, object.hp, &object.cargo);
                    }
                }
            }
            let mut home_force = home_value.clone();
            home_force.merge(&static_defense);
            if alarm.approach.is_none() {
                // The raiders alone weigh whether the attack comes home: a
                // group passing a far miner with one unit is no raid on the
                // base by all of it.
                let hold = coverage(&home_force, &alarm.raiders);
                let big = hold < i64::from(tuning.defend_percent)
                    && alarm.raiders.value * 3 >= army_force.value;
                if state.mode == Mode::Advance && big {
                    log.push(format!(
                        "base raided at {:?}: raid {} vs home {} (ratio {}%), army called home",
                        cell, alarm.raiders.value, home_force.value, hold
                    ));
                    set_mode(state, Mode::Retreat, frame);
                    state.retreat_frame = frame;
                    recalled_for_raid = true;
                }
                raided |= big;
            } else if alarm.force.value * 3 >= army_force.value {
                threatened = true;
            }
            let mut pool: Vec<&Own> = if state.mode == Mode::Advance {
                home.clone()
            } else {
                land.clone()
            };
            // Only those that reach it and hit what comes, nearest first,
            // until they outweigh it by DefendPercent with the defenses
            // there.
            pool.retain(|unit| {
                !defenders.iter().any(|defender| defender.id == unit.id)
                    && fighting_profile(profiles, unit).is_some_and(|p| {
                        alarm.enemies.iter().any(|enemy| {
                            profiles
                                .get(enemy.type_id)
                                .is_some_and(|their| p.rate_vs(their) > 0)
                        })
                    })
                    && unit_reaches(sim, profiles, unit, cell, 4)
            });
            pool.sort_by_key(|unit| {
                let already_sent = tuning.next_gen
                    && state.orders.get(&unit.id).is_some_and(|order| {
                        order.kind == ATTACK_MOVE
                            && frame.saturating_sub(order.frame) < 300
                            && distance_sq(((order.target >> 16) as u16, order.target as u16), cell)
                                <= 64
                    });
                (!already_sent, distance_sq(unit.cell, cell), unit.id)
            });
            let mut sent = static_defense.clone();
            let mut chosen: Vec<&Own> = Vec::new();
            for &unit in &pool {
                if coverage(&sent, &alarm.force) >= i64::from(tuning.defend_percent) {
                    break;
                }
                sent.add_loaded(profiles, unit.type_id, unit.hp, &unit.cargo);
                chosen.push(unit);
            }
            if tuning.group_forces
                && chosen.len() == 1
                && (alarm.approach.is_some() || alarm.enemies.len() > 1)
                && let Some(&extra) = pool.get(1)
            {
                sent.add_loaded(profiles, extra.type_id, extra.hp, &extra.cargo);
                chosen.push(extra);
            }
            let noted = frame % 300 < tuning.think_frames.max(1) as u32;
            if let Some((asset, at)) = alarm.approach {
                // A group on its way is met only where its units beat it,
                // out of the reach of the enemy defenses; else they wait for
                // it at home.
                let odds = coverage(&sent, &alarm.force);
                let covered = dangers.is_some_and(|dangers| dangers.defended(cell));
                let solo_intercept = tuning.group_forces && chosen.len() == 1;
                if odds < i64::from(tuning.defend_percent) || covered || solo_intercept {
                    if noted {
                        log.push(format!(
                            "enemy group of {} worth {} heads for its {} at {:?}: not met on its way ({}), its units wait for it",
                            alarm.enemies.len(),
                            alarm.force.value,
                            sim.interner().resolve(asset),
                            at,
                            if covered {
                                "the place to meet it is under the enemy defenses' fire".to_owned()
                            } else {
                                format!("too strong, odds {}%", odds)
                            }
                        ));
                    }
                    continue;
                }
                if noted && !chosen.is_empty() {
                    log.push(format!(
                        "enemy group of {} worth {} heads for its {} at {:?}: {} units worth {} meet it at {:?} (odds {}%)",
                        alarm.enemies.len(),
                        alarm.force.value,
                        sim.interner().resolve(asset),
                        at,
                        chosen.len(),
                        sent.value - static_defense.value,
                        cell,
                        odds
                    ));
                }
            } else if !chosen.is_empty() && frame.saturating_sub(state.mode_frame) % 300 < 30 {
                log.push(format!(
                    "defending base at {:?} with {} units against {} raiders worth {}",
                    cell,
                    chosen.len(),
                    alarm.enemies.len(),
                    alarm.force.value
                ));
            }
            if tuning.next_gen && alarm.approach.is_none() {
                objective::engage(profiles, state, orders, &chosen, &view.seen);
            }
            orders.attack_move(state, &chosen, cell);
            defenders.extend(chosen);
        }
    }

    if tuning.next_gen && !tuning.turtle && state.mode == Mode::Gather && alarms.is_empty() {
        defenders.extend(cooperation::reinforce(
            sim, view, profiles, state, orders, &walkers, log,
        ));
    }

    // Terror drones go after enemy vehicles.
    let drones: Vec<&Own> = walkers
        .iter()
        .copied()
        .filter(|unit| profiles.get(unit.type_id).is_some_and(|p| p.parasite))
        .filter(|unit| !defenders.iter().any(|defender| defender.id == unit.id))
        .filter(|unit| Some(unit.id) != state.scout)
        .collect();
    let hunting = hunt_with_drones(
        sim, view, memory, profiles, tuning, dangers, state, orders, &drones, log,
    );
    defenders.extend(
        drones
            .iter()
            .copied()
            .filter(|drone| hunting.contains(&drone.id)),
    );

    // Transports carry land units over the water.
    let free: Vec<&Own> = walkers
        .iter()
        .copied()
        .filter(|unit| !defenders.iter().any(|defender| defender.id == unit.id))
        .filter(|unit| Some(unit.id) != state.scout)
        .collect();
    // Its fast vehicles hunt the enemy caught far from its army and
    // defenses (`HuntExposed=`); they leave the army meanwhile. Under
    // `MultiTactics=yes`, `manage_flank_wing` owns `state.hunt` during
    // `Mode::Advance` and `Mode::Retreat`; drop any hunt started before the
    // latest transition into `Mode::Gather` or `Mode::Advance` so neither
    // phase inherits the other's detachment.
    if tuning.multi_tactics
        && state
            .hunt
            .as_ref()
            .is_some_and(|h| h.frame < state.mode_frame)
        && matches!(state.mode, Mode::Gather | Mode::Advance)
    {
        state.hunt = None;
    }
    let hunting = if tuning.hunt_exposed
        && !tuning.turtle
        && !(tuning.multi_tactics && state.mode != Mode::Gather)
    {
        groups::hunt(
            sim,
            view,
            memory,
            profiles,
            tuning,
            dangers,
            state,
            orders,
            &free,
            home_radius,
            alarms.is_empty(),
            log,
        )
    } else if !tuning.multi_tactics || tuning.turtle || state.mode == Mode::Gather {
        state.hunt = None;
        Vec::new()
    } else {
        Vec::new()
    };
    let free: Vec<&Own> = free
        .into_iter()
        .filter(|unit| !hunting.contains(&unit.id))
        .collect();
    // A turtle (`Turtle=`) keeps every unit home.
    let boarding = if tuning.turtle {
        Vec::new()
    } else {
        ferry(
            sim,
            rules,
            view,
            memory,
            profiles,
            tuning,
            state,
            orders,
            &free,
            &transports,
            &enemy_buildings,
            &unexplored,
            &home_reaches,
            log,
        )
    };
    let free: Vec<&Own> = free
        .into_iter()
        .filter(|unit| !boarding.contains(&unit.id))
        .collect();
    // Flying transports drop combat infantry behind enemy lines in coordinated
    // teams of up to 3 Nighthawks.
    let barracks = super::production::Factories::of(view, profiles, rules, sim).barracks > 0;
    let lifts: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| unit.kind == Kind::Transport && !unit.in_team)
        .filter(|unit| profiles.get(unit.type_id).is_some_and(|p| p.flies))
        .collect();
    let dropping = if tuning.turtle {
        Vec::new()
    } else {
        air_drops(
            sim,
            rules,
            view,
            memory,
            profiles,
            tuning,
            dangers,
            state,
            orders,
            &free,
            &lifts,
            &enemy_buildings,
            searching && fliers.is_empty(),
            barracks,
            raided,
            army_force.value,
            log,
        )
    };
    // Infantry boards the carriers it fires from.
    let free: Vec<&Own> = free
        .into_iter()
        .filter(|unit| !dropping.contains(&unit.id))
        .collect();
    let crewing = fill_carriers(
        sim,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        &free,
        &army_force,
        barracks,
        log,
    );
    let main: Vec<&Own> = land
        .iter()
        .copied()
        .filter(|unit| !defenders.iter().any(|defender| defender.id == unit.id))
        .filter(|unit| tuning.cheap_scout || Some(unit.id) != state.scout)
        .filter(|unit| !boarding.contains(&unit.id))
        .filter(|unit| !dropping.contains(&unit.id))
        .filter(|unit| !crewing.contains(&unit.id))
        .filter(|unit| !hunting.contains(&unit.id))
        .collect();
    // Repairers keep with the vehicles and mend them.
    let repairers = repair_vehicles(sim, view, profiles, state, orders, &free, &main, log);
    let main: Vec<&Own> = main
        .into_iter()
        .filter(|unit| !repairers.contains(&unit.id))
        .collect();
    // Terror drones that hunt nothing keep behind the army (`HoldDrones=`).
    let (held, mut main): (Vec<&Own>, Vec<&Own>) = main.into_iter().partition(|unit| {
        tuning.hold_drones
            && profiles
                .get(unit.type_id)
                .is_some_and(|p| p.parasite && !p.naval)
    });
    hold_drones(memory, profiles, state, orders, &held, &main);

    if tuning.cheap_scout {
        // Pick and direct the scout from free units, then remove it from the
        // main army on the same tick.
        scout(
            sim,
            view,
            memory,
            profiles,
            tuning,
            state,
            orders,
            &main,
            &enemy_buildings,
            &unexplored,
            enemy_home,
            dangers,
            log,
        );
        main.retain(|unit| Some(unit.id) != state.scout);
        // Units called away leave the attack.
        state
            .wave
            .retain(|id| main.iter().any(|unit| unit.id == *id));
        state
            .relief
            .retain(|id| main.iter().any(|unit| unit.id == *id));
    } else {
        // Units called away leave the attack.
        state
            .wave
            .retain(|id| main.iter().any(|unit| unit.id == *id));
        state
            .relief
            .retain(|id| main.iter().any(|unit| unit.id == *id));

        // Scouting while no enemy building is known.
        scout(
            sim,
            view,
            memory,
            profiles,
            tuning,
            state,
            orders,
            &land,
            &enemy_buildings,
            &unexplored,
            enemy_home,
            dangers,
            log,
        );
    }

    // MCV deployment, coastal Naval Yard relocation, and remote ore expansion.
    expand::manage_mcv(
        sim,
        view,
        memory,
        profiles,
        rules,
        tuning,
        dangers,
        state,
        orders,
        enemy_home,
        raided,
        alarms.is_empty(),
        log,
    );

    // Multi-tactic coordination: superweapons (Iron Curtain / Chronosphere),
    // Floating Disc power drains, two-prong flank wings, Spies, and C4 ops.
    let chrono_taken = superweapons::manage_superweapons(
        sim,
        rules,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        &main,
        &enemy_buildings,
        log,
    );
    if !chrono_taken.is_empty() {
        main.retain(|unit| !chrono_taken.contains(&unit.id));
        state.wave.retain(|id| !chrono_taken.contains(id));
        state.relief.retain(|id| !chrono_taken.contains(id));
    }
    let drain_taken = tactics::manage_drain_fliers(
        sim,
        view,
        memory,
        profiles,
        tuning,
        dangers,
        state,
        orders,
        &main,
        &enemy_buildings,
        raided,
        log,
    );
    if !drain_taken.is_empty() {
        main.retain(|unit| !drain_taken.contains(&unit.id));
        state.wave.retain(|id| !drain_taken.contains(id));
        state.relief.retain(|id| !drain_taken.contains(id));
    }
    let flank_taken = tactics::manage_flank_wing(
        sim,
        rules,
        view,
        memory,
        profiles,
        tuning,
        dangers,
        state,
        orders,
        &main,
        &enemy_buildings,
        log,
    );
    if !flank_taken.is_empty() {
        main.retain(|unit| !flank_taken.contains(&unit.id));
        state.wave.retain(|id| !flank_taken.contains(id));
        state.relief.retain(|id| !flank_taken.contains(id));
    }
    tactics::manage_spies(
        sim,
        rules,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        &enemy_buildings,
        log,
    );
    tactics::manage_c4(sim, rules, view, profiles, tuning, state, orders, &main, log);

    // The land army.
    let main_walkers: Vec<&Own> = main
        .iter()
        .copied()
        .filter(|unit| unit.kind != Kind::Air)
        .collect();
    let main_fliers: Vec<&Own> = main
        .iter()
        .copied()
        .filter(|unit| unit.kind == Kind::Air)
        .collect();
    let bands = bands(sim, profiles, &main_walkers);
    let start_army = state.start_army;
    match state.mode {
        Mode::Gather => gather(
            sim,
            rules,
            view,
            memory,
            profiles,
            tuning,
            state,
            orders,
            &main,
            &bands,
            &main_fliers,
            &enemy_buildings,
            &enemy_units,
            &enemy_defenses,
            &hidden_enemy(
                sim,
                view,
                memory,
                profiles,
                tuning,
                &enemy_units,
                start_army,
            ),
            &unexplored,
            raided || threatened,
            dangers,
            log,
        ),
        Mode::Advance => advance(
            sim,
            rules,
            view,
            memory,
            profiles,
            tuning,
            state,
            orders,
            &main,
            &bands,
            &main_fliers,
            &enemy_buildings,
            destroyed_at,
            dangers,
            log,
        ),
        Mode::Retreat => {
            let (back, away) = split_by_rally(sim, profiles, state, &main);
            orders.move_to(state, &back, state.rally);
            hold_elsewhere(sim, profiles, state, orders, &away, tuning);
            let center = centroid(&back);
            let home = center.is_none_or(|cell| {
                distance_sq(cell, state.rally) <= 4 * tuning.rally_radius * tuning.rally_radius
            });
            if home || frame.saturating_sub(state.mode_frame) > 900 {
                set_mode(state, Mode::Gather, frame);
            }
        }
    }

    // An attack that ended: what it cost and what it broke.
    if state.mode != Mode::Advance
        && let Some(record) = state.attack.take()
    {
        let left: Vec<&Own> = view
            .own
            .iter()
            .filter(|unit| record.units.contains(&unit.id))
            .collect();
        let lost = (record.value - force_of(&left, profiles).value).max(0);
        let destroyed = memory.destroyed - record.destroyed;
        // What the fight cost against what it broke tells how far to trust
        // the odds next time. A wave recalled home to answer a base raid was
        // not beaten by the target's defenses, so leave trust/doubt intact.
        let distrust_most = if tuning.group_forces {
            DISTRUST_GROUP_MOST
        } else {
            DISTRUST_MOST
        };
        let trusted = if recalled_for_raid && tuning.group_forces {
            format!(
                "; recalled for defense, keeps trust {}%",
                100 - state.distrust
            )
        } else if tuning.trust_odds {
            let trust = trust_after(100 - state.distrust, &record, lost, destroyed);
            state.distrust = (100 - trust).clamp(0, distrust_most);
            format!("; it trusts its odds {}%", 100 - state.distrust)
        } else {
            if lost > destroyed && lost * 100 > record.value * 40 {
                state.doubt = (state.doubt + DOUBT_STEP).min(DOUBT_MOST);
            } else if destroyed >= lost * 2 && destroyed > 0 {
                state.doubt = (state.doubt - DOUBT_STEP).max(0);
            }
            String::new()
        };
        state.doubt_frame = frame;
        log.push(format!(
            "attack over after {} frames: lost {} of {} ({}%), destroyed enemy worth {} of {} weighed (odds were {}%); next attack needs {}%{}",
            frame.saturating_sub(record.frame),
            lost,
            record.value,
            lost * 100 / record.value.max(1),
            destroyed,
            record.defense,
            record.odds,
            i64::from(tuning.attack_percent) * (100 + state.doubt) / 100,
            trusted
        ));
    }

    if !tuning.turtle {
        strike_air(
            sim, rules, view, memory, profiles, tuning, state, orders, &strike, &intruders, log,
        );
        lead_navy(
            sim,
            rules,
            view,
            memory,
            profiles,
            tuning,
            state,
            orders,
            &naval,
            &enemy_buildings,
            &unexplored,
            log,
        );
    }
    engineers(
        sim, rules, profiles, view, tuning, state, orders, dangers, home_reach, log,
    );
}

/// Cells the rally point keeps beyond the base's front.
const RALLY_MARGIN: i32 = 6;

/// A distant oil derrick or occupied house must not drag the rally
/// point and the home guard halfway across the map.
fn near_base(view: &View, cell: (u16, u16)) -> bool {
    distance_sq(view.base_center, cell) <= 16 * 16
}

/// How far from the base center towards `home` the army rallies: at least
/// `RallyDistance=`, past the building farthest towards the enemy, and at
/// most half of the way.
fn rally_distance(view: &View, tuning: &BrainTuning, home: (u16, u16)) -> i32 {
    let center = view.base_center;
    let dx = i64::from(home.0) - i64::from(center.0);
    let dy = i64::from(home.1) - i64::from(center.1);
    let far = i64::from(isqrt(distance_sq(center, home)));
    if far == 0 {
        return tuning.rally_distance;
    }
    let front = view
        .own
        .iter()
        .filter(|object| object.kind.building())
        .filter(|object| !tuning.next_gen || near_base(view, object.cell))
        .map(|object| {
            ((i64::from(object.cell.0) - i64::from(center.0)) * dx
                + (i64::from(object.cell.1) - i64::from(center.1)) * dy)
                / far
        })
        .max()
        .unwrap_or(0);
    let wanted = i64::from(tuning.rally_distance).max(front + i64::from(RALLY_MARGIN));
    i32::try_from(wanted.min(far / 2).max(1)).unwrap_or(tuning.rally_distance)
}

/// Remembers that an attack was beaten back at `cell` by the enemy units
/// `enemy` (`Repulses=`): the next attacks shun the place.
fn remember_repulse(
    sim: &Simulation,
    state: &mut ArmyState,
    cell: (u16, u16),
    frame: u32,
    enemy: Vec<(InternedId, i32)>,
    log: &mut Vec<String>,
) {
    if enemy.is_empty() {
        return;
    }
    let mut kinds: BTreeMap<InternedId, usize> = BTreeMap::new();
    for &(type_id, _) in &enemy {
        *kinds.entry(type_id).or_default() += 1;
    }
    let mut mix: Vec<(usize, InternedId)> = kinds
        .into_iter()
        .map(|(type_id, count)| (count, type_id))
        .collect();
    mix.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    log.push(format!(
        "beaten back at {:?} by {}: the next attacks shun it",
        cell,
        mix.iter()
            .take(4)
            .map(|&(count, type_id)| format!("{}x{}", count, sim.interner().resolve(type_id)))
            .collect::<Vec<_>>()
            .join(",")
    ));
    state.repulses.push(Repulse { cell, frame, enemy });
    if state.repulses.len() > REPULSE_MOST {
        state.repulses.remove(0);
    }
}

/// An attack that lost less than this share of itself, in percent, and
/// broke nothing was a skirmish: it tells nothing of the odds.
const SKIRMISH_PERCENT: i64 = 20;

/// The trust in its odds, in percent, after an attack that lost `lost` and
/// broke `destroyed` (`TrustOdds=`): moved by the root of what it broke per
/// what it lost, by at most half down and a quarter up, and at most 100. An
/// even trade leaves it be: an attack that bleeds the enemy as much as
/// itself still pays.
pub(crate) fn trust_after(trust: i64, record: &AttackRecord, lost: i64, destroyed: i64) -> i64 {
    let trust = trust.clamp(0, 100);
    if lost * 100 < record.value * SKIRMISH_PERCENT && destroyed <= 0 {
        return trust;
    }
    let factor = if lost <= 0 {
        1250
    } else {
        let per_mille =
            (i128::from(destroyed.max(0)) * 1_000_000 / i128::from(lost)).min(4_000_000);
        i64::try_from(per_mille.isqrt())
            .unwrap_or(1250)
            .clamp(500, 1250)
    };
    (trust * factor / 1000).min(100)
}

fn set_mode(state: &mut ArmyState, mode: Mode, frame: u32) {
    state.mode = mode;
    state.mode_frame = frame;
    if mode != Mode::Advance {
        state.wave.clear();
        state.relief.clear();
        state.via = None;
        state.route.clear();
        state.guard.clear();
    }
}

/// An attack sets out with `units`.
fn launch(state: &mut ArmyState, memory: &Memory, units: &[&Own], frame: u32) {
    // The next attack leans its own way.
    state.lean = 0;
    state.wave = units.iter().map(|unit| unit.id).collect();
    state.relief.clear();
    state.progress_frame = frame;
    state.progress_destroyed = memory.destroyed;
    state.progress_distance = i32::MAX;
    set_mode(state, Mode::Advance, frame);
}

/// `units` split into those that reach the rally point and the rest.
fn split_by_rally<'a>(
    sim: &Simulation,
    profiles: &Profiles,
    state: &ArmyState,
    units: &[&'a Own],
) -> (Vec<&'a Own>, Vec<&'a Own>) {
    units
        .iter()
        .copied()
        .partition(|unit| unit_reaches(sim, profiles, unit, state.rally, 4))
}

/// Land units that cannot reach the rally point wait at the landing place
/// when they reach it, else where they stand.
fn hold_elsewhere(
    sim: &Simulation,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&Own],
    tuning: &BrainTuning,
) {
    let Some(landing) = state.landing else {
        return;
    };
    let away: Vec<&Own> = units
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, landing) > tuning.rally_radius * tuning.rally_radius)
        .filter(|unit| unit_reaches(sim, profiles, unit, landing, 4))
        .collect();
    orders.attack_move(state, &away, landing);
}

/// A sweep into unknown territory is optional. Give recent enemy
/// activity at home time to subside and leave the guard in place even
/// when only one possible enemy start remains.
fn sweep_reserve(state: &ArmyState, frame: u32) -> i64 {
    if state.raid_frame == 0 {
        return 0;
    }
    let remaining = 1800u32.saturating_sub(frame.saturating_sub(state.raid_frame));
    let raid = state.raid.clamp(0, 6000);
    3000 * raid * i64::from(remaining) / ((raid + 1000) * 1800)
}

/// In a quiet base a direct movement order brings the reserve to its
/// post without an attack-move patrol chasing passing scouts. Keep the
/// fighting order for a real alarm, an exposed route or a distant group.
fn collect_reserve(
    view: &View,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&Own],
    post: (u16, u16),
    quiet: bool,
) {
    if units.is_empty() {
        return;
    }
    if !quiet
        || view.seen.iter().any(|e| {
            (e.kind.fights() || e.kind == Kind::Defense || !e.cargo.is_empty())
                && (distance_sq(e.cell, post) <= 24 * 24
                    || (distance_sq(e.cell, post) <= 36 * 36
                        && units.iter().any(|u| distance_sq(e.cell, u.cell) <= 12 * 12)))
        })
    {
        orders.attack_move(state, units, post);
        return;
    }
    let (local, far): (Vec<_>, Vec<_>) = units
        .iter()
        .copied()
        .filter(|u| {
            !state.orders.get(&u.id).is_some_and(|last| {
                last.kind == MOVE
                    && last.target == cell_key(post)
                    && view.frame.saturating_sub(last.frame) < 150
            })
        })
        .partition(|u| distance_sq(u.cell, post) <= 24 * 24);
    orders.move_to(state, &local, post);
    orders.attack_move(state, &far, post);
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn gather(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &[&Own],
    bands: &[Band<'_>],
    fliers: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    enemy_units: &Force,
    enemy_defenses: &Force,
    hidden: &Force,
    unexplored: &[(u16, u16)],
    raided: bool,
    dangers: Option<&Dangers>,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    let (home, elsewhere) = split_by_rally(sim, profiles, state, main);
    // Cut off from the enemy at a broken bridge an engineer cannot get to
    // alive, the army gathers at the bridge to clear it, if it outweighs
    // what it knows there by `AttackPercent=`.
    let post = state
        .escort
        .filter(|_| state.land_reach == Some(false))
        .filter(|&cell| {
            let there = enemy_near(memory, profiles, cell, tuning.guard_radius, true);
            ratio(&force_of(&home, profiles), &there, profiles) >= i64::from(tuning.attack_percent)
        })
        .unwrap_or(state.rally);
    let away: Vec<&Own> = home
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, post) > tuning.rally_radius * tuning.rally_radius)
        .filter(|unit| !tuning.next_gen || !keep_heading(state, unit, post, frame))
        .collect();
    // Choose the target and weigh the attack.
    let total = force_of(main, profiles).value;
    let choose = |sites: &[(u64, (u16, u16), InternedId)]| {
        choose_target(
            sim,
            rules,
            memory,
            profiles,
            tuning,
            state.strategy.approach,
            sites,
            bands,
            fliers,
            total,
            &state.avoid,
            &state.unreachable,
            &state.repulses,
            frame,
            state.lean,
        )
    };
    let independent = choose(buildings);
    let mut target = independent;
    let mut partner = None;
    let front = (tuning.next_gen && !raided)
        .then(|| cooperation::offensive(sim, view))
        .flatten();
    if let Some((ally, cell)) = front
        && let Some(own) = target
    {
        let nearby: Vec<_> = buildings
            .iter()
            .copied()
            .filter(|&(_, site, _)| distance_sq(site, cell) <= 16 * 16)
            .collect();
        if distance_sq(own.cell, cell) <= 16 * 16 {
            partner = Some(ally);
        } else if let Some(joint) = choose(&nearby)
            && joint.score * 2 >= own.score
        {
            partner = Some(ally);
            target = Some(joint);
        }
    }
    let rested =
        state.retreat_frame == 0 || frame.saturating_sub(state.retreat_frame) >= RETREAT_COOLDOWN;
    let main_force = force_of(main, profiles);
    let searching = buildings.is_empty() && !unexplored.is_empty();
    let meeting = front.filter(|_| searching).and_then(|(ally, cell)| {
        cooperation::rendezvous(view.base_center, cell, unexplored).map(|site| (ally, site))
    });
    let lead = if tuning.next_gen && searching {
        meeting.map(|(_, site)| site).or_else(|| match unexplored {
            [site]
                if state.land_reach != Some(false)
                    && state.raid_frame != 0
                    && frame.saturating_sub(state.raid_frame) < GUARD_FRAMES =>
            {
                Some(*site)
            }
            [_, _, ..] => {
                scouting::likely_start(view.base_center, frame, &state.groups, unexplored)
            }
            _ => None,
        })
    } else {
        None
    };
    if let Some(target) = target {
        // The guard stays home; the rest goes.
        let group = assault(sim, bands, fliers, target.cell);
        let guard = keep_guard(view, profiles, tuning, state, &group);
        let group: Vec<&Own> = group
            .into_iter()
            .filter(|unit| !guard.contains(&unit.id))
            .collect();
        let force = force_of(&group, profiles);
        let center = centroid(&group).unwrap_or(state.rally);
        // The way around the defenses it knows (`Routes=`) and those it
        // meets on it, else those along the straight way.
        let way = dangers.and_then(|dangers| {
            let direct = army_way(sim, profiles, dangers, &group, center, target.cell)?;
            Some(tactics::maybe_flank_way(
                sim,
                memory,
                profiles,
                tuning,
                dangers,
                state.lean,
                &group,
                center,
                target.cell,
                direct,
            ))
        });
        let mut defense = match (dangers, &way) {
            (Some(dangers), Some(way)) => defenses_met(
                memory,
                profiles,
                dangers,
                way,
                target.cell,
                tuning.guard_radius,
            ),
            _ => defenses_on_way(
                memory,
                profiles,
                state.rally,
                target.cell,
                tuning.guard_radius,
            ),
        };
        // The enemy army it sees far from the target gets back too late to
        // defend it in full (`StrikeAway=`).
        let away = if tuning.strike_away {
            let (there, away) =
                groups::split_army(memory, profiles, &state.groups, frame, target.cell, center);
            defense.merge(&there);
            defense.merge(&away.scaled(groups::AWAY_PERCENT));
            away.value
        } else {
            defense.merge(enemy_units);
            0
        };
        let away_note = if away > 0 {
            format!(", {} of it seen away", away)
        } else {
            String::new()
        };
        defense.merge(hidden);
        let raw_odds = ratio(&force, &defense, profiles);
        // The odds as far as its attacks so far bear them out
        // (`TrustOdds=`).
        let odds = if tuning.trust_odds {
            raw_odds * (100 - state.distrust) / 100
        } else {
            raw_odds
        };
        let trust_note = if tuning.trust_odds && state.distrust > 0 {
            format!(", {}% of {}% trusted", 100 - state.distrust, raw_odds)
        } else {
            String::new()
        };
        let gathered = frame.saturating_sub(state.mode_frame);
        // The odds each rule asks for, raised by the doubt that attacks
        // which went badly left, and moved a little by the leaning.
        let shift = timing_shift(state.lean);
        let need = |percent: i64| percent * (100 + state.doubt + shift) / 100;
        let gather_frames = (i64::from(tuning.gather_frames)
            + lean_pick(state.lean, 2, (2 * GATHER_SPREAD + 1) as u64) as i64
            - GATHER_SPREAD)
            .max(0) as u32;
        let ready = (force.value >= i64::from(tuning.min_attack_value)
            && odds >= need(i64::from(tuning.attack_percent)))
            || (force.value >= i64::from(tuning.full_attack_value)
                && odds >= need(i64::from(tuning.full_attack_percent)))
            || (tuning.group_forces
                && force.value >= i64::from(tuning.full_attack_value) * 2 / 3
                && force.value >= defense.value * 2
                && raw_odds >= 120)
            || (tuning.group_forces
                && gathered >= gather_frames / 2
                && force.value >= i64::from(tuning.full_attack_value) * 3 / 4
                && raw_odds >= 100)
            || (tuning.group_forces
                && gathered >= gather_frames / 2
                && force.value >= i64::from(tuning.full_attack_value)
                && raw_odds >= i64::from(tuning.full_attack_percent))
            || (tuning.group_forces
                && gathered >= gather_frames
                && force.value >= i64::from(tuning.full_attack_value) * 2 / 3
                && force.value >= enemy_units.value * 2
                && raw_odds >= 75)
            || (tuning.group_forces
                && gathered >= gather_frames
                && force.value >= i64::from(tuning.full_attack_value)
                && raw_odds >= 45)
            || (gathered >= gather_frames
                && odds >= need(100)
                && force.value >= i64::from(tuning.min_attack_value) / 2);
        let mobile = group.iter().filter(|u| u.kind != Kind::Infantry).count();
        let minimum = i64::from(tuning.min_attack_value);
        let prepared = || {
            // The nominal gathering time alone says little about the
            // reinforcements a wave can expect. Check that the home front
            // still has a land route, recent receipts and a vehicle factory.
            let supplied = state.land_reach != Some(false)
                && frame.saturating_sub(state.strategy.last_receipt) < 1500
                && view.own.iter().any(|u| {
                    u.kind.building()
                        && u.mission != Some(MissionType::Selling)
                        && profiles.get(u.type_id).is_some_and(|p| {
                            p.factory == Some(crate::rules::object_type::FactoryType::UnitType)
                                && !p.naval_factory
                        })
                });
            (frame >= 3600 || force.value >= 2 * minimum)
                && strategy::formation_ready(
                    force.value,
                    mobile,
                    minimum,
                    gathered,
                    gather_frames,
                    state.distrust,
                    supplied,
                )
        };
        // A scouted gap or a counterattack can be worth moving before
        // the normal formation is ready. Don't wait forever on an island.
        let counter = state.strategy.approach == Approach::Counter
            && memory.objects.get(&target.id).is_some_and(|site| {
                frame.saturating_sub(site.seen) < 600
                    && profiles
                        .get(site.type_id)
                        .is_some_and(|p| p.refinery || p.factory.is_some())
            });
        let opening = (counter
            || away > defense.value
            || (state.raid >= 2000 && frame.saturating_sub(state.raid_frame) < 1200))
            && raw_odds >= 170
            && force.value >= minimum * 3 / 4
            && mobile >= 3;
        let siege = tuning.next_gen
            && gathered >= gather_frames
            && force.value >= 2 * minimum
            && raw_odds >= 45
            && group
                .iter()
                .filter(|unit| {
                    profiles.get(unit.type_id).is_some_and(|p| {
                        (p.siege_range >= 8 || p.drains_buildings) && p.rate_vs_buildings() > 0
                    })
                })
                .take(2)
                .count()
                == 2;
        let solo = if tuning.next_gen {
            opening || siege || (ready && prepared())
        } else {
            ready
        };
        let reinforce =
            partner.is_some() && raw_odds >= 85 && force.value >= minimum * 3 / 4 && mobile >= 3;
        let screening = state.strategy.approach == Approach::Defend
            && force.value < i64::from(tuning.full_attack_value);
        let go = !tuning.turtle
            && rested
            && !raided
            && !screening
            && (solo || reinforce)
            && (!tuning.next_gen
                || !local_fight(view, profiles, tuning, &group, &force, center, target.cell)
                    .withdraw);
        if go {
            if tuning.next_gen
                && let Some(site) = memory.objects.get(&target.id)
                && let Some(profile) = profiles.get(site.type_id)
            {
                log.push(format!(
                    "objective {:?}: {} at {:?}, {} mobile units, {}",
                    objective::Objective::for_site(profile, target.unpowers),
                    sim.interner().resolve(site.type_id),
                    target.cell,
                    mobile,
                    if !solo {
                        "allied opening"
                    } else if opening {
                        "counterattack"
                    } else if siege {
                        "siege"
                    } else {
                        "field army"
                    }
                ));
            }
            if let Some(ally) = partner {
                log.push(format!(
                    "team attack: joins {} near {:?} with {} units (solo ready {}, changed target {})",
                    sim.interner().resolve(ally),
                    target.cell,
                    group.len(),
                    solo,
                    independent.is_some_and(|site| site.id != target.id)
                ));
            }
            let flying = group.iter().filter(|unit| unit.kind == Kind::Air).count();
            let (via, turns) = match &way {
                Some(way) => {
                    let turns = turns_before_end(way);
                    (turns.first().copied(), turns)
                }
                None => (
                    flank(
                        sim,
                        memory,
                        profiles,
                        tuning,
                        state.lean,
                        &group,
                        center,
                        target.cell,
                    ),
                    Vec::new(),
                ),
            };
            let by_way = match &way {
                Some(way) if !turns.is_empty() => format!(
                    ", by a way of {} turns from {:?} that loses {} per mille to defenses",
                    turns.len(),
                    turns[0],
                    way.lost
                ),
                _ => via.map_or_else(String::new, |cell| format!(", by way of {:?}", cell)),
            };
            log.push(format!(
                "attack: {} units ({} fliers) worth {} vs defense {} at {:?} (odds {}%{}, need {}%, enemy army {}{}, unseen {}, defenses {}){}",
                group.len(),
                flying,
                force.value,
                defense.value,
                target.cell,
                odds,
                trust_note,
                need(i64::from(tuning.attack_percent)),
                enemy_units.value,
                away_note,
                hidden.value,
                enemy_defenses.value,
                by_way + &unpowering(target.unpowers)
            ));
            state.attack = Some(AttackRecord {
                frame,
                units: group.iter().map(|unit| unit.id).collect(),
                value: force.value,
                odds: raw_odds,
                destroyed: memory.destroyed,
                defense: defense.value,
            });
            state.target = Some(target.id);
            state.target_cell = target.cell;
            launch(state, memory, &group, frame);
            if !guard.is_empty() {
                log.push(format!(
                    "{} units worth {} stay home as its guard (a raid worth {} came {} frames ago)",
                    guard.len(),
                    main.iter()
                        .filter(|unit| guard.contains(&unit.id))
                        .map(|unit| force_of(&[*unit], profiles).value)
                        .sum::<i64>(),
                    state.raid,
                    frame.saturating_sub(state.raid_frame)
                ));
            }
            state.guard = guard;
            state.via = via;
            state.route = turns;
            state.step = toward(center, via.unwrap_or(target.cell), tuning.step_cells);
            state.step_frame = frame;
        } else if frame.saturating_sub(state.mode_frame) % 900 < 30 && !main.is_empty() {
            log.push(format!(
                "holding: {} of {} units reach {:?}, worth {} vs defense {} (odds {}%{}, need {}%){}",
                group.len(),
                main.len(),
                target.cell,
                force.value,
                defense.value,
                odds,
                trust_note,
                need(i64::from(tuning.attack_percent)),
                if raided { ", the base is raided" } else { "" }
            ));
        }
    } else if !tuning.turtle
        && buildings.is_empty()
        && main_force.value >= i64::from(tuning.min_attack_value)
        && (unexplored.len() <= 1 || lead.is_some())
        && (!tuning.next_gen
            || (rested
                && !raided
                && frame.saturating_sub(state.mode_frame) >= tuning.gather_frames.max(0) as u32
                && frame >= 4500
                && main_force.value >= enemy_units.value))
    {
        // A lead is a reason to investigate with a real column. Leave
        // the guard and units that cannot follow at their own posts.
        let mut guard = Vec::new();
        let column = lead.map(|site| {
            let mut reaching = assault(sim, bands, fliers, site);
            guard = keep_guard(view, profiles, tuning, state, &reaching);
            reaching.retain(|unit| !guard.contains(&unit.id));
            reaching
        });
        let searchers = column.as_deref().unwrap_or(main);
        let center = centroid(searchers).unwrap_or(state.rally);
        let ready = if lead.is_some() {
            force_of(searchers, profiles)
        } else {
            main_force
        };
        let search = if let Some(site) = lead {
            (state.strategy.approach != Approach::Defend
                && ready.value >= i64::from(tuning.min_attack_value) + sweep_reserve(state, frame)
                && ready.value >= enemy_units.value
                && searchers
                    .iter()
                    .filter(|u| u.kind != Kind::Infantry)
                    .count()
                    >= 3)
                .then_some(site)
        } else if state.land_reach == Some(false) {
            None
        } else {
            search_cell(sim, view, memory, profiles, searchers, center)
        };
        match search {
            Some(cell)
                if tuning.next_gen
                    && local_fight(view, profiles, tuning, searchers, &ready, center, cell)
                        .withdraw => {}
            Some(cell) => {
                if let Some((ally, _)) = meeting {
                    log.push(format!(
                        "team support: {} units head for {:?} near {}'s advance",
                        searchers.len(),
                        cell,
                        sim.interner().resolve(ally)
                    ));
                }
                log.push(format!(
                    "army {} sweeps for the enemy towards {:?}{}",
                    ready.value,
                    cell,
                    if meeting.is_some() {
                        " in support of an ally"
                    } else if lead.is_some() && unexplored.len() > 1 {
                        " after nearby sightings"
                    } else {
                        ""
                    }
                ));
                state.target = None;
                state.target_cell = cell;
                state.via = None;
                state.route.clear();
                state.step = toward(center, cell, tuning.step_cells);
                state.step_frame = frame;
                launch(state, memory, searchers, frame);
                if lead.is_some() {
                    state.guard = guard;
                }
            }
            None if lead.is_none() => explore_again(state, frame),
            None => {}
        }
    } else if !buildings.is_empty()
        && frame.saturating_sub(state.mode_frame) % 1800 < 30
        && !main.is_empty()
    {
        log.push(format!(
            "holding: none of {} units reach the {} enemy buildings known",
            main.len(),
            buildings.len()
        ));
    }
    // Decide first, then give exactly one destination. Sending the rally
    // order before launch turns the entire wave home for one think.
    if tuning.next_gen && state.mode == Mode::Advance {
        let launched = |unit: &&Own| state.wave.contains(&unit.id);
        let marching: Vec<_> = main.iter().copied().filter(launched).collect();
        let reserve: Vec<_> = away.into_iter().filter(|u| !launched(u)).collect();
        let cut_off: Vec<_> = elsewhere.into_iter().filter(|u| !launched(u)).collect();
        collect_reserve(view, state, orders, &reserve, post, !raided);
        hold_elsewhere(sim, profiles, state, orders, &cut_off, tuning);
        let step = state.step;
        orders.attack_move(state, &marching, step);
    } else {
        collect_reserve(view, state, orders, &away, post, tuning.next_gen && !raided);
        hold_elsewhere(sim, profiles, state, orders, &elsewhere, tuning);
    }
}

/// The best enemy building to attack: its worth over its defense and its
/// distance from the units that reach it, by the share of the army that
/// does. Among those about as good as the best, the one `lean` leans to.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn choose_target(
    sim: &Simulation,
    rules: &RuleSet,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    approach: Approach,
    buildings: &[(u64, (u16, u16), InternedId)],
    bands: &[Band<'_>],
    fliers: &[&Own],
    total: i64,
    avoid: &[(u64, u32)],
    unreachable: &[u64],
    repulses: &[Repulse],
    frame: u32,
    lean: u32,
) -> Option<Target> {
    let flier_value = force_of(fliers, profiles).value;
    let flier_center = centroid(fliers);
    // The power the enemy buildings it knows make and draw, and the worth of
    // those of its defenses that stop while it is short of power.
    let mut made: i64 = 0;
    let mut drawn: i64 = 0;
    let mut powered: i64 = 0;
    for &(_, _, type_id) in buildings {
        if let Some(profile) = profiles.get(type_id) {
            made += i64::from(profile.power.max(0));
            drawn += i64::from((-profile.power).max(0));
            if profile.powered && profile.kind == Kind::Defense {
                powered += building_worth(sim, rules, type_id);
            }
        }
    }
    let scored: Vec<(i64, Target)> = buildings
        .iter()
        .filter(|(id, _, _)| !avoid.iter().any(|(avoided, _)| avoided == id))
        .filter_map(|&(id, cell, type_id)| {
            let mut reaching = flier_value;
            let mut from = flier_center;
            let mut best = 0;
            for band in bands {
                if band.value > 0 && !unreachable.contains(&id) && reaches(sim, band.reach, cell, 5)
                {
                    reaching += band.value;
                    if band.value > best {
                        best = band.value;
                        from = Some(band.center);
                    }
                }
            }
            let from = from?;
            if reaching <= 0 {
                return None;
            }
            let radius = tuning.guard_radius;
            let mut defense = defenses_on_way(memory, profiles, from, cell, radius);
            // The enemy that beat attacks back on the way, where it stood
            // (`Repulses=`), and the enemy units seen lately about the way
            // (`ShunArmy=`).
            for repulse in repulses {
                if distance_to_way_sq(repulse.cell, from, cell) <= radius * radius {
                    for &(type_id, hp) in &repulse.enemy {
                        if let Some(profile) = profiles.get(type_id) {
                            defense.add(type_id, profile, hp);
                        }
                    }
                }
            }
            if tuning.shun_army {
                for object in memory.objects.values() {
                    if object.building
                        || object.lost
                        || frame.saturating_sub(object.seen) > SHUN_FRAMES
                        || distance_to_way_sq(object.cell, from, cell) > radius * radius
                    {
                        continue;
                    }
                    if let Some(profile) = profiles.get(object.type_id)
                        && profile.kind.fights()
                        && !profile.airport_bound
                    {
                        defense.add(object.type_id, profile, object.hp);
                    }
                }
            }
            let around = || {
                buildings
                    .iter()
                    .filter(move |(_, other, _)| distance_sq(*other, cell) <= 64)
            };
            // Breaking the power plants here leaves the enemy short of power:
            // its powered defenses stop, half their worth while it rebuilds.
            let lost: i64 = around()
                .filter_map(|&(_, _, other)| profiles.get(other))
                .map(|profile| i64::from(profile.power.max(0)))
                .sum();
            let unpowers =
                if tuning.power_targets && lost > 0 && made >= drawn && made - lost < drawn {
                    powered / 2
                } else {
                    0
                };
            let worth: i64 = around()
                .map(|&(_, _, other)| {
                    // A mobile refinery (Yuri's Slave Miner, `YAREFN`) packs up
                    // and moves around ore fields; under `GroupForces=yes`,
                    // score it below fixed base structures so the army finishes
                    // the enemy's real base instead of chasing moving miners.
                    if tuning.group_forces
                        && profiles
                            .get(other)
                            .is_some_and(|profile| profile.mobile_refinery)
                    {
                        building_worth(sim, rules, other) / 8
                    } else {
                        building_worth(sim, rules, other)
                    }
                })
                .sum::<i64>()
                + unpowers;
            let distance = i64::from(isqrt(distance_sq(cell, from)));
            let score = worth * 1000 / (1000 + defense.value) * 100 / (40 + distance) * reaching
                / total.max(1);
            let score = if tuning.next_gen
                && let Some(profile) = profiles.get(type_id)
            {
                let intent = objective::Objective::for_site(profile, unpowers);
                score * intent.priority(lean, approach, defense.value) / 100
            } else {
                score
            };
            Some((
                reaching,
                Target {
                    id,
                    cell,
                    score,
                    unpowers,
                },
            ))
        })
        .collect();
    // When most of the army can reach at least one target, do not pick a
    // target only a tiny detachment (e.g. a lone flier) can reach and stall
    // the land army in Gather.
    let has_main_target = tuning.group_forces
        && total >= i64::from(tuning.min_attack_value)
        && scored.iter().any(|&(reaching, _)| reaching * 2 >= total);
    let scored: Vec<Target> = scored
        .into_iter()
        .filter(|&(reaching, _)| !has_main_target || reaching * 4 >= total)
        .map(|(_, target)| target)
        .collect();
    near_best(scored, lean)
}

/// The target the leaning picks among those scoring at least
/// `NEAR_TARGET_PERCENT` of the best; a clearly better one always wins.
fn near_best(scored: Vec<Target>, lean: u32) -> Option<Target> {
    let best = scored.iter().map(|target| target.score).max()?;
    scored
        .into_iter()
        .filter(|target| target.score * 100 >= best * NEAR_TARGET_PERCENT || target.score == best)
        .min_by_key(|target| (lean_hash(lean, target.id), target.id))
}

/// Where an attack from `center` on `target` comes in from a flank: on a
/// long way, a cell a quarter of its length to one side of its middle that
/// the attack's units reach, where the defenses along the bent way are no
/// stronger than `FLANK_PERCENT` of the straight way's. None: the straight
/// way, which is always one of the choices the leaning picks from.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn flank(
    sim: &Simulation,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    lean: u32,
    group: &[&Own],
    center: (u16, u16),
    target: (u16, u16),
) -> Option<(u16, u16)> {
    let length = isqrt(distance_sq(center, target));
    if length < FLANK_FROM {
        return None;
    }
    let reach = group
        .iter()
        .find(|unit| unit.kind == Kind::Vehicle)
        .or(group.iter().find(|unit| unit.kind != Kind::Air))
        .and_then(|unit| reach_of(sim, profiles, unit));
    let straight = defenses_on_way(memory, profiles, center, target, tuning.guard_radius).value;
    let middle = toward(center, target, length / 2);
    let bend = (length / 4).min(FLANK_MOST);
    let mut choices = vec![None];
    for side in [-1, 1] {
        let goal = sideways(middle, center, target, side * bend);
        let Some(cell) = (match reach {
            Some(reach) => reach_cell(sim, reach, goal, 4),
            None => Some(goal),
        }) else {
            continue;
        };
        let mut defense = defenses_on_way(memory, profiles, center, cell, tuning.guard_radius);
        defense.merge(&defenses_on_way(
            memory,
            profiles,
            cell,
            target,
            tuning.guard_radius,
        ));
        if defense.value * 100 <= straight * FLANK_PERCENT {
            choices.push(Some(cell));
        }
    }
    choices[lean_pick(lean, 4, choices.len() as u64) as usize]
}

/// A gathering army should not set out into a fight it would immediately
/// withdraw from. Use the same sightings and estimate in both decisions.
struct LocalFight {
    local: Force,
    beyond: Force,
    met: Vec<(InternedId, i32)>,
    odds: i64,
    withdraw: bool,
}

fn local_fight(
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    group: &[&Own],
    force: &Force,
    center: (u16, u16),
    target_cell: (u16, u16),
) -> LocalFight {
    // Trailing reinforcements can catch up but cannot win a fight that
    // has already started on the far side of the map.
    let present = (tuning.next_gen
        && group.iter().any(|u| distance_sq(u.cell, center) > 40 * 40)
        && view
            .seen
            .iter()
            .any(|u| distance_sq(u.cell, center) <= 15 * 15))
    .then(|| {
        let close: Vec<_> = group
            .iter()
            .copied()
            .filter(|u| distance_sq(u.cell, center) <= 40 * 40)
            .collect();
        force_of(&close, profiles)
    });
    let force = present.as_ref().unwrap_or(force);
    // The enemy around the army that it sees: what it can hit, and what it
    // cannot, which only matters if it would wear the army down. An aircraft
    // that reloads at an airfield strikes once and flies home, and falling
    // back does not outrun it, so it counts for neither.
    let mut local = Force::default();
    let mut beyond = Force::default();
    // The enemy units there, for the place an attack is beaten back.
    let mut met: Vec<(InternedId, i32)> = Vec::new();
    for enemy in &view.seen {
        if (enemy.kind.fights() || enemy.kind == Kind::Defense || !enemy.cargo.is_empty())
            && distance_sq(enemy.cell, center) <= 15 * 15
            && let Some(profile) = profiles.get(enemy.type_id)
            && !profile.airport_bound
        {
            let hit = force
                .parts()
                .any(|(own, _, _)| profiles.part(own).is_some_and(|p| p.rate_vs(profile) > 0));
            if hit {
                local.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
            } else if !tuning.group_forces
                || !profile.naval
                || distance_sq(enemy.cell, target_cell) <= 15 * 15
            {
                beyond.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
            }
            if enemy.kind.fights() && met.len() < REPULSE_UNITS {
                met.push((enemy.type_id, enemy.hp));
            }
        }
    }
    let mut odds = ratio(force, &local, profiles);
    if tuning.next_gen && !local.is_empty() && !view.allies.is_empty() {
        // Give partial credit only to friendly units actually at this fight.
        // A declared attack alone is no reason to stay outnumbered.
        let mut together = force.clone();
        for ally in &view.allies {
            if distance_sq(ally.cell, center) <= 10 * 10
                && view.sight.sees(ally.cell)
                && let Some(p) = profiles.get(ally.type_id)
                && p.kind.fights()
                && !p.airport_bound
            {
                together.add_weighted(ally.type_id, p, p.hp, 50);
            }
        }
        odds = odds.max(ratio(&together, &local, profiles));
    }
    let harm = beyond.rate_vs(force, profiles) * HARM_FRAMES / 1000;
    let worn = harm * 100 > force.hp * HARM_PERCENT;
    // A massive assaulting wave that more than doubles the local defenders'
    // credit value presses through garrison/defense pockets instead of turning
    // tail at borderline odds.
    let retreat_floor = if tuning.group_forces
        && force.value >= i64::from(tuning.full_attack_value) / 2
        && force.value >= local.value * 2
    {
        7000
    } else {
        10000
    };
    let withdraw =
        (!local.is_empty() && odds * i64::from(tuning.retreat_percent) < retreat_floor) || worn;
    LocalFight {
        local,
        beyond,
        met,
        odds,
        withdraw,
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn advance(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &[&Own],
    bands: &[Band<'_>],
    fliers: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    destroyed_at: &[(u16, u16)],
    dangers: Option<&Dangers>,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    // A new target wants a new way to it.
    let mut new_way = false;
    // The target: kept while it stands, else the best one left that the
    // attacking units reach.
    let alive = state
        .target
        .is_some_and(|id| memory.objects.contains_key(&id));
    if state.target.is_some() && !alive || state.target.is_none() && !buildings.is_empty() {
        let attacking: Vec<Band<'_>> = bands
            .iter()
            .filter(|band| reaches(sim, band.reach, state.target_cell, 5))
            .map(|band| Band {
                reach: band.reach,
                units: band.units.clone(),
                value: band.value,
                center: band.center,
            })
            .collect();
        let total = force_of(main, profiles).value;
        let lean = state.lean;
        // After breaking into a base, finish reachable targets there before
        // marching back to a newly discovered outpost across the map.
        let nearby: Vec<_> = buildings
            .iter()
            .copied()
            .filter(|&(_, site, _)| {
                tuning.next_gen
                    && state.target.is_some()
                    && distance_sq(site, state.target_cell) <= 16 * 16
            })
            .collect();
        let next = choose_target(
            sim,
            rules,
            memory,
            profiles,
            tuning,
            state.strategy.approach,
            if nearby.is_empty() {
                buildings
            } else {
                &nearby
            },
            &attacking,
            fliers,
            total,
            &state.avoid,
            &state.unreachable,
            &state.repulses,
            frame,
            lean,
        )
        .or_else(|| {
            choose_target(
                sim,
                rules,
                memory,
                profiles,
                tuning,
                state.strategy.approach,
                buildings,
                bands,
                fliers,
                total,
                &state.avoid,
                &state.unreachable,
                &state.repulses,
                frame,
                lean,
            )
        });
        match next {
            Some(target) => {
                if state.target != Some(target.id) {
                    log.push(format!(
                        "next target {} at {:?}{}",
                        sim.interner().resolve(
                            memory
                                .objects
                                .get(&target.id)
                                .map_or(InternedId::default(), |object| object.type_id)
                        ),
                        target.cell,
                        unpowering(target.unpowers)
                    ));
                }
                if state.target != Some(target.id) {
                    state.progress_distance = i32::MAX;
                    state.via = None;
                    state.route.clear();
                    new_way = true;
                }
                state.target = Some(target.id);
                state.target_cell = target.cell;
            }
            None => {
                state.target = None;
                state.via = None;
                state.route.clear();
            }
        }
    }
    let checking_start = tuning.next_gen
        && state.target.is_none()
        && view
            .starts
            .iter()
            .skip(1)
            .any(|&cell| cell == state.target_cell)
        && !memory.start_seen(state.target_cell);
    // Keep searching the chosen sector until it has actually been
    // covered. Re-selecting from the moving centroid every think can
    // oscillate between two distant unexplored areas.
    let checking_area = tuning.next_gen
        && buildings.is_empty()
        && !memory.is_explored(state.target_cell)
        && !view.sight.sees(state.target_cell)
        && frame.saturating_sub(state.progress_frame) <= STALL_FRAMES;
    if state.target.is_none() && !checking_start && !checking_area {
        // Nothing known: look for the enemy.
        match search_cell(
            sim,
            view,
            memory,
            profiles,
            main,
            centroid(main).unwrap_or(state.rally),
        ) {
            Some(cell) => {
                if distance_sq(cell, state.target_cell) > 64 {
                    log.push(format!("army searches towards {:?}", cell));
                    // Progress counts towards the new place, from here.
                    state.progress_distance = i32::MAX;
                    new_way = tuning.next_gen;
                }
                state.target_cell = cell;
            }
            None => {
                log.push(
                    "no enemy building known and nowhere left to look; army regroups".to_owned(),
                );
                explore_again(state, frame);
                set_mode(state, Mode::Gather, frame);
                return;
            }
        }
    }
    let target_cell = state.target_cell;
    // The units that reach the target: the wave, units sent after it, and
    // fresh ones. A fresh unit near the wave joins it; the others wait at
    // the rally point and go to the wave together once they are worth
    // sending, so the army never feeds the enemy one unit at a time.
    let reaching: Vec<&Own> = assault(sim, bands, fliers, target_cell)
        .into_iter()
        .filter(|unit| !state.guard.contains(&unit.id))
        .collect();
    let (mut group, fresh): (Vec<&Own>, Vec<&Own>) = reaching
        .iter()
        .copied()
        .partition(|unit| state.wave.contains(&unit.id));
    state
        .wave
        .retain(|id| group.iter().any(|unit| unit.id == *id));
    let on_route = tuning.next_gen && !new_way;
    let Some(wave_center) = column_center(&group, state.step, target_cell, on_route) else {
        log.push("attack spent: none of its units are left, regrouping".to_owned());
        set_mode(state, Mode::Gather, frame);
        return;
    };
    let mut relief: Vec<&Own> = Vec::new();
    let mut waiting: Vec<&Own> = Vec::new();
    for unit in fresh {
        if distance_sq(unit.cell, wave_center) <= JOIN_CELLS * JOIN_CELLS {
            state.wave.push(unit.id);
            if let Some(record) = state.attack.as_mut() {
                record.units.push(unit.id);
                record.value += force_of(&[unit], profiles).value;
            }
            group.push(unit);
        } else if state.relief.contains(&unit.id) {
            relief.push(unit);
        } else {
            waiting.push(unit);
        }
    }
    let force = force_of(&group, profiles);
    let waiting_force = force_of(&waiting, profiles);
    if !waiting.is_empty()
        && waiting_force.value >= (i64::from(tuning.min_attack_value) / 2).max(force.value / 3)
    {
        log.push(format!(
            "relief: {} units worth {} go to the wave at {:?}",
            waiting.len(),
            waiting_force.value,
            wave_center
        ));
        relief.append(&mut waiting);
    }
    state.relief = relief.iter().map(|unit| unit.id).collect();
    // Relief from afar goes around the defenses it knows too.
    let relief_to = match (dangers, centroid(&relief)) {
        (Some(dangers), Some(from))
            if distance_sq(from, wave_center) > JOIN_CELLS * JOIN_CELLS * 4 =>
        {
            army_way(sim, profiles, dangers, &relief, from, wave_center)
                .and_then(|way| way.next_from(from, tuning.leash))
                .unwrap_or(wave_center)
        }
        _ => wave_center,
    };
    orders.attack_move(state, &relief, relief_to);
    let rest: Vec<&Own> = main
        .iter()
        .copied()
        .filter(|unit| !reaching.iter().any(|member| member.id == unit.id))
        .chain(waiting.iter().copied())
        .collect();
    let (home, elsewhere) = split_by_rally(sim, profiles, state, &rest);
    let away: Vec<&Own> = home
        .iter()
        .copied()
        .filter(|unit| {
            distance_sq(unit.cell, state.rally) > tuning.rally_radius * tuning.rally_radius
        })
        .filter(|unit| !tuning.next_gen || !keep_heading(state, unit, state.rally, frame))
        .collect();
    let rally = state.rally;
    collect_reserve(view, state, orders, &away, rally, tuning.next_gen);
    hold_elsewhere(sim, profiles, state, orders, &elsewhere, tuning);
    let center = column_center(&group, state.step, target_cell, on_route).unwrap_or(wave_center);
    if new_way
        && state.target.is_some()
        && let Some(way) = dangers
            .and_then(|dangers| army_way(sim, profiles, dangers, &group, center, target_cell))
    {
        state.route = turns_before_end(&way);
        state.via = state.route.first().copied();
        if !state.route.is_empty() {
            log.push(format!(
                "way to the next target: {} turns from {:?}, it loses {} per mille to defenses",
                state.route.len(),
                state.route[0],
                way.lost
            ));
        }
    }
    if tuning.next_gen && new_way {
        // The current waypoint belongs to the old objective. Rebase the
        // column's next step on where it actually is after the fight.
        state.step = toward(center, state.via.unwrap_or(target_cell), tuning.step_cells);
        state.step_frame = frame;
    }
    let LocalFight {
        local,
        beyond,
        met,
        odds,
        withdraw,
    } = local_fight(view, profiles, tuning, &group, &force, center, target_cell);
    if withdraw {
        log.push(format!(
            "retreat: {} units worth {} meet {} near {:?} (odds {}%: {}), and {} they cannot hit",
            group.len(),
            force.value,
            local.value,
            center,
            odds,
            super::mix(sim, &local, 6),
            beyond.value
        ));
        if tuning.repulses {
            remember_repulse(sim, state, center, frame, met, log);
        }
        set_mode(state, Mode::Retreat, frame);
        state.retreat_frame = frame;
        let (back, away) = split_by_rally(sim, profiles, state, &group);
        orders.move_to(state, &back, state.rally);
        hold_elsewhere(sim, profiles, state, orders, &away, tuning);
        return;
    }
    // A small surviving group can still take an undefended building it
    // can see and hit. The ordinary danger and stall checks remain live.
    let finishing = tuning.next_gen
        && local.is_empty()
        && beyond.is_empty()
        && state
            .target
            .and_then(|id| view.contact(id))
            .is_some_and(|site| {
                !site.invulnerable
                    && profiles.get(site.type_id).is_some_and(|target| {
                        group.iter().any(|unit| {
                            fighting_profile(profiles, unit).is_some_and(|p| {
                                let reach = p.ground_range.clamp(1, 24);
                                distance_sq(unit.cell, site.cell) <= reach * reach
                                    && p.rate_vs(target) > 0
                            })
                        })
                    })
            });
    if force.value < i64::from(tuning.min_attack_value) / 4 && !finishing {
        log.push(format!("attack spent: {} left, regrouping", force.value));
        if tuning.repulses {
            remember_repulse(sim, state, center, frame, met, log);
        }
        if tuning.group_forces {
            set_mode(state, Mode::Retreat, frame);
            state.retreat_frame = frame;
            let (back, away) = split_by_rally(sim, profiles, state, &group);
            orders.move_to(state, &back, state.rally);
            hold_elsewhere(sim, profiles, state, orders, &away, tuning);
        } else {
            set_mode(state, Mode::Gather, frame);
        }
        return;
    }
    // An attack that breaks nothing near it and comes no closer leaves its
    // target be for a while.
    let distance = isqrt(distance_sq(center, target_cell));
    let broke = destroyed_at
        .iter()
        .any(|&cell| distance_sq(cell, center) <= PROGRESS_CELLS * PROGRESS_CELLS);
    if broke || distance + 2 < state.progress_distance {
        state.progress_frame = frame;
        state.progress_destroyed = memory.destroyed;
        state.progress_distance = distance;
    } else if frame.saturating_sub(state.progress_frame) > STALL_FRAMES {
        log.push(format!(
            "attack stalled: {} units worth {} at {:?}, {} cells from {:?}, broke nothing in {} frames; leaving that target be",
            group.len(),
            force.value,
            center,
            distance,
            target_cell,
            frame.saturating_sub(state.progress_frame)
        ));
        if let Some(target) = state.target {
            state
                .avoid
                .push((target, frame.saturating_add(AVOID_FRAMES)));
            if !state.stalled.contains(&target) {
                state.stalled.push(target);
            } else if !state.unreachable.contains(&target) {
                log.push(format!(
                    "the land army cannot get at the building at {:?}: it is left to fliers, ships and transports",
                    target_cell
                ));
                state.unreachable.push(target);
            }
        }
        set_mode(state, Mode::Retreat, frame);
        state.retreat_frame = frame;
        let (back, away) = split_by_rally(sim, profiles, state, &group);
        orders.move_to(state, &back, state.rally);
        hold_elsewhere(sim, profiles, state, orders, &away, tuning);
        return;
    }
    if frame.saturating_sub(state.mode_frame) % 900 < 30 {
        log.push(format!(
            "advance: {} units worth {} at {:?}, {} cells from {:?}; near them enemy worth {} (odds {}%) and {} they cannot hit; relief {}, waiting {}; step {:?}, {}",
            group.len(),
            force.value,
            center,
            distance,
            target_cell,
            local.value,
            odds,
            beyond.value,
            relief.len(),
            waiting.len(),
            state.step,
            missions(&group)
        ));
    }
    // Long-range ground siege units focus visible defenses/power plants at
    // standoff range while the main screen advances in front.
    let _ = tactics::focus_siege_standoff(view, profiles, tuning, state, orders, &group);
    if tuning.next_gen && !local.is_empty() {
        objective::engage(profiles, state, orders, &group, &view.seen);
    }
    // Close to the target: break it, defenses first, fighting what comes.
    if distance_sq(center, target_cell) <= tuning.step_cells * tuning.step_cells {
        if tuning.next_gen {
            objective::press(view, profiles, state, orders, &group, odds, log);
        }
        let enemies_close = view
            .seen
            .iter()
            .any(|enemy| enemy.kind.fights() && distance_sq(enemy.cell, center) <= 10 * 10);
        if enemies_close {
            orders.attack_move(state, &group, target_cell);
            return;
        }
        let focus = view
            .seen
            .iter()
            .filter(|enemy| enemy.kind == Kind::Defense || !enemy.cargo.is_empty())
            .filter(|enemy| distance_sq(enemy.cell, center) <= 12 * 12)
            .min_by_key(|enemy| distance_sq(enemy.cell, center))
            .or_else(|| state.target.and_then(|id| view.contact(id)))
            .or_else(|| {
                view.seen
                    .iter()
                    .filter(|enemy| enemy.kind.building())
                    .min_by_key(|enemy| distance_sq(enemy.cell, center))
            });
        match focus {
            Some(focus) => {
                let (sieging, others): (Vec<&Own>, Vec<&Own>) =
                    group.iter().copied().partition(|unit| {
                        profiles
                            .get(unit.type_id)
                            .is_some_and(|p| p.rate_vs_buildings() > 0)
                    });
                orders.attack(state, &sieging, focus);
                orders.attack_move(state, &others, target_cell);
            }
            None => orders.attack_move(state, &group, target_cell),
        }
        return;
    }
    // Step on once most of the army has reached the step, or it waited long.
    let reached = group
        .iter()
        .filter(|unit| distance_sq(unit.cell, state.step) <= tuning.leash * tuning.leash)
        .count();
    // A turn of its way, once the army or its step is at it, gives way to
    // the next; a flank's cell, once the army is near it, leaves the way
    // straight on.
    if !state.route.is_empty() {
        while state.route.first().is_some_and(|&turn| {
            distance_sq(center, turn) <= tuning.leash * tuning.leash
                || distance_sq(state.step, turn) <= 16
        }) {
            state.route.remove(0);
        }
        state.via = state.route.first().copied();
    } else if state
        .via
        .is_some_and(|via| distance_sq(center, via) <= tuning.step_cells * tuning.step_cells)
    {
        state.via = None;
    }
    if reached * 100 >= group.len() * tuning.step_percent.max(0) as usize
        || frame.saturating_sub(state.step_frame) > 600
    {
        let next = toward(
            state.step,
            state.via.unwrap_or(target_cell),
            tuning.step_cells,
        );
        let next = group
            .iter()
            .find(|unit| unit.kind == Kind::Vehicle)
            .or(group.first())
            .and_then(|unit| reach_of(sim, profiles, unit))
            .and_then(|reach| reach_cell(sim, reach, next, 4))
            .unwrap_or(next);
        state.step = next;
        state.step_frame = frame;
    }
    // Stragglers far behind catch up with the middle; the rest step on.
    let step = state.step;
    let catchup_sq = if tuning.group_forces {
        16 * 16
    } else {
        25 * 25
    };
    let mut behind = Vec::new();
    let mut marching = Vec::new();
    for &unit in &group {
        if tuning.next_gen
            && distance_sq(unit.cell, step) <= tuning.leash * tuning.leash
            && distance_sq(unit.cell, target_cell) < distance_sq(step, target_cell)
        {
            // The spearhead reached the next stop before the rest. Leave
            // its current engagement alone while slower units catch up.
            continue;
        }
        if distance_sq(unit.cell, center) > catchup_sq {
            if tuning.next_gen
                && distance_sq(unit.cell, target_cell) < distance_sq(center, target_cell)
            {
                continue;
            }
            behind.push(unit);
        } else {
            marching.push(unit);
        }
    }
    orders.attack_move(state, &behind, center);
    orders.attack_move(state, &marching, step);
}

/// Whether a bridge's deck lies between two objects, each a cell and
/// whether it stands on a deck: one on a deck and the other on the ground
/// under a deck. Nothing under a deck fires up through it
/// (`TechnoClass::InRange`'s under-bridge refusal), and the deck shields
/// what stands under it from what is on top.
pub(crate) fn deck_between(sim: &Simulation, a: ((u16, u16), bool), b: ((u16, u16), bool)) -> bool {
    let under_deck = |cell: (u16, u16)| {
        sim.resolved_terrain()
            .and_then(|terrain| terrain.cell(cell.0, cell.1))
            .is_some_and(|cell| cell.bridge_facts.has_structural_bridge())
    };
    match (a.1, b.1) {
        (false, true) => under_deck(a.0),
        (true, false) => under_deck(b.0),
        _ => false,
    }
}

/// How many of `units` run each mission, for the log.
fn missions(units: &[&Own]) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for unit in units {
        let name = unit
            .mission
            .map_or_else(|| "-".to_owned(), |mission| format!("{mission:?}"));
        *counts.entry(name).or_default() += 1;
    }
    counts
        .iter()
        .map(|(name, count)| format!("{count}x{name}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Where to look for the enemy from `from`: the nearest start place not
/// yet seen, else where an enemy unit was last seen, else the nearest ground
/// not yet seen that its land units reach.
fn search_cell(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    units: &[&Own],
    from: (u16, u16),
) -> Option<(u16, u16)> {
    let walker = units
        .iter()
        .find(|unit| unit.kind == Kind::Vehicle)
        .or(units.iter().find(|unit| unit.kind != Kind::Air))
        .copied();
    let reach = walker.and_then(|unit| reach_of(sim, profiles, unit));
    let reachable = |cell: (u16, u16)| reach.is_none_or(|reach| reaches(sim, reach, cell, 3));
    if let Some(cell) = view
        .starts
        .iter()
        .skip(1)
        .copied()
        .filter(|&cell| !memory.start_seen(cell) && reachable(cell))
        .min_by_key(|&cell| distance_sq(cell, from))
    {
        return Some(cell);
    }
    if let Some(object) = memory
        .objects
        .values()
        .filter(|object| !object.building && !object.lost && reachable(object.cell))
        .max_by_key(|object| {
            (
                object.seen,
                std::cmp::Reverse(distance_sq(object.cell, from)),
            )
        })
    {
        return Some(object.cell);
    }
    let block = super::view::BLOCK;
    let blocks = (view.map_size.0.max(view.map_size.1) / block + 1) as i32;
    let mut candidates: Vec<(i32, (u16, u16))> = Vec::new();
    for by in 0..blocks {
        for bx in 0..blocks {
            let cell = (
                (bx as u16) * block + block / 2,
                (by as u16) * block + block / 2,
            );
            if !memory.is_explored(cell) {
                candidates.push((distance_sq(cell, from), cell));
            }
        }
    }
    candidates.sort();
    candidates
        .into_iter()
        .take(40)
        .find_map(|(_, cell)| match reach {
            Some(reach) => reach_cell(sim, reach, cell, 3),
            None => Some(cell),
        })
}

/// The middles of the map's blocks its units have not explored, inside the
/// playable map, nearest `from` first.
fn unexplored_blocks(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    from: (u16, u16),
) -> Vec<(u16, u16)> {
    let bounds = sim.playfield_bounds();
    let block = super::view::BLOCK;
    let blocks = view.map_size.0.max(view.map_size.1) / block + 1;
    let mut cells: Vec<(i32, (u16, u16))> = Vec::new();
    for by in 0..blocks {
        for bx in 0..blocks {
            let cell = (bx * block + block / 2, by * block + block / 2);
            let inside = bounds.is_none_or(|bounds| {
                bounds.contains_geometry_packed(i32::from(cell.0), i32::from(cell.1))
            });
            if inside && !memory.is_explored(cell) {
                cells.push((distance_sq(cell, from), cell));
            }
        }
    }
    cells.sort_unstable();
    cells.into_iter().map(|(_, cell)| cell).collect()
}

/// The cell `distance` cells from `from` in the direction of `through`.
fn beyond(from: (u16, u16), through: (u16, u16), distance: i32) -> (u16, u16) {
    let length = isqrt(distance_sq(from, through));
    if length == 0 {
        return through;
    }
    let dx = i32::from(through.0) - i32::from(from.0);
    let dy = i32::from(through.1) - i32::from(from.1);
    (
        (i32::from(from.0) + dx * distance / length).clamp(0, i32::from(u16::MAX)) as u16,
        (i32::from(from.1) + dy * distance / length).clamp(0, i32::from(u16::MAX)) as u16,
    )
}

/// The ways into the base from `from` (the enemy) for land units of
/// `reach`: on each of the shortest ways, the first cell within `ring` cells
/// of the base. Each way is found with the gates before it shut, while it is
/// at most `GATE_DETOUR_PERCENT` as long as the first.
fn find_gates(
    sim: &Simulation,
    view: &View,
    dangers: &Dangers,
    reach: Reach,
    from: (u16, u16),
    ring: i32,
) -> Vec<(u16, u16)> {
    let fire = vec![0; dangers.threats.len()];
    let mut gates: Vec<(u16, u16)> = Vec::new();
    let mut shut: Vec<((u16, u16), i32)> = Vec::new();
    let mut shortest = 0;
    for _ in 0..GATES_MOST {
        let Some(way) = route::find(
            sim,
            dangers,
            &fire,
            1,
            Some(reach),
            from,
            view.base_center,
            &shut,
        ) else {
            break;
        };
        if gates.is_empty() {
            shortest = way.path.len();
        } else if way.path.len() * 100 > shortest * GATE_DETOUR_PERCENT {
            break;
        }
        let Some(&gate) = way
            .path
            .iter()
            .find(|&&cell| distance_sq(cell, view.base_center) <= ring * ring)
        else {
            break;
        };
        if gates
            .iter()
            .any(|&other| distance_sq(other, gate) < GATE_SHUT * GATE_SHUT)
        {
            break;
        }
        gates.push(gate);
        shut.push((gate, GATE_SHUT));
    }
    gates
}

/// Pickets: a cheap armed unit from home keeps watch at each gate the rally
/// point does not watch, one more each `PICKET_FRAMES`. Returns the units
/// on watch.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn post_pickets(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    land: &[&Own],
    home_radius: i32,
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    let gates = state.gates.clone();
    let rally = state.rally;
    let picket_cost = if tuning.group_forces {
        WATCH_CHEAP_COST
    } else {
        PICKET_COST
    };
    let picket_frames = if tuning.group_forces {
        PICKET_FRAMES * 2
    } else {
        PICKET_FRAMES
    };
    let watched = |gate: (u16, u16)| distance_sq(gate, rally) <= PICKET_SKIP * PICKET_SKIP;
    state.pickets.retain(|(id, gate)| {
        land.iter().any(|unit| unit.id == *id) && gates.contains(gate) && !watched(*gate)
    });
    for &gate in &gates {
        if watched(gate) || state.pickets.iter().any(|&(_, other)| other == gate) {
            continue;
        }
        if state.picket_frame != 0 && frame.saturating_sub(state.picket_frame) < picket_frames {
            break;
        }
        let pick = land
            .iter()
            .filter(|unit| matches!(unit.kind, Kind::Infantry | Kind::Vehicle))
            .filter(|unit| !unit.deployed && Some(unit.id) != state.scout)
            .filter(|unit| {
                !state.wave.contains(&unit.id)
                    && !state.pickets.iter().any(|(id, _)| *id == unit.id)
            })
            .filter(|unit| distance_sq(unit.cell, view.base_center) <= home_radius * home_radius)
            .filter(|unit| {
                profiles
                    .get(unit.type_id)
                    .is_some_and(|p| p.cost <= picket_cost && !p.parasite && p.hits_ground())
            })
            .filter(|unit| unit_reaches(sim, profiles, unit, gate, 3))
            .min_by_key(|unit| {
                (
                    profiles.get(unit.type_id).map_or(0, |p| p.cost),
                    distance_sq(unit.cell, gate),
                    unit.id,
                )
            });
        if let Some(unit) = pick {
            log.push(format!(
                "picket {} keeps watch at the way in at {:?}",
                sim.interner().resolve(unit.type_id),
                gate
            ));
            state.pickets.push((unit.id, gate));
            state.picket_frame = frame.max(1);
        }
    }
    let posts: Vec<(u64, (u16, u16))> = state.pickets.clone();
    for (id, gate) in &posts {
        if let Some(unit) = land.iter().find(|unit| unit.id == *id) {
            let cell = reach_of(sim, profiles, unit)
                .and_then(|reach| reach_cell(sim, reach, *gate, 3))
                .unwrap_or(*gate);
            if distance_sq(unit.cell, cell) > 9 {
                if tuning.group_forces {
                    orders.attack_move(state, &[*unit], cell);
                } else {
                    orders.move_to(state, &[*unit], cell);
                }
            }
        }
    }
    posts.into_iter().map(|(id, _)| id).collect()
}

/// The units an attack leaves home as its guard (`GuardPercent=`): the
/// nearest the base, worth that share of the biggest raid lately, at most
/// `GUARD_MOST_PERCENT` of the attack.
fn keep_guard(
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
    group: &[&Own],
) -> Vec<u64> {
    if !tuning.guard
        || tuning.guard_percent <= 0
        || state.raid <= 0
        || view.frame.saturating_sub(state.raid_frame) > GUARD_FRAMES
    {
        return Vec::new();
    }
    let most = force_of(group, profiles).value * GUARD_MOST_PERCENT / 100;
    let effective_raid = if tuning.group_forces {
        let defense_radius = tuning.base_radius * 3;
        let home_defenses: Vec<&Own> = view
            .own
            .iter()
            .filter(|object| {
                object.kind == Kind::Defense
                    && distance_sq(object.cell, view.base_center)
                        <= defense_radius * defense_radius
            })
            .collect();
        (state.raid - force_of(&home_defenses, profiles).value / 2).max(0)
    } else {
        state.raid
    };
    let want = (effective_raid * i64::from(tuning.guard_percent) / 100).min(most);
    if want <= 0 {
        return Vec::new();
    }
    let mut home: Vec<&Own> = group
        .iter()
        .copied()
        .filter(|unit| unit.kind != Kind::Air)
        .collect();
    home.sort_by_key(|unit| (distance_sq(unit.cell, view.base_center), unit.id));
    let mut kept = Vec::new();
    let mut value = 0;
    for unit in home {
        if value >= want {
            break;
        }
        value += force_of(&[unit], profiles).value;
        kept.push(unit.id);
    }
    kept
}

/// Frames infantry sent into a carrier has to get in.
const BOARD_FRAMES: u32 = 900;
/// How far from a carrier, in cells, stands the infantry it takes in: at
/// home, and out with an attack, where the two must be near each other.
const BOARD_CELLS: i32 = 30;
const BOARD_NEAR: i32 = 6;
/// The least a passenger adds to the army's edge over the enemy, in
/// thousandths of that edge.
const BOARD_GAIN: i128 = 1;
/// Frames a carrier waits at home, once, for the infantry it fires with,
/// before it goes out without; and how near the rally point it waits, in
/// cells.
pub(super) const CREW_WAIT_FRAMES: u32 = 1800;
/// Frames an engineer sent on its way to a building keeps to that job
/// since its last turn, before infantry boarding may take it.
const ENGINEER_TRIP_FRAMES: u32 = 900;
const CREW_RALLY_CELLS: i32 = 6;

/// Credits of vehicles one repairer looks after, and the most repairers the
/// army keeps.
const REPAIR_VALUE: i64 = 5000;
const REPAIRERS_MOST: i64 = 3;
/// A vehicle below this percent of its health gets mended; how far a
/// repairer goes to one, in cells; and how far from a known enemy unit that
/// vehicle must stand.
const REPAIR_BELOW: i64 = 85;
const REPAIR_CELLS: i32 = 16;
const REPAIR_SAFE: i32 = 6;
/// Cells a repairer keeps behind the middle of the vehicles it follows.
const REPAIR_BEHIND: i32 = 3;

/// The profile `unit` fights with: a `Gunner=` carrier's with its gunner.
pub(crate) fn fighting_profile<'a>(profiles: &'a Profiles, unit: &Own) -> Option<&'a Profile> {
    let profile = profiles.get(unit.type_id)?;
    if profile.gunner
        && let Some(&gunner) = unit.cargo.first()
    {
        return profiles
            .part(Part::Gunner(unit.type_id, gunner))
            .or(Some(profile));
    }
    Some(profile)
}

/// Whether `unit` takes in passengers or boards to fill a seat the factories
/// build for: not while it is out with an attack.
fn can_board(state: &ArmyState, unit: &Own) -> bool {
    !out_with_attack(state, unit.id)
}

/// Whether `unit` is out with the attack under way, or on its way to it.
pub(super) fn out_with_attack(state: &ArmyState, unit: u64) -> bool {
    state.mode == Mode::Advance && (state.wave.contains(&unit) || state.relief.contains(&unit))
}

/// How far apart, in cells, `carrier` and the unit `unit` that boards it may
/// stand: near each other while either is out with an attack.
fn board_reach(state: &ArmyState, carrier: &Own, unit: &Own) -> i32 {
    if can_board(state, carrier) && can_board(state, unit) {
        BOARD_CELLS
    } else {
        BOARD_NEAR
    }
}

/// The seats left in `carrier` for passengers that fire from it: its
/// gunner's while it has none, else what an `OpenTopped=` one holds less
/// its passengers and the infantry on its way in.
fn seats_left(profile: &Profile, carrier: &Own, state: &ArmyState) -> i32 {
    let coming = state
        .boarding
        .values()
        .filter(|&&(to, _)| to == carrier.id)
        .count() as i32;
    if profile.gunner {
        i32::from(carrier.passengers == 0 && coming == 0)
    } else if profile.open_topped {
        (profile.passengers - carrier.passengers as i32 - coming).max(0)
    } else {
        0
    }
}

pub(crate) use transports::DROP_MIN_BUILDING_RATE;

pub(crate) fn lift_seats_needed(
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
) -> i64 {
    transports::lift_seats_needed(view, memory, profiles, tuning, state)
}

/// The seats free in the army's carriers at home, by carrier type: each
/// `Gunner=` carrier with its gunner's seat empty, and each seat to fire
/// from in `OpenTopped=` ones; the carriers kept for repairers left out.
pub(crate) fn free_seats(
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
) -> (Vec<InternedId>, Vec<InternedId>) {
    let mut kept = repair_need(view, profiles, tuning, state).map_or(0, |need| need.more);
    let mut gunners = Vec::new();
    let mut riders = Vec::new();
    for unit in view.army().filter(|unit| can_board(state, unit)) {
        let Some(profile) = profiles.get(unit.type_id) else {
            continue;
        };
        let left = seats_left(profile, unit, state);
        if profile.gunner && left > 0 {
            if kept > 0
                && profiles
                    .repair_kit()
                    .is_some_and(|(carrier, _, _)| carrier == unit.type_id)
            {
                kept -= 1;
                continue;
            }
            gunners.push(unit.type_id);
        } else if profile.open_topped {
            riders.extend(std::iter::repeat_n(unit.type_id, left.max(0) as usize));
        }
    }
    (gunners, riders)
}

/// The repairers the army wants (`FillCarriers=`): `Gunner=` carriers with
/// the gunner that makes them mend vehicles (an IFV with an engineer), one
/// for each `REPAIR_VALUE` credits of vehicles they mend, at most
/// `REPAIRERS_MOST`.
pub(crate) struct RepairNeed {
    pub carrier: InternedId,
    /// How many more than it has and has on the way.
    pub more: i64,
}

pub(crate) fn repair_need(
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
) -> Option<RepairNeed> {
    if !tuning.fill_carriers {
        return None;
    }
    let (carrier, _, kit) = profiles.repair_kit()?;
    let mut value: i64 = 0;
    let mut have: i64 = 0;
    for unit in view.army() {
        let Some(profile) = fighting_profile(profiles, unit) else {
            continue;
        };
        if profile.repairs() {
            have += 1;
        } else if unit.kind == Kind::Vehicle && kit.repair[profile.armor] > 0 {
            value += i64::from(profile.cost);
        }
    }
    // Gunners on their way into a carrier that make it a repairer.
    have += state
        .boarding
        .iter()
        .filter(|&(id, &(to, _))| {
            let type_of = |id: u64| {
                view.own
                    .iter()
                    .find(|unit| unit.id == id)
                    .map(|unit| unit.type_id)
            };
            type_of(*id).is_some_and(|gunner| profiles.repairs_in(carrier, gunner))
                && type_of(to) == Some(carrier)
        })
        .count() as i64;
    let wanted = (value / REPAIR_VALUE).min(REPAIRERS_MOST);
    Some(RepairNeed {
        carrier,
        more: (wanted - have).max(0),
    })
}

/// `army` with `unit` aboard `carrier`, as its gunner or firing out of it;
/// false where it does neither.
fn board(army: &mut Force, profiles: &Profiles, unit: &Own, carrier: &Own) -> bool {
    let (Some(walking), Some(carrying)) =
        (profiles.get(unit.type_id), profiles.get(carrier.type_id))
    else {
        return false;
    };
    if walking.size > carrying.size_limit.max(1) {
        return false;
    }
    if carrying.gunner {
        let gunner = Part::Gunner(carrier.type_id, unit.type_id);
        let Some(armed) = profiles.part(gunner) else {
            return false;
        };
        army.remove(Part::Plain(unit.type_id), walking, unit.hp);
        army.remove(Part::Plain(carrier.type_id), carrying, carrier.hp);
        army.add_part(gunner, armed, carried_hp(armed, carrying, carrier.hp), 100);
        true
    } else if carrying.open_topped {
        let rider = Part::Rider(carrier.type_id, unit.type_id);
        let Some(riding) = profiles.part(rider) else {
            return false;
        };
        army.remove(Part::Plain(unit.type_id), walking, unit.hp);
        army.add_part(rider, riding, carried_hp(riding, carrying, carrier.hp), 100);
        true
    } else {
        false
    }
}

/// Infantry boards the carriers it fires from (`FillCarriers=`): a Battle
/// Fortress's passengers fire out of it (`OpenTopped=`) behind its armor,
/// and an IFV's gunner sets its weapon (`Gunner=`).
///
/// First the repairers ([`repair_need`]): engineers board empty IFVs, the
/// ones farthest back first, and while none is at hand those IFVs wait for
/// one. Then, for each seat left, of the free infantry near a carrier the
/// type that adds most to the army's edge over the enemy it plans against
/// goes in, nearest first, while one adds anything: Guardian GIs where tanks
/// and aircraft come, GIs where infantry does, none where walking does more.
/// At home they walk across the base to it; out with an attack only infantry
/// close by goes in. The carrier stops for them. Returns the units on their
/// way in, which the army leaves be.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn fill_carriers(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    free: &[&Own],
    army_force: &Force,
    barracks: bool,
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    if !tuning.fill_carriers {
        state.boarding.clear();
        state.crew_wait.clear();
        return Vec::new();
    }
    // Engineers that no building waits for: none currently on a hut/tech trip
    // nor actively capturing/repairing a building.
    let engineers: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| unit.kind == Kind::Engineer && !unit.in_team && !unit.docked)
        .filter(|unit| {
            state.boarding.contains_key(&unit.id)
                || (!state.hut_trips.contains_key(&unit.id)
                    && state.orders.get(&unit.id).is_none_or(|last| {
                        !(last.kind == CAPTURE
                            && frame.saturating_sub(last.frame) < ENGINEER_TRIP_FRAMES)
                    }))
        })
        .collect();
    let pool: Vec<&Own> = free
        .iter()
        .copied()
        .chain(engineers.iter().copied())
        .collect();
    let find = |id: u64| pool.iter().copied().find(|unit| unit.id == id);
    // Who is still on its way in: free, its carrier free too and near.
    let boarding = std::mem::take(&mut state.boarding);
    state.boarding = boarding
        .into_iter()
        .filter(|&(id, (to, since))| {
            frame.saturating_sub(since) < BOARD_FRAMES
                && !orders.held(id)
                && find(id).zip(find(to)).is_some_and(|(unit, carrier)| {
                    let reach = 2 * board_reach(state, carrier, unit);
                    distance_sq(unit.cell, carrier.cell) <= reach * reach
                })
        })
        .collect();

    // The repairers first: engineers into the empty carriers farthest back.
    let mut kept: Vec<u64> = Vec::new();
    if let Some(need) = repair_need(view, profiles, tuning, state)
        && need.more > 0
    {
        let mut empty: Vec<&Own> = free
            .iter()
            .copied()
            .filter(|unit| unit.type_id == need.carrier && !unit.docked)
            .filter(|unit| {
                profiles
                    .get(unit.type_id)
                    .is_some_and(|p| seats_left(p, unit, state) > 0)
            })
            .collect();
        empty.sort_by_key(|unit| (distance_sq(unit.cell, view.base_center), unit.id));
        let mut idle: Vec<&Own> = engineers
            .iter()
            .copied()
            .filter(|unit| {
                profiles.repairs_in(need.carrier, unit.type_id)
                    && !state.boarding.contains_key(&unit.id)
            })
            .collect();
        for carrier in empty
            .into_iter()
            .take(usize::try_from(need.more).unwrap_or(0))
        {
            let nearest = idle
                .iter()
                .enumerate()
                .filter(|(_, unit)| {
                    let reach = board_reach(state, carrier, unit);
                    distance_sq(unit.cell, carrier.cell) <= reach * reach
                        && unit_reaches(sim, profiles, unit, carrier.cell, 2)
                })
                .min_by_key(|(_, unit)| (distance_sq(unit.cell, carrier.cell), unit.id))
                .map(|(index, _)| index);
            if let Some(index) = nearest {
                let engineer = idle.remove(index);
                state.boarding.insert(engineer.id, (carrier.id, frame));
                log.push(format!(
                    "{} {} boards {} {} at {:?} to mend vehicles",
                    sim.interner().resolve(engineer.type_id),
                    engineer.id,
                    sim.interner().resolve(carrier.type_id),
                    carrier.id,
                    carrier.cell
                ));
            } else {
                kept.push(carrier.id);
            }
        }
    }

    let carriers: Vec<(&Own, &Profile)> = free
        .iter()
        .copied()
        .filter(|unit| !unit.docked && !kept.contains(&unit.id))
        .filter_map(|unit| Some((unit, profiles.get(unit.type_id)?)))
        .filter(|&(unit, profile)| seats_left(profile, unit, state) > 0)
        .collect();
    if !carriers.is_empty() {
        let enemy = super::production::planning_enemy(memory, profiles, tuning, sim).whole;
        let mut crew: Vec<&Own> = free
            .iter()
            .copied()
            .filter(|unit| {
                unit.kind == Kind::Infantry
                    && !unit.deployed
                    && !unit.docked
                    && !orders.held(unit.id)
                    && !state.boarding.contains_key(&unit.id)
            })
            .collect();
        // The army as it will be with the infantry on its way in aboard.
        let mut army = army_force.clone();
        for (&id, &(to, _)) in &state.boarding {
            if let (Some(unit), Some(carrier)) = (find(id), find(to)) {
                board(&mut army, profiles, unit, carrier);
            }
        }
        let mut current = edge(&army, &enemy, profiles);
        for &(carrier, profile) in &carriers {
            let mut left = seats_left(profile, carrier, state);
            while left > 0 && !enemy.is_empty() {
                let mut near: Vec<(usize, &Own)> = crew
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, unit)| {
                        let reach = board_reach(state, carrier, unit);
                        distance_sq(unit.cell, carrier.cell) <= reach * reach
                    })
                    .collect();
                near.sort_by_key(|(_, unit)| (distance_sq(unit.cell, carrier.cell), unit.id));
                let mut tried: Vec<InternedId> = Vec::new();
                let mut best: Option<(i128, usize, Force)> = None;
                for (index, unit) in near {
                    if tried.contains(&unit.type_id) {
                        continue;
                    }
                    tried.push(unit.type_id);
                    let mut with = army.clone();
                    if !board(&mut with, profiles, unit, carrier)
                        || !unit_reaches(sim, profiles, unit, carrier.cell, 2)
                    {
                        continue;
                    }
                    let gain = edge(&with, &enemy, profiles) - current;
                    if gain * 1000 > current.max(1) * BOARD_GAIN
                        && best.as_ref().is_none_or(|(top, _, _)| gain > *top)
                    {
                        best = Some((gain, index, with));
                    }
                }
                let Some((_, index, with)) = best else {
                    break;
                };
                let unit = crew.remove(index);
                let before = current;
                army = with;
                current = edge(&army, &enemy, profiles);
                state.boarding.insert(unit.id, (carrier.id, frame));
                log.push(format!(
                    "{} {} boards {} {} at {:?}: edge {} -> {} against {}",
                    sim.interner().resolve(unit.type_id),
                    unit.id,
                    sim.interner().resolve(carrier.type_id),
                    carrier.id,
                    carrier.cell,
                    before / 1000,
                    current / 1000,
                    super::mix(sim, &enemy, 4)
                ));
                left -= 1;
            }
        }
    }
    // Each goes in, its carrier stopping for it, out of the army while it is
    // at home.
    let mut crewing = Vec::new();
    let boarding: Vec<(u64, u64)> = state
        .boarding
        .iter()
        .map(|(&id, &(to, _))| (id, to))
        .collect();
    for (id, to) in boarding {
        if let (Some(unit), Some(carrier)) = (find(id), find(to)) {
            orders.enter(state, &[unit], to);
            if !orders.held(to) {
                orders.move_to(state, &[carrier], carrier.cell);
                orders.hold(to);
            }
            crewing.push(id);
            if can_board(state, carrier) && !crewing.contains(&to) {
                crewing.push(to);
            }
        }
    }
    // A carrier with seats free waits at the rally point, once and for a
    // while, for the infantry it was built to carry, which the barracks
    // builds first ([`free_seats`]); the carriers kept for repairers wait
    // for their engineers. Out of the army meanwhile, it neither sets out
    // nor counts in the odds.
    state
        .crew_wait
        .retain(|id, _| view.own.iter().any(|unit| unit.id == *id));
    if barracks {
        for &carrier in free {
            if carrier.docked || crewing.contains(&carrier.id) || !can_board(state, carrier) {
                continue;
            }
            let Some(profile) = profiles.get(carrier.type_id) else {
                continue;
            };
            if seats_left(profile, carrier, state) <= 0 {
                continue;
            }
            let since = *state.crew_wait.entry(carrier.id).or_insert_with(|| {
                log.push(format!(
                    "{} {} waits at {:?} for its crew",
                    sim.interner().resolve(carrier.type_id),
                    carrier.id,
                    state.rally
                ));
                frame
            });
            if frame.saturating_sub(since) >= CREW_WAIT_FRAMES {
                continue;
            }
            if distance_sq(carrier.cell, state.rally) > CREW_RALLY_CELLS * CREW_RALLY_CELLS {
                orders.move_to(state, &[carrier], state.rally);
            }
            crewing.push(carrier.id);
        }
    }
    crewing
}

/// Repairers (an IFV with an engineer: [`Profile::repairs`]) keep with the
/// vehicles instead of fighting: each mends the most hurt vehicle near it
/// that it mends, away from the enemy units it knows, one repairer to a
/// vehicle; with none to mend it keeps a few cells behind the middle of the
/// army's vehicles, towards home. In a fight its short reach keeps it to
/// those that fall back. Returns the repairers.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn repair_vehicles(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&Own],
    main: &[&Own],
    log: &mut Vec<String>,
) -> Vec<u64> {
    let repairers: Vec<(&Own, &Profile)> = units
        .iter()
        .copied()
        .filter_map(|unit| {
            Some((
                unit,
                fighting_profile(profiles, unit).filter(|p| p.repairs())?,
            ))
        })
        .collect();
    if repairers.is_empty() {
        return Vec::new();
    }
    let vehicles: Vec<&Own> = units
        .iter()
        .copied()
        .filter(|unit| unit.kind == Kind::Vehicle)
        .filter(|unit| !repairers.iter().any(|(repairer, _)| repairer.id == unit.id))
        .collect();
    // The vehicles out with the attack, else the army's.
    let mut front: Vec<&Own> = main
        .iter()
        .copied()
        .filter(|unit| unit.kind == Kind::Vehicle)
        .filter(|unit| !repairers.iter().any(|(repairer, _)| repairer.id == unit.id))
        .collect();
    if state.mode == Mode::Advance && front.iter().any(|unit| state.wave.contains(&unit.id)) {
        front.retain(|unit| state.wave.contains(&unit.id));
    }
    let middle = centroid(&front).or_else(|| centroid(&vehicles));
    let behind = middle.map(|cell| toward(cell, state.rally, REPAIR_BEHIND));
    let safe = |cell: (u16, u16)| {
        !view.seen.iter().any(|enemy| {
            enemy.kind.fights() && distance_sq(enemy.cell, cell) <= REPAIR_SAFE * REPAIR_SAFE
        })
    };
    let mut mended: Vec<u64> = Vec::new();
    for (repairer, kit) in &repairers {
        let hurt = vehicles
            .iter()
            .copied()
            .filter(|unit| !mended.contains(&unit.id))
            .filter(|unit| distance_sq(unit.cell, repairer.cell) <= REPAIR_CELLS * REPAIR_CELLS)
            .filter_map(|unit| {
                let profile = profiles.get(unit.type_id)?;
                let missing = i64::from(profile.hp - unit.hp.clamp(0, profile.hp));
                (kit.repair[profile.armor] > 0
                    && i64::from(unit.hp) * 100 < i64::from(profile.hp) * REPAIR_BELOW
                    && safe(unit.cell))
                .then(|| {
                    (
                        missing * i64::from(profile.cost) / i64::from(profile.hp.max(1)),
                        unit,
                    )
                })
            })
            .max_by_key(|&(worth, unit)| {
                (
                    worth,
                    std::cmp::Reverse(distance_sq(unit.cell, repairer.cell)),
                    unit.id,
                )
            });
        if let Some((_, vehicle)) = hurt {
            mended.push(vehicle.id);
            if state
                .orders
                .get(&repairer.id)
                .is_none_or(|last| last.target != vehicle.id)
            {
                log.push(format!(
                    "{} {} mends {} {} at {:?} ({} of {})",
                    sim.interner().resolve(repairer.type_id),
                    repairer.id,
                    sim.interner().resolve(vehicle.type_id),
                    vehicle.id,
                    vehicle.cell,
                    vehicle.hp,
                    profiles.get(vehicle.type_id).map_or(0, |p| p.hp)
                ));
            }
            orders.issue_attack(state, &[*repairer], vehicle.id);
        } else if let Some(spot) = behind
            && distance_sq(repairer.cell, spot) > 9
        {
            orders.move_to(state, &[*repairer], spot);
        }
    }
    repairers.iter().map(|(repairer, _)| repairer.id).collect()
}

/// Infantry that fights better deployed (a GI against anything, a Guardian
/// GI against vehicles and aircraft) deploys where an enemy its deployed
/// weapon hurts more is in reach, and holds there while one is: the army's
/// orders pass it by meanwhile. With no such enemy near it takes its orders
/// again, and an order to move on undeploys it. A retreat takes all of it.
fn deploy_infantry(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    log: &mut Vec<String>,
) {
    if state.mode == Mode::Retreat {
        return;
    }
    let mut deploying: BTreeMap<InternedId, usize> = BTreeMap::new();
    let mut place = None;
    let scout = state.scout;
    let boarding: Vec<u64> = state.boarding.keys().copied().collect();
    let drop_boarding: Vec<u64> = state
        .drops
        .iter()
        .filter(|drop| matches!(drop.leg, Leg::Boarding | Leg::Ready))
        .flat_map(|drop| drop.passengers.iter().copied())
        .collect();
    // The carriers at home that wait for their crew ([`fill_carriers`]).
    let waiting: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| {
            state
                .crew_wait
                .get(&unit.id)
                .is_some_and(|&since| view.frame.saturating_sub(since) < CREW_WAIT_FRAMES)
                && profiles
                    .get(unit.type_id)
                    .is_some_and(|profile| seats_left(profile, unit, state) > 0)
        })
        .collect();
    for unit in view.own.iter().filter(|unit| {
        unit.kind == Kind::Infantry
            && !unit.in_team
            && !unit.docked
            && Some(unit.id) != scout
            && !boarding.contains(&unit.id)
            && !drop_boarding.contains(&unit.id)
    }) {
        let Some(profile) = profiles.get(unit.type_id).filter(|profile| profile.deploys) else {
            continue;
        };
        // Infantry a carrier near it waits for boards instead.
        if !unit.deployed
            && waiting.iter().any(|carrier| {
                distance_sq(carrier.cell, unit.cell) <= BOARD_CELLS * BOARD_CELLS
                    && profiles
                        .part(Part::Gunner(carrier.type_id, unit.type_id))
                        .or_else(|| profiles.part(Part::Rider(carrier.type_id, unit.type_id)))
                        .is_some()
            })
        {
            continue;
        }
        let reach = profile.deployed_range + 1;
        let is_raider = state.raiders.contains_key(&unit.id);
        let in_reach = view.seen.iter().any(|enemy| {
            let r = if enemy.kind == Kind::Building { profile.deployed_range } else { reach };
            (enemy.kind.fights()
                || enemy.kind == Kind::Defense
                || (is_raider && enemy.kind == Kind::Building))
                && distance_sq(enemy.cell, unit.cell) <= r * r
                && !deck_between(sim, (unit.cell, unit.on_bridge), (enemy.cell, enemy.on_bridge))
                && profiles
                    .get(enemy.type_id)
                    .is_some_and(|their| profile.deploy_gain(their) > 0)
        });
        if !in_reach {
            continue;
        }
        orders.hold(unit.id);
        if !unit.deployed {
            orders.deploy(state, unit);
            *deploying.entry(unit.type_id).or_default() += 1;
            place.get_or_insert(unit.cell);
        }
    }
    if let Some(place) = place {
        let mix: Vec<String> = deploying
            .iter()
            .map(|(type_id, count)| format!("{}x{}", count, sim.interner().resolve(*type_id)))
            .collect();
        log.push(format!(
            "deploys {} near {:?}: enemies its deployed weapons hurt more are in reach",
            mix.join(","),
            place
        ));
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "army_tests.rs"]
mod tests;
