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

pub(crate) mod island_ore;
pub(crate) mod evacuation;
pub(super) mod fields;
mod transports;
pub(super) use transports::receive_landing;
pub(crate) mod tech_rides;
use transports::{DROP_FAIL_CELLS, DROP_FAIL_FRAMES, air_drops, ferry};
mod jet_repair;
pub(super) mod air_pass;
mod sorties;
mod strikes;
mod drone_run;
mod control_screen;
pub(super) mod fire_team;
pub(super) mod shipyard;
mod support;
pub(crate) use strikes::{AIR_LESSON_HOLD, air_marks, coastal_raid};
pub(crate) mod counterbattery;
use strikes::{hold_drones, hunt_with_drones, lead_navy, note_strike_losses, strike_air};
mod bridges;
mod claims;
pub(crate) mod pickups;
mod cooperation;
mod formation;
mod tasks;
mod lifecycle;
use crate::sim::commander_state::{CRUSH_MOVE, Duty};
mod fronts;
pub(super) mod oil_post;
mod primary;
#[cfg(all(test, tests_sim_commander))]
use formation::gather;
use formation::{choose_target, gather_with_team, propose_front};
pub(crate) mod expand;
pub(super) mod sniper;
pub(super) mod gunner_cover;
pub(super) mod specialists;
mod kite;
mod home_guard;
pub(super) mod line_guard;
pub(crate) use home_guard::air_raid;
use home_guard::{post_air_guard, post_air_guard_ships};
pub(super) mod last_stand;
mod bio_reactors;
pub(super) mod mutation;
pub(crate) use bio_reactors::{fill_bio_reactors, on_the_way, train_for_power};
mod liquidation;
pub(super) mod strategy;
mod objective;
mod intercept;
mod escorts;
mod lift;
mod jobs;
mod orders;
pub(crate) use orders::Orders;
pub(crate) mod obstacles;
pub(super) mod recovery;
pub(super) mod salvage;
mod shore;
pub(crate) mod reach;
pub(crate) mod spy_watch;
pub(crate) mod rewards;
mod staging;
pub(crate) mod insertion;
pub(crate) mod captured_sites;
mod superweapons;
pub(crate) use superweapons::sphere_eta;
pub(super) mod tactics;
pub(crate) use obstacles::StructureAvoidance;
pub(crate) use bridges::{blew, hut_given_up, usable_hut};
#[cfg(all(test, tests_sim_commander))]
use bridges::{HUT_SHUN_FRAMES, HUT_STALL_FRAMES, follow_hut_trips};
use bridges::{blow_bridges, engineers};

use super::Dice;
use super::team::TeamBrief;
use super::groups::{self, EnemyGroup, Hunt};
use super::model::{
    Force, Kind, Part, Profile, Profiles, TechSite, distance_sq, edge, isqrt, ratio, toward,
};
use super::route::{self, Dangers, Way};
use super::view::{Memory, Own, Seen, View};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
#[cfg(all(test, tests_sim_commander))]
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::ext_modules::module_claims;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::pathfinding::zone::{ZONE_INVALID, ZoneGrid, ZoneId, ZoneMap};
use crate::sim::world::Simulation;

pub(crate) use crate::sim::commander_state::{
    ArmyState, AttackRecord, Drop, HutTrip, LastOrder, Leg, Mode, Repulse, Trip,
};
// Enemies destroyed this close to an attack's middle count as its
// progress, as they do for kill credit (`commander_bridge`).
use crate::sim::commander_state::{Approach, PROGRESS_CELLS, TeamPosture, TeamReport, TeamRole};

// Shared by the fleet planner and recovery. This is a formation order,
// even while a ship at its station is in AreaGuard.
const WAIT_FOR_FLEET: u8 = 32;

const MOVE: u8 = 1;
const ATTACK_MOVE: u8 = 2;
const ATTACK: u8 = 3;
const CAPTURE: u8 = 4;
pub(super) const ENTER: u8 = 5;
const DEPLOY: u8 = 6;
const FIRE_CELL: u8 = 7;
const DEPLOY_MCV: u8 = 8;
// 9 was a Construction Yard's pack-up, which the game takes only from a
// human's house: VERA AI never orders it.
const PLANT_C4: u8 = 10;
pub(super) const SIEGE_IDLE: u8 = 11;
pub(super) const GUARD_AREA: u8 = 12;
pub(super) const WATCH_MOVE: u8 = 13;
pub(super) const STRIKE_ATTACK: u8 = 14;
pub(super) const STRIKE_MOVE: u8 = 15;
pub(super) const TEAM_RELIEF: u8 = 16;
// Values 26 and 27 are reserved for mutation orders in commander_state.
const INTERCEPT: u8 = 28;
const WITHDRAW: u8 = 29;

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
const WATCH_CHEAP_COST: i32 = 300;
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
/// The frames a strike stays within reach of the anti-air around its
/// target.
const STRIKE_EXPOSURE_FRAMES: i64 = 150;

/// Fresh units this close to the wave join it.
const JOIN_CELLS: i32 = 12;

/// An attack that neither breaks anything nor comes closer to its target
/// for `STALL_FRAMES` leaves that target be for `AVOID_FRAMES`.
const STALL_FRAMES: u32 = 2400;
const AVOID_FRAMES: u32 = 4500;
/// The longest a building it cannot see is left be (`RecheckTargets=`).
const RECHECK_AVOID_MOST: u32 = 18000;

/// How long a building it went for and could not see is left be
/// (`RecheckTargets=`): as long as it has gone unseen, at least
/// `AVOID_FRAMES` and at most `RECHECK_AVOID_MOST`. A building it keeps
/// failing to see, such as one broken out of its sight, is left be longer
/// each time.
fn leave_be_frames(unseen: u32) -> u32 {
    unseen.clamp(AVOID_FRAMES, RECHECK_AVOID_MOST)
}

/// Whether `id` is a building it leaves be a while and does not see now
/// (`RecheckTargets=`): its ships, transports and drops skip it. One in sight
/// they go for: it stands there, whether it was left be for once going
/// unseen or for stalling the land army, which leaves it to them.
fn left_be_unseen(view: &View, state: &ArmyState, id: u64) -> bool {
    view.contact(id).is_none() && state.avoid.iter().any(|&(avoided, _)| avoided == id)
}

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

/// The orders of one think.
fn cell_key(cell: (u16, u16)) -> u64 {
    (1 << 40) | (u64::from(cell.0) << 16) | u64::from(cell.1)
}

fn decode_cell_key(key: u64) -> (u16, u16) {
    (((key >> 16) & 0xFFFF) as u16, (key & 0xFFFF) as u16)
}

/// A routine regroup or a change of scout route can wait for a recent
/// move to finish. Defense and retreat orders always take precedence.
fn keep_heading(state: &ArmyState, unit: &Own, next: (u16, u16), frame: u32) -> bool {
    let Some(last) = state.orders.get(&unit.id) else {
        return false;
    };
    if !matches!(last.kind, MOVE | ATTACK_MOVE | TEAM_RELIEF)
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
    state: &ArmyState,
    advancing: bool,
) -> Option<(u16, u16)> {
    let bulk = centroid(group)?;
    let step = state.step;
    if !advancing || group.len() < 4 || distance_sq(bulk, step) <= 24 * 24 {
        return Some(bulk);
    }
    // A group at a ramp must be able to lead the ground column. Fliers
    // can reach a turn from either side of a cliff without using the ramp.
    let grounded = |unit: &Own| unit.kind != Kind::Air && !unit.airborne;
    let ground_route = !state.route.is_empty() && group.iter().any(|unit| grounded(unit));
    let near: Vec<_> = group
        .iter()
        .copied()
        .filter(|u| (!ground_route || grounded(u)) && distance_sq(u.cell, step) <= 20 * 20)
        .collect();
    if near.len() >= 3
        && near.len() * 4 >= group.len()
        && let Some(front) = centroid(&near)
        // On a detour the next turn can lead away from the objective. When
        // the middle is empty, follow the column at the step instead of
        // measuring progress from the gap between two groups.
        && (distance_sq(front, state.target_cell) < distance_sq(bulk, state.target_cell)
            || (!state.route.is_empty()
                && group.iter().all(|u| distance_sq(u.cell, bulk) > 20 * 20)))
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
    reach_in_grid(sim.zone_grid()?, profiles, unit)
}

fn reach_in_grid(grid: &ZoneGrid, profiles: &Profiles, unit: &Own) -> Option<Reach> {
    let zone = profiles.get(unit.type_id)?.zone;
    if zone == MovementZone::Fly {
        return None;
    }
    let map = grid.map_for(zone)?;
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

/// Whether a ground unit near `from` can reach within 6 cells of `to`.
/// Falls back to `true` when no zone grid is built (e.g. minimal unit tests).
pub(crate) fn ground_connected(sim: &Simulation, from: (u16, u16), to: (u16, u16)) -> bool {
    if sim.zone_grid().is_none() {
        return true;
    }
    let start = reach_at(sim, MovementZone::Normal, from)
        .or_else(|| {
            zone_cell(sim, MovementZone::Normal, from)
                .and_then(|cell| reach_at(sim, MovementZone::Normal, cell))
        });
    start.is_some_and(|reach| reaches(sim, reach, to, 6))
}

/// A cell of `zone` near `around`, for a unit of that zone to start from.
pub(super) fn zone_cell(sim: &Simulation, zone: MovementZone, around: (u16, u16)) -> Option<(u16, u16)> {
    zone_cell_near(sim.zone_grid()?.map_for(zone)?, around)
}

fn zone_cell_near(map: &ZoneMap, around: (u16, u16)) -> Option<(u16, u16)> {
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
    /// Estimated value of powered defenses disabled by this attack.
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
#[inline]
fn building_worth(profiles: &Profiles, type_id: InternedId) -> i64 {
    profiles.get(type_id).map_or(0, |p| p.building_worth)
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

/// All the threats an attacking army may meet. One list serves every
/// route it considers. The sum includes each report at a cell, even
/// when several forces share the same position.
struct RouteThreats(Vec<((u16, u16), i64)>);

impl RouteThreats {
    fn read(
        memory: &Memory,
        profiles: &Profiles,
        avoid_armies_at: Option<u32>,
        repulses: &[Repulse],
    ) -> Self {
        use super::model::unit_value;
        let mut sites = Vec::new();
        for object in memory.objects.values() {
            let Some(profile) = profiles.get(object.type_id) else {
                continue;
            };
            let value = |cargo| unit_value(profiles, object.type_id, object.hp, cargo);
            if profile.kind == Kind::Defense {
                sites.push((object.cell, value(&[])));
            } else if super::view::is_garrisoned(object, profile) {
                sites.push((object.cell, value(&object.cargo)));
            }
            if !object.building
                && !object.lost
                && avoid_armies_at
                    .is_some_and(|frame| frame.saturating_sub(object.seen) <= SHUN_FRAMES)
                && profile.kind.fights()
                && !profile.airport_bound
            {
                sites.push((object.cell, value(&[])));
            }
        }
        for repulse in repulses {
            let losses = repulse
                .enemy
                .iter()
                .map(|&(ty, hp)| unit_value(profiles, ty, hp, &[]))
                .sum();
            sites.push((repulse.cell, losses));
        }
        sites.sort_unstable_by_key(|&((x, _), _)| x);
        Self(sites)
    }

    fn along(&self, from: (u16, u16), to: (u16, u16), radius: i32) -> i64 {
        // The whole-cell projection always falls between the endpoints
        // in each axis. Only check distances inside that expanded box.
        let pad = u16::try_from(radius.unsigned_abs()).unwrap_or(u16::MAX);
        let bounds = |a: u16, b: u16| a.min(b).saturating_sub(pad)..=a.max(b).saturating_add(pad);
        let x = bounds(from.0, to.0);
        let y = bounds(from.1, to.1);
        let lo = self.0.partition_point(|&((px, _), _)| px < *x.start());
        let hi = self.0.partition_point(|&((px, _), _)| px <= *x.end());
        let r2 = radius.saturating_mul(radius);
        self.0[lo..hi]
            .iter()
            .filter(|&&(cell, _)| y.contains(&cell.1) && distance_to_way_sq(cell, from, to) <= r2)
            .map(|&(_, value)| value)
            .sum()
    }
}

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
/// With `ClaimEachGarrison=` the order is [`claims::claim_order`]'s.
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
    if tuning.next_gen && state.mode == Mode::Retreat {
        return Vec::new();
    }
    let reach = tuning.base_radius + MANNED_REACH;
    let bunkers = if tuning.claim_each_garrison {
        // Empty civilian buildings on the approaches are often beyond
        // the construction radius. Keep the existing infantry budget.
        let search = if tuning.next_gen { reach.saturating_mul(3) } else { reach };
        let sites = claims::sites(sim, rules, view, profiles, state, search);
        claims::claim_order(&sites)
            .into_iter()
            .filter_map(|(index, free)| {
                let site = &sites[index];
                Some((sim.entities().get(site.id)?, site.cell, free))
            })
            .collect()
    } else {
        unclaimed_order(sim, view, profiles, reach)
    };
    // A site may fall off the shortlist as the base center changes or a
    // patrol approaches. Check the live trip before releasing its passenger.
    let continuing = |u: &Own, id| tuning.next_gen && tuning.claim_each_garrison
        && u.kind == Kind::Infantry && u.mission == Some(MissionType::Capture)
        && state.mode != Mode::Retreat
        && crate::sim::commander_bridge::occupant_can_enter(sim, rules, id, u.id)
        && sim.entities().get(id).is_some_and(|b| {
            let cell = (b.position.rx(), b.position.ry());
            distance_sq(u.cell, cell) <= 6 * 6 || !claims::under_fire(view, profiles, u, cell)
        });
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
            && (frame.saturating_sub(order.frame) < MAN_FRAMES
                && bunkers.iter().any(|(bunker, _, _)| bunker.stable_id() == order.target)
                || frame.saturating_sub(order.frame) < MAN_FRAMES * 3
                    && continuing(unit, order.target))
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
                    && (!tuning.next_gen || (!out_with_attack(state, unit.id)
                        && unit.mission != Some(MissionType::Attack)
                        && (distance_sq(cell, view.base_center) <= reach * reach
                            || !claims::under_fire(view, profiles, unit, cell))))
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
            if tuning.next_gen { orders.hold(unit.id); }
        }
    }
    // Those already on their way keep going.
    for (&bunker, units) in &coming {
        for unit in units {
            let started = state.orders[&unit.id].frame;
            orders.capture(state, unit, bunker);
            if tuning.next_gen {
                if let Some(order) = state.orders.get_mut(&unit.id) {
                    order.frame = started;
                }
                orders.hold(unit.id);
            }
        }
    }
    sent
}

/// The garrisons to man without `ClaimEachGarrison=`: its own first, in the
/// view's order, then the empty civilian buildings it sees, nearest first;
/// each with the infantry it still takes, one claimer for a civilian one.
fn unclaimed_order<'a>(
    sim: &'a Simulation,
    view: &View,
    profiles: &Profiles,
    reach: i32,
) -> Vec<(&'a crate::sim::game_entity::GameEntity, (u16, u16), usize)> {
    let own_sites = view
        .own
        .iter()
        .filter(|object| object.kind.building())
        .map(|object| (object.id, object.cell));
    own_sites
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
        .collect()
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
    let spend = |amount: i64| amount * i64::from(tuning.enemy_spend_percent) / 100;
    let known = |units_only: bool| {
        let cost: i64 = memory
            .objects
            .values()
            .filter(|object| !units_only || !object.building)
            .filter_map(|object| profiles.get(object.type_id))
            .map(|profile| i64::from(profile.cost))
            .sum();
        let destroyed = if units_only {
            memory.destroyed_units
        } else {
            memory.destroyed
        };
        (cost + destroyed) / enemies
    };
    let estimate = || (spend(spent) - known(false)).max(0) * HIDDEN_FIGHT_PERCENT / 100;
    let hidden = if tuning.smart_macro {
        let own_army = super::production::own_force(view, profiles).value;
        let ceiling = if memory.objects.values().any(|object| object.building) {
            (own_army * 35 / 100).min(4000)
        } else {
            spend(own_army)
        };
        // Full-map reports often account for the entire estimate.
        if enemy_units.value >= ceiling {
            return Force::default();
        }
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
        estimate()
            .max(opening_floor)
            .min(ceiling - enemy_units.value)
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
        (start_army + spend((spent - buildings).max(0)) - known(true)).max(0)
    } else {
        estimate()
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
    let from = way_start(sim, units, from);
    army_way_with_fire(
        sim, dangers, &fire, force.hp, group_reach(sim, profiles, units), from, to,
    )
}

/// Where the way of `units` around `center` starts: at a unit, on the level
/// most of them stand on. Their middle can be on a cliff none of them is on,
/// and a way from there leads where they cannot follow.
fn way_start(sim: &Simulation, units: &[&Own], center: (u16, u16)) -> (u16, u16) {
    let level = |unit: &Own| {
        let cell = sim.path_grid()?.cell(unit.cell.0, unit.cell.1)?;
        Some(if unit.on_bridge {
            i16::from(cell.bridge_deck_level)
        } else {
            cell.signed_level()
        })
    };
    let walkers = || units.iter().filter(|unit| unit.kind != Kind::Air);
    let mut counts: BTreeMap<Option<i16>, usize> = BTreeMap::new();
    for unit in walkers() {
        *counts.entry(level(unit)).or_default() += 1;
    }
    let most = counts.iter().max_by_key(|&(_, &count)| count).map(|(&level, _)| level);
    walkers()
        .filter(|unit| Some(level(unit)) == most)
        .min_by_key(|unit| (distance_sq(unit.cell, center), unit.id))
        .map_or(center, |unit| unit.cell)
}

fn army_way_with_fire(
    sim: &Simulation,
    dangers: &Dangers,
    fire: &[i64],
    hp: i64,
    reach: Option<Reach>,
    from: (u16, u16),
    to: (u16, u16),
) -> Option<Way> {
    route::army(sim, dangers, fire, hp, reach, from, to)
}

// An in-progress leg already paid for its heading. A new turn must
// save more than two cells plus one sixth of the remaining trip.
fn change_course(from: (u16, u16), old: (u16, u16), new: (u16, u16), goal: (u16, u16)) -> bool {
    let cost = |via| isqrt(distance_sq(from, via)) + isqrt(distance_sq(via, goal));
    let remaining = cost(old);
    cost(new) + 2 + remaining / 6 < remaining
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
    adapt: bool,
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
    let mut coming: Vec<Alarm<'a>> = groups::approaching(view, groups, &raiding, adapt.then_some(profiles))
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

/// [`think_keeping`] with nothing kept from an earlier think.
#[cfg(all(test, tests_sim_commander))]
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
    let _ = think_keeping(
        sim,
        rules,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        destroyed_at,
        dice,
        &mut reach::Memo::default(),
        &mut Dangers::default(),
        None,
        log,
    );
}

/// Keep the same two-person limit in the production plan and in the field.
pub(super) const CHARGERS_PER_BUILDING: usize = 2;

pub(super) fn charge_defenses(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    for coil in view.own.iter().filter(|u| {
        u.kind.building() && profiles.get(u.type_id).is_some_and(|p| p.overpowerable)
    }) {
        let mut nearby: Vec<_> = view.army().filter(|u| {
            u.kind == Kind::Infantry && !orders.held(u.id) && !u.docked
                && !u.deployed && !u.deploy_transitioning
                && distance_sq(u.cell, coil.cell) <= 24 * 24
                && profiles.get(u.type_id).is_some_and(|p| p.charges_buildings)
                && !state.boarding.contains_key(&u.id)
                && !state.trips.iter().any(|trip| trip.passengers.contains(&u.id))
                && !state.drops.iter().any(|drop| drop.passengers.contains(&u.id))
                && sim.entities().get(u.id).is_some_and(|unit| unit.module_weapon(1).is_none())
                && reachable_near(sim, MovementZone::Infantry, u.cell, coil.cell, 2).is_some()
        }).collect();
        nearby.sort_by_key(|u| (distance_sq(u.cell, coil.cell), u.id));
        nearby.truncate(CHARGERS_PER_BUILDING);
        orders.issue_attack(state, &nearby, coil.id);
        for u in nearby {
            orders.hold(u.id);
        }
    }
}

/// One think of the army; `memo` is what it keeps of its land reach from
/// one think to the next, never saved. Returns what it
/// learned of its land way (for the production plan) and, when coordinated by
/// an active alliance (`team_brief.is_some()`), this house's fair-play
/// [`TeamReport`].
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(crate) fn think_keeping(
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
    memo: &mut reach::Memo,
    dangers_buf: &mut Dangers,
    team_brief: Option<TeamBrief>,
    log: &mut Vec<String>,
) -> (reach::Outlook, Option<TeamReport>) {
    let frame = view.frame;
    let mut outlook = reach::Outlook::default();
    prepare_flanks(state, tuning);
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
    // Strike aircraft lost since the last think mark where (`AirLessons=`).
    if tuning.next_gen {
        air_pass::observe(view, profiles, state, |pilot, target| {
            sim.projectiles().iter().any(|(_, p)| {
                p.source_id() == pilot && p.target().object_id() == Some(target)
            })
        });
    }
    note_strike_losses(view, memory, tuning, state, log);
    state.orders.retain(|id, last| view.unit(*id).is_some_and(|u| {
        last.kind != CRUSH_MOVE || intercept::active_crush(u, last, frame)
    }));
    // A queued expansion vehicle gets first pick of unassigned landing
    // craft. A shuttle already boarding an engineer stays with that crew.
    let mut transports: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| unit.kind == Kind::Transport && !unit.in_team && !orders.held(unit.id))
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
    if !tuning.turtle && tuning.early_expansion_enabled()
        && let Some(ship) = island_ore::reserve(
            sim, rules, view, memory, profiles, state, orders, &transports,
        )
    {
        orders.hold(ship);
    }
    if tuning.next_gen && !tuning.turtle {
        if let Some(reserved) = island_ore::retrieve(sim,rules,view,profiles,state,orders,&transports) {
            transports.retain(|ship|ship.id!=reserved);
        }
        tech_rides::manage_tech_ride(sim, rules, view, profiles, state, orders);
    }
    state.avoid.retain(|&(_, until)| frame < until);
    state.stalled.retain(|id| memory.objects.contains_key(id));
    state
        .unreachable
        .retain(|id| memory.objects.contains_key(id));
    let mut resting = if tuning.next_gen {
        orders.during(Duty::Service, |orders| recovery::pull_back(sim, rules, view, profiles, state, orders))
    } else {
        BTreeSet::new()
    };
    if tuning.next_gen && !tuning.turtle {
        evacuation::spread(sim, rules, view, profiles, state, orders, &mut resting);
    }
    let mut pickups_left = Vec::new();
    if tuning.next_gen && !tuning.turtle {
        pickups_left = pickups::live(sim, rules);
        pickups::collect_assigned(sim,rules,view,profiles,state,orders,&mut resting,&mut pickups_left);
    }
    let posts = sim.houses().get(&view.owner).filter(|_| tuning.next_gen).and_then(|house| {
        crate::sim::commander_bridge::IncomePosts::read(sim.entities(), sim.interner(), rules, house)
    });
    if tuning.next_gen {
        oil_post::intercept(sim, view, profiles, state, orders, &mut resting);
        if !tuning.turtle {
            tech_rides::secure_power(sim,rules,view,profiles,state,orders,&mut resting);
        }
    }
    if let Some(posts) = &posts {
        oil_post::defend(sim, view, profiles, posts, state, orders, &mut resting);
    }
    if tuning.next_gen {
        if tuning.crew_plan && tuning.fill_carriers {
            gunner_cover::respond(sim, rules, view, profiles, state, orders, &mut resting);
        }
        lift::release(sim,rules,view,profiles,state,orders);
        charge_defenses(sim, view, profiles, state, orders);
    }
    if tuning.next_gen && tuning.deploy_infantry {
        fields::guard(sim, rules, view, profiles, state, orders, &mut resting);
    }
    if tuning.deploy_infantry {
        deploy_infantry(sim, rules, view, profiles, tuning, state, orders, log);
    }
    if tuning.next_gen && !tuning.turtle && state.mode != Mode::Retreat {
        control_screen::screen(sim, rules, view, profiles, state, orders, &mut resting);
    }
    if tuning.next_gen && state.mode != Mode::Retreat {
        orders.during(Duty::Evade, |orders| sniper::kite(sim, view, profiles, state, orders));
    }
    if tuning.next_gen && !tuning.turtle {
        orders.during(Duty::Engage, |orders| specialists::act(sim, rules, view, profiles, state, orders, &mut resting));
    }
    if tuning.next_gen && tuning.kite_air {
        orders.during(Duty::Evade, |orders| kite::evade_naval_aa(sim, view, profiles, state, orders));
    }
    if tuning.kite_air {
        orders.during(Duty::Evade, |orders| kite::kite_air(sim, tuning.next_gen, view, profiles, state, orders, log));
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
    let dangers = if tuning.routes {
        dangers_buf.rebuild(view, memory, profiles, &state.repulses);
        Some(&*dangers_buf)
    } else {
        None
    };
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
    let shuttle = state.tech_ride.map(|r| r.carrier);
    let mut walkers = Vec::new();
    let mut fliers = Vec::new();
    let mut naval = Vec::new();
    let mut strike = Vec::new();
    for unit in view.army() {
        if line_guard::enabled(tuning) && orders.held(unit.id)
            && profiles.get(unit.type_id).is_some_and(line_guard::guard)
        {
            continue;
        }
        // A charging crew cannot also board a transport this turn.
        if resting.contains(&unit.id)
            || insertion::reserved(state, unit.id)
            || tuning.next_gen && !tuning.turtle && unit.kind == Kind::Infantry
                && (state.raiders.contains_key(&unit.id)
                    || state.drops.iter().any(|d| d.leg == Leg::Landing && d.passengers.contains(&unit.id)))
            || (orders.held(unit.id) && profiles.get(unit.type_id).is_some_and(|p| p.charges_buildings))
        {
            continue;
        }
        match unit.kind {
            Kind::Infantry | Kind::Vehicle if shuttle != Some(unit.id) => {
                if tuning.next_gen && state.mode != Mode::Retreat
                    && !unit.deployed && !unit.deploy_transitioning && !orders.held(unit.id)
                    && let Some(id) = sim.entities().attack_target_of(unit.id).and_then(|t| t.object_id())
                    && let Some(enemy) = view.contact(id)
                    && tasks::engaged(sim, state, profiles, unit, enemy, view.frame)
                {
                    orders.sustain(unit.id);
                }
                walkers.push(unit);
            }
            Kind::Air if airport_bound(profiles, unit) => strike.push(unit),
            Kind::Air => fliers.push(unit),
            Kind::Naval => naval.push(unit),
            _ => {}
        }
    }
    let mut forming = BTreeSet::new();
    let mut crew_posts = BTreeSet::new();
    if tuning.next_gen && tuning.fill_carriers && tuning.crew_plan {
        for &unit in &walkers {
            if !can_board(state, unit) || !profiles.get(unit.type_id).is_some_and(fire_team::carrier) {
                continue;
            }
            if fire_team::waiting(sim, rules, profiles, unit) {
                forming.insert(unit.id);
                if !orders.held(unit.id)
                    && let Some(at) = fire_team::meet_crew(sim, profiles, view, state, orders, unit, &crew_posts)
                    && orders.reserve(unit.id, Duty::Crew)
                {
                    crew_posts.insert(at);
                    orders.during(Duty::Crew, |o| o.move_to_exact(state, unit, at));
                    orders.hold(unit.id);
                    continue;
                }
                if !orders.held(unit.id) && orders.reserve(unit.id, Duty::Crew)
                    && !unit.docked && (unit.mission == Some(MissionType::Attack) || orders.firing(unit.id))
                {
                    // The hull may already have a live target when its crew
                    // first claims it. Stop that attack before boarding.
                    orders.during(Duty::Crew, |o| o.push([Command::Stop { entity_id: unit.id }]));
                    state.orders.remove(&unit.id);
                    orders.hold(unit.id);
                }
                state.crew_wait.entry(unit.id).or_insert(view.frame);
            } else {
                state.crew_wait.remove(&unit.id);
            }
        }
    }
    if tuning.next_gen {
        // Local orders hold the unit for this think. Keep it in the
        // column so the last vehicle firing does not end the advance.
        for &unit in &walkers {
            if forming.contains(&unit.id) { continue; }
            if !fire_team::overrun(sim, rules, view, profiles, state, orders, unit) {
                fire_team::position::fight(sim, view, profiles, state, orders, unit);
            }
        }
    }
    // Hold both ends of an accepted boarding trip out of routine drafts.
    // Recovery, evasion and scripted teams already had first choice.
    let mut assembling = Vec::new();
    if tuning.fill_carriers && state.mode != Mode::Retreat {
        let reserved = fire_team::assemble(sim, rules, profiles, state, orders, &walkers, view, memory, tuning);
        walkers.retain(|unit| {
            if reserved.contains(&unit.id) || forming.contains(&unit.id) {
                assembling.push(*unit);
                false
            } else {
                true
            }
        });
    } else if !forming.is_empty() {
        // No boarding trips during withdrawal. Keep unfinished vehicles
        // out of the emergency defense pool as well.
        walkers.retain(|unit| !forming.contains(&unit.id));
    }
    // Prefer a delivered vehicle over a future one. Real danger releases
    // the home reserve, as does suspending or cancelling the factory job.
    if let Some(plan) = fire_team::muster::pending(sim, rules, profiles, view, state, tuning) {
        let meeting = fire_team::muster::factory(sim, profiles, view);
        walkers.retain(|u| {
            if plan.soldiers.contains(&u.id) && !orders.held(u.id) && !orders.firing(u.id)
                && !view.contacts().any(|e| distance_sq(e.cell,u.cell) <= 100)
                && orders.reserve(u.id, Duty::Crew)
            {
                // Approach from the barracks side and leave the exit clear.
                if let Some(site) = meeting
                    && distance_sq(site, u.cell) > 6 * 6
                    && distance_sq(site, u.cell) <= BOARD_CELLS * BOARD_CELLS
                {
                    let at = toward(site, u.cell, 4);
                    if !orders.blocks_ground_cell(at, true)
                        && !view.contacts().any(|e| distance_to_way_sq(e.cell, u.cell, at) <= 100)
                        && unit_reaches(sim, profiles, u, at, 0)
                    {
                        orders.during(Duty::Crew, |o| o.move_to(state, &[u], at));
                    }
                }
                orders.hold(u.id);
                return false;
            }
            true
        });
    }
    let (enemy_units, enemy_defenses) = view.known_enemy(memory, profiles);

    let enemy_buildings: Vec<(u64, (u16, u16), InternedId)> = memory
        .objects
        .iter()
        .filter(|(_, object)| object.building)
        .filter(|(_, object)| {
            profiles
                .get(object.type_id)
                .is_some_and(|p| !p.is_wall && (!p.is_insignificant
                    || tuning.next_gen && p.tech_site == Some(TechSite::Outpost)))
        })
        .map(|(&id, object)| (id, object.cell, object.type_id))
        .collect();
    let enemy_home = facing_front(
        enemy_buildings.iter().map(|&(_, cell, _)| cell),
        view.base_center,
        |cell| {
            tuning.next_gen
                && distance_sq(rally_toward(view, tuning, state.lean, cell), state.rally) <= 36
        },
    )
    .or_else(|| view.rival_start());
    if tuning.next_gen {
        fliers.retain(|unit| !orders.held(unit.id));
    }
    // Infantry on its way into its Bio Reactors leaves the army meanwhile
    // (`FillBioReactors=`).
    if tuning.fill_bio_reactors {
        let away = on_the_way(sim, rules, view, state);
        walkers.retain(|unit| !away.contains(&unit.id));
    }
    let land: Vec<&Own> = walkers.iter().chain(fliers.iter()).copied().collect();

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

    // A way that opened (a bridge mended) takes back what its attacks found
    // they could not get at (`ReachRefresh=`). When `memo.zones` is empty
    // after a load, only trigger if `!blocked` (so a `zones == true && blocked`
    // state never falsely clears on save/load).
    if tuning.reach_refresh
        && let Some(home) = enemy_home
    {
        let blocked = !enemy_buildings.is_empty()
            && enemy_buildings
                .iter()
                .all(|(id, _, _)| state.unreachable.contains(id));
        let zones = home_reaches
            .iter()
            .take(3)
            .any(|&reach| reaches(sim, reach, home, 5));
        let opened = zones
            && (memo.zones == Some(false)
                || (memo.zones.is_none() && state.land_reach == Some(false) && !blocked));
        if opened && (!state.stalled.is_empty() || !state.unreachable.is_empty()) {
            log.push(format!(
                "the land way to {:?} opened: trying again the {} buildings its attacks could not get at",
                home,
                state.stalled.len().max(state.unreachable.len())
            ));
            state.stalled.clear();
            state.unreachable.clear();
        }
        memo.zones = Some(zones);
    }
    // Reach, looked at again every 900 frames or when the enemy base moves
    // (at every think, `ReachRefresh=`).
    if let Some(home) = enemy_home
        && (state.land_reach.is_none()
            || tuning.reach_refresh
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
        let mut yards = view
            .own
            .iter()
            .filter(|object| {
                profiles
                    .get(object.type_id)
                    .is_some_and(|p| p.naval_factory)
            })
            .map(|object| object.cell);
        let connects = |yard| zone_cell(sim, MovementZone::Water, yard)
            .and_then(|from| reach_at(sim, MovementZone::Water, from))
            .is_some_and(|sea| {
                reaches(sim, sea, home, 14) || tuning.next_gen
                    && memory.objects.values().filter(|o| !o.lost).any(|o| {
                        profiles.get(o.type_id).is_some_and(|p| {
                            if p.naval {
                                reaches(sim, sea, o.cell, 2)
                            } else {
                                o.building && !p.is_wall && !p.is_insignificant
                                    && reaches(sim, sea, o.cell, 14)
                            }
                        })
                    })
            });
        let naval_reach = if tuning.next_gen { yards.any(connects) } else { yards.next().is_some_and(connects) };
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
    // A way cut at a bridge it can mend or at walls it can break is a way
    // it opens (`RepairableReach=`).
    if tuning.repairable_reach
        && let Some(home) = enemy_home
    {
        let blocked = !enemy_buildings.is_empty()
            && enemy_buildings
                .iter()
                .all(|(id, _, _)| state.unreachable.contains(id));
        let land = reach::land_reach(
            sim,
            rules,
            view,
            profiles,
            state,
            &home_reaches,
            home,
            blocked,
        );
        if let Some(fix) = land.fix()
            && frame % 900 < tuning.think_frames.max(1) as u32
        {
            log.push(format!(
                "the land way to the enemy base {:?} is cut: it opens after {}",
                home,
                fix.describe()
            ));
        }
        outlook.land = Some(land);
    }
    if tuning.mend_routes {
        outlook.mends = reach::Mends::plan(sim, view, profiles, state, outlook.land.as_ref());
    }
    let land_open = outlook
        .land
        .as_ref()
        .map_or(state.land_reach != Some(false), reach::LandReach::open);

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
        let gates = find_gates(sim, view, grid, reach, home, ring, tuning.next_gen);
        if gates != state.gates {
            log.push(format!(
                "ways into the base from the enemy at {:?}: {:?}",
                home, gates
            ));
        }
        // Follow small changes in the approach without replacing its guard.
        if tuning.next_gen {
            for (_,post) in &mut state.pickets {
                if beside_span(sim,*post) && !gates.contains(post)
                    && let Some(&near) = gates.iter().filter(|&&g| beside_span(sim,g))
                        .min_by_key(|&&g| distance_sq(g,*post))
                    && distance_sq(near,*post) <= 4
                {
                    *post = near;
                }
            }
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
    let rally_goal = aim.map_or(view.base_center, |aim| rally_toward(view, tuning, state.lean, aim));
    let rally = home_reach
        .and_then(|reach| reach_cell(sim, reach, rally_goal, 6))
        .unwrap_or(rally_goal);
    let rally = orders.snap_rally_cell(rally, home_reach);
    let rally = if tuning.next_gen && bridges::transit(sim, rally) {
        home_reach.and_then(|r| reach_cell(sim, r, view.base_center, 6))
            .unwrap_or(view.base_center)
    } else { rally };
    if distance_sq(rally, state.rally) > 16 || orders.blocks_ground_cell(state.rally, true)
        || (tuning.next_gen && bridges::transit(sim,state.rally)) {
        state.rally = rally;
    }
    // Keep the post's local rally separate from the army's common rally.
    let post_rally = posts.as_ref().filter(|posts| {
        !sim.uses_per_factory_commands(rules, view.owner) && oil_post::has_home(view, profiles, posts)
    });
    let producers: Vec<u64> = view
        .own
        .iter()
        .filter(|b| post_rally.is_none_or(|p| !oil_post::local(p, profiles, b)))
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
        if tuning.next_gen && producers.len() >= 2 && let Some(zones) = sim.zone_grid() {
            primary::LandFactories {
                entities: sim.entities(),
                interner: sim.interner(),
                production: sim.production(),
                zones,
                rules,
            }
            .select(view, profiles, state.rally, &producers, orders, |category, id| {
                crate::sim::production::factories_able_to_take(
                    sim, rules, sim.interner().resolve(view.owner), category.build_type(id),
                )
            });
        }
        orders.rally(producers, state.rally);
    }

    // A bridge with the enemy on its deck falls under its fire
    // (`BlowBridges=`).
    let open_channel = tuning.next_gen && !tuning.turtle && !naval.is_empty();
    if tuning.blow_bridges || open_channel {
        let mut guns = if tuning.blow_bridges { land.clone() } else { Vec::new() };
        if open_channel {
            guns.extend(naval.iter().copied().filter(|ship| !ship.docked && !orders.held(ship.id)));
        }
        blow_bridges(
            sim, view, profiles, state, orders, dangers, home_reach, enemy_home, &guns, tuning, log,
        );
        naval.retain(|ship| !orders.held(ship.id));
    } else {
        state.blowing = None;
    }

    if tuning.next_gen && !tuning.turtle && state.mode != Mode::Retreat {
        bridges::deny_enemy_tech(sim, rules, view, profiles, state, orders);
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
    // A forward watch gives sight without treating a distant battle as
    // a raid on the base. Use the same home ring as find_gates.
    let alarm_ring = if tuning.next_gen {
        let extent = view.own.iter()
            .filter(|o| o.kind.building() && near_base(view, o.cell))
            .map(|o| isqrt(distance_sq(o.cell, view.base_center)))
            .max().unwrap_or(0).min(40);
        (extent + GATE_MARGIN).max(tuning.base_radius)
    } else {
        0
    };
    let protected = own_buildings
        .iter()
        .map(|b| (b.cell, tuning.base_radius))
        .chain(
            view.own
                .iter()
                .filter(|u| u.kind == Kind::Harvester)
                .map(|u| (u.cell, 6)),
        )
        .chain(state.gates.iter()
            .filter(|&&cell| !tuning.next_gen || distance_sq(cell, view.base_center) <= alarm_ring * alarm_ring)
            .map(|&cell| (cell, GATE_WARN)));
    let intruders = view.intruders(profiles, protected);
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
    // A smaller follow-up raid still interrupts expansion. Keep the peak
    // raid and its original time for the guard and allied reinforcements.
    // During defense only the strategy's urgent alarm controls its duration.
    if tuning.early_expansion_enabled()
        && threat.value > 0
        && state.strategy.approach != Approach::Defend
    {
        state.strategy.last_alarm = frame;
    }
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
        group_alarms(view, profiles, &state.groups, &intruders, tuning.next_gen)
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

    // Offer approaching artillery to the normal airstrike planner too.
    let mut intruders = intruders;
    if tuning.next_gen {
        let mut known: BTreeSet<_> = intruders.iter().map(|unit| unit.id).collect();
        for &enemy in alarms.iter().filter(|a| a.approach.is_some()).flat_map(|a| &a.enemies) {
            if enemy.kind == Kind::Vehicle
                && profiles.get(enemy.type_id).is_some_and(|p| {
                    p.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE
                })
                && known.insert(enemy.id)
            {
                intruders.push(enemy);
            }
        }
    }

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
                    let (reach, ground) = object.cargo.iter().filter_map(|&id| {
                        profiles.part(Part::Rider(object.type_id, id)).or_else(|| profiles.get(id))
                    }).fold((profile.range, profile.ground_range), |(any, ground), rider| {
                        (any.max(rider.range), ground.max(rider.ground_range))
                    });
                    let reach_sq = if tuning.group_forces {
                        reach.saturating_add(1).saturating_pow(2)
                    } else {
                        100
                    };
                    let outranged = tuning.next_gen && alarm.enemies.iter().any(|enemy| {
                        enemy.kind == Kind::Vehicle && profiles.get(enemy.type_id).is_some_and(|p| {
                            p.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE
                                && p.ground_range > ground
                                && distance_sq(object.cell, enemy.cell) > ground.saturating_pow(2)
                        })
                    });
                    if !outranged && distance_sq(object.cell, cell) <= reach_sq {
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
                    && orders.available_for(unit.id, Duty::Defend)
                    && (!tuning.next_gen || state.mode == Mode::Retreat
                        || distance_sq(unit.cell, cell) <= 12 * 12
                        || profiles.get(unit.type_id).is_none_or(|p| unit.hp * 5 > p.hp * 3)
                        || unit.kind != Kind::Vehicle)
                    && (!tuning.next_gen || alarm.approach.is_none() || state.mode == Mode::Retreat
                        || (orders.available_for_approach(state, unit, cell)
                            && profiles.get(unit.type_id).is_some_and(|p| unit.hp > p.hp / 2)))
                    && fighting_profile(profiles, unit).is_some_and(|p| {
                        alarm.enemies.iter().any(|enemy| {
                            profiles
                                .get(enemy.type_id)
                                .is_some_and(|their| p.rate_vs(their) > 0)
                        })
                    })
                    && unit_reaches(sim, profiles, unit, cell, 4)
            });
            let approaching = |unit: &Own, state: &ArmyState, cell| tuning.next_gen
                    && state.orders.get(&unit.id).is_some_and(|order| {
                        matches!(order.kind, ATTACK_MOVE | INTERCEPT)
                            && frame.saturating_sub(order.frame) < 300
                            && distance_sq(((order.target >> 16) as u16, order.target as u16), cell)
                                <= 64
                    });
            // Do not pull responders off a different live alarm merely
            // because the two groups exchanged rank on this think.
            if tuning.next_gen {
                pool.retain(|unit| {
                    if state.mode == Mode::Retreat && alarm.approach.is_some() && distance_sq(unit.cell,cell)>64 {
                        return false;
                    }
                    if !formation::safe_return(view, profiles, unit, cell) {
                        return false;
                    }
                    let Some(last) = state.orders.get(&unit.id) else { return true };
                    let age = frame.saturating_sub(last.frame);
                    // Local threats can always be engaged. A distant alarm
                    // must not pull a defender out of a live engagement.
                    if distance_sq(unit.cell, cell) <= 64 { return true; }
                    if last.kind == ATTACK && age < 180
                        && unit.mission == Some(MissionType::Attack)
                        && view.contact(last.target).is_some_and(|e| distance_sq(unit.cell, e.cell) <= 144)
                    {
                        return false;
                    }
                    if last.kind != INTERCEPT || age >= 300 { return true; }
                    let prior = decode_cell_key(last.target);
                    let score = |a: &Alarm| {
                        let asset = a.approach.map_or_else(|| {
                            view.own.iter().filter(|b| b.kind.building()
                                && distance_sq(b.cell, a.cell) <= 100)
                                .map(|b| building_worth(profiles, b.type_id)).max().unwrap_or(0)
                        }, |(ty,_)| building_worth(profiles, ty));
                        let threat = a.force.value + a.raiders.value + asset;
                        threat.saturating_mul(100) / (20 + i64::from(isqrt(distance_sq(unit.cell, a.cell))))
                    };
                    distance_sq(prior, cell) <= 100 || !alarms.iter().any(|other| {
                        (other.approach.is_none() || alarm.approach.is_some())
                            && distance_sq(prior, other.cell) <= 100
                            && distance_sq(other.cell, cell) > 100
                            && score(alarm).saturating_mul(4) <= score(other).saturating_mul(5)
                    })
                });
            }
            pool.sort_by_cached_key(|unit| {
                    // A prediction may use another nearby responder instead
                    // of turning a column around. Never veto the only unit.
                    let distance = distance_sq(unit.cell, cell);
                    let turn = tuning.next_gen && alarm.approach.is_some()
                        && orders.reversing_march(state, unit, cell);
                    let busy = tuning.next_gen && alarm.approach.is_some()
                        && tasks::current(state, unit).defer_prediction(unit, cell);
                    (busy, !approaching(unit, state, cell), distance + if turn { 100 } else { 0 }, unit.id)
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
                let threats = view
                    .seen
                    .iter()
                    .filter(|e| e.kind.fights() || e.kind == Kind::Defense);
                objective::engage(sim, rules, view, profiles, state, orders, &chosen, threats);
            }
            if tuning.next_gen && alarm.approach.is_some() && state.mode != Mode::Retreat {
                orders.intercept(state, &chosen, cell);
            } else if tuning.next_gen && state.mode != Mode::Retreat {
                orders.defend(state, &chosen, cell);
            } else {
                orders.attack_move(state, &chosen, cell);
            }
            defenders.extend(chosen);
        }
    }

    let mut team_relief_sent: Vec<&Own> = Vec::new();
    if let Some(brief) = team_brief
        && !tuning.turtle
        && brief.posture == TeamPosture::Defend
        && brief.role == TeamRole::Responder
        && !raided
    {
        // Interrupt an active push only for a nearby ally in serious trouble.
        // Older profiles can still pivot a newly launched wave.
        if state.mode == Mode::Advance {
            let near_anchor = centroid(&land)
                .is_none_or(|c| distance_sq(c, brief.defend_cell) <= 85 * 85);
            if (!tuning.next_gen && frame.saturating_sub(state.mode_frame) < 450)
                || (brief.defend_need >= 3000 && near_anchor)
            {
                log.push(format!(
                    "team defense (Responder): recalling advance to relieve ally at {:?}",
                    brief.defend_cell
                ));
                set_mode(state, Mode::Gather, frame);
                // A recall happens after the initial survey but before hunts.
                prepare_flanks(state, tuning);
                recalled_for_raid = true;
            }
        }
        if state.mode == Mode::Gather {
            // Minor local alarms already took their own defenders above; send
            // only remaining uncommitted fighters so a stray scout never aborts
            // an active relief column.
            let relief_pool: Vec<&Own> = land
                .iter()
                .copied()
                .filter(|unit| !defenders.iter().any(|d| d.id == unit.id))
                .collect();
            team_relief_sent = cooperation::reinforce_team(
                sim,
                view,
                profiles,
                dangers,
                state,
                orders,
                &relief_pool,
                brief,
                log,
            );
            defenders.extend(team_relief_sent.iter().copied());
        }
    } else if team_brief.is_none_or(|b| b.posture == TeamPosture::Buildup)
        && tuning.next_gen
        && !tuning.turtle
        && state.mode == Mode::Gather
        && alarms.is_empty()
    {
        defenders.extend(cooperation::reinforce(
            sim, view, profiles, state, orders, &walkers, log,
        ));
    }

    // Respond to a live attack before posting idle AA against remembered aircraft.
    if tuning.next_gen && state.mode != Mode::Retreat {
        let spare: Vec<_> = walkers.iter().copied()
            .filter(|u| !defenders.iter().any(|d| d.id == u.id))
            .collect();
        defenders.extend(intercept::protect_miners(sim, rules, view, profiles, state, orders, &spare));
    }
    // Anti-aircraft units keep to the base while it remembers enemy
    // aircraft (`AirGuardPercent=`); they leave the army meanwhile.
    let air_guard = post_air_guard(
        sim, view, memory, profiles, tuning, state, orders, &land, &defenders, log,
    );

    // Assign spare responders only after base defense and allied relief.
    if tuning.next_gen && state.mode != Mode::Retreat {
        let spare: Vec<_> = walkers.iter().copied()
            .filter(|u| !air_guard.contains(&u.id) && !defenders.iter().any(|d| d.id == u.id))
            .collect();
        let sent = intercept::local(sim, rules, view, profiles, state, orders, &spare);
        defenders.extend(sent);
    }

    // Reserve an empty collector before assigning new ferry trips. Existing
    // trips, island expansion and home defense always keep their units.
    if tuning.next_gen && !tuning.turtle {
        let local = state.mode == Mode::Retreat;
        let collectors = pickups::dispatch_collectors(
            sim, view, profiles, state, orders,
            walkers.iter().chain(&transports).chain(&naval).copied()
                .filter(|u| !defenders.iter().any(|d| d.id == u.id))
                .filter(|u| !air_guard.contains(&u.id))
                .chain(view.own.iter().filter(|u| {
                    pickets.contains(&u.id) || (u.kind == Kind::Harvester
                        && !resting.contains(&u.id)
                        && sim.miner(u.id).is_some_and(|m| m.cargo().is_empty())
                        && sim
                            .entities()
                            .get(u.id)
                            .is_some_and(|_| sim.entities().parasite(u.id).eater().is_none()))
                })),
            &pickups_left,
            local || !alarms.is_empty(),
        );
        naval.retain(|ship| !collectors.contains(&ship.id));
        transports.retain(|ship| !collectors.contains(&ship.id));
        defenders.extend(walkers.iter().copied().filter(|u| collectors.contains(&u.id)));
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
        sim, rules, view, memory, profiles, tuning, dangers, state, orders, &drones, log,
    );
    defenders.extend(
        drones
            .iter()
            .copied()
            .filter(|drone| hunting.contains(&drone.id)),
    );

    if tuning.next_gen && state.mode != Mode::Retreat {
        reinforce(view,sim,profiles,state,orders,&walkers,&air_guard,&mut defenders);
    }
    // A teleport raid has no approach warning. Reserve the local screen
    // before assigning passengers and attacks, after responding to real raids.
    if tuning.next_gen && tuning.guard && state.mode != Mode::Retreat
        && view.enemies.iter().any(|&e| superweapons::imminent_sphere(sim, rules, e)
            || superweapons::sphere_eta(sim, rules, e).is_some())
    {
        let free = walkers.iter().copied().filter(|u| !air_guard.contains(&u.id)
            && !defenders.iter().any(|d| d.id == u.id)
            && !fronts::committed(state, u.id)).collect::<Vec<_>>();
        let screen = home_guard::screen(sim, view, profiles, state, orders, free.into_iter());
        defenders.extend(screen);
    }
    // Transports carry land units over the water.
    let free: Vec<&Own> = walkers
        .iter()
        .copied()
        .filter(|unit| !defenders.iter().any(|defender| defender.id == unit.id))
        .filter(|unit| orders.available_for(unit.id, Duty::Advance))
        .filter(|unit| !air_guard.contains(&unit.id))
        .filter(|unit| Some(unit.id) != state.scout)
        .filter(|unit| {
            !fronts::committed(state, unit.id)
                && (!tuning.multi_tactics || !on_flank(state, unit.id))
        })
        .collect();
    // While gathering, fast vehicles can hunt exposed enemies.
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
    insertion::manage_raids(
        sim, rules, view, profiles, dangers, state, orders, &free, tuning, !raided && !threatened,
    );
    let free: Vec<_> = free.into_iter().filter(|u| !orders.held(u.id)).collect();
    // A turtle (`Turtle=`) keeps every unit home.
    transports.retain(|unit| !orders.held(unit.id));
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
    let barracks = view.own.iter().any(|object| {
        object.kind.building()
            && profiles
                .get(object.type_id)
                .is_some_and(|p| p.factory == Some(crate::rules::object_type::FactoryType::InfantryType))
    });
    let lifts: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| unit.kind == Kind::Transport && !unit.in_team && !orders.held(unit.id))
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
            barracks,
            raided,
            army_force.value,
            log,
        )
    };
    // Add assembling units only to the boarding estimate. They were not
    // available to earlier planners, and board() replaces their walking value.
    let mut boarding_force = army_force;
    if !assembling.is_empty() {
        boarding_force.merge(&force_of(&assembling, profiles));
    }
    // Infantry boards the carriers it fires from.
    let free: Vec<&Own> = free
        .into_iter()
        .filter(|unit| !dropping.contains(&unit.id))
        .chain(assembling)
        .collect();
    let crewing = fill_carriers(
        sim,
        rules,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        &free,
        &boarding_force,
        barracks,
        log,
    );
    let main: Vec<&Own> = land
        .iter()
        .copied()
        .filter(|unit| !defenders.iter().any(|defender| defender.id == unit.id))
        .filter(|unit| !air_guard.contains(&unit.id))
        .filter(|unit| !boarding.contains(&unit.id))
        .filter(|unit| !dropping.contains(&unit.id))
        .filter(|unit| !crewing.contains(&unit.id) && !insertion::reserved(state, unit.id))
        .filter(|unit| !hunting.contains(&unit.id))
        .collect();
    // Repairers keep with the vehicles and mend them.
    let repairers = orders.during(Duty::Support, |orders| repair_vehicles(sim, rules, view, profiles, state, orders, &free, &main, tuning.next_gen, log));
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

    // Patients are absent from the active wave and its strength estimates.
    // Carry only membership through the interruption, never old waypoints.
    let paused_launch=state.mode_frame;
    let paused: Vec<_> = state.wave.iter().chain(&state.relief).copied()
        .filter(|&id| tuning.next_gen && (tasks::resume(state, view, &resting, id)
            || orders.returning(state, id) && view.unit(id).is_some_and(|u| u.hp > 0 && !u.in_team)))
        .collect();
    state.wave.retain(|id| main.iter().any(|unit| unit.id == *id));
    state.relief.retain(|id| main.iter().any(|unit| unit.id == *id));

    // MCV deployment, coastal Naval Yard relocation, and remote ore expansion.
    expand::manage_mcv(
        sim, view, memory, profiles, rules, tuning, dangers, state, orders, enemy_home, land_open,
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
    orders.finish_assembly();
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
        let flank_taken: BTreeSet<_> = flank_taken.into_iter().collect();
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

    fronts::direct(
        sim,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        &mut main,
        raided || threatened || team_brief.is_some(),
    );
    // The land army.
    let (main_walkers, main_fliers): (Vec<_>, Vec<_>) = main
        .iter()
        .copied()
        .partition(|unit| unit.kind != Kind::Air);
    let bands = bands(sim, profiles, &main_walkers);
    let start_army = state.start_army;
    let hidden_force = hidden_enemy(
        sim,
        view,
        memory,
        profiles,
        tuning,
        &enemy_units,
        start_army,
    );
    match state.mode {
        Mode::Gather => gather_with_team(
            sim,
            rules,
            view,
            memory,
            profiles,
            tuning,
            state,
            orders,
            land_open,
            &main,
            &bands,
            &main_fliers,
            &enemy_buildings,
            &enemy_units,
            &enemy_defenses,
            &hidden_force,
            raided || threatened,
            dangers,
            team_brief,
            log,
        ),
        Mode::Advance => advance_with_team(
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
            team_brief,
            log,
        ),
        Mode::Retreat => {
            let (mut back, away) = split_by_rally(sim, profiles, state, &main);
            if tuning.next_gen { back.retain(|u| formation::safe_return(view,profiles,u,state.rally)); }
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

    // Advance rebuilds both lists. Rejoin as reinforcements so a distant
    // patient cannot drag the column center back to its repair site.
    if state.mode == Mode::Advance && !state.wave.is_empty() && state.mode_frame == paused_launch {
        for id in paused {
            if !state.wave.contains(&id) && !state.relief.contains(&id) {
                state.relief.push(id);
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
        if tuning.next_gen {
            orders.during(Duty::Service, |orders| jet_repair::route(sim, rules, view, state, orders, &mut strike));
            // A radio disconnect or a wrecked bay must not clear a critical
            // plane for a fresh sortie. Leave live attack runs alone.
            strike.retain(|u| u.airborne || profiles.get(u.type_id)
                .is_none_or(|p| u.hp.saturating_mul(2) > p.hp));
        }
        let mut priority = intruders.clone();
        if tuning.next_gen {
            for e in view.seen.iter().filter(|e|counterbattery::threatens(e,view,profiles)){
                if !priority.iter().any(|t|t.id==e.id){priority.push(e);}
            }
        }
        strike_air(
            sim, rules, view, memory, profiles, tuning, state, orders, &strike, &priority,
            dangers, log,
        );
        if tuning.next_gen {
            air_pass::remember(view, profiles, state, &strike);
        }
        if tuning.next_gen && tuning.air_guard_ships {
            strikes::screen_air(sim, view, profiles, state, orders, &mut naval);
        }
        if tuning.next_gen && !tuning.turtle {
            orders.during(Duty::BerthAvoidance, |orders| counterbattery::respond(sim,view,profiles,state,orders,&mut naval));
        }
        // Ships that hit aircraft keep to the water by the base while it
        // remembers enemy aircraft (`AirGuardShips=`); the navy goes on
        // without them.
        let ship_guard = post_air_guard_ships(
            sim, view, memory, profiles, tuning, state, orders, &naval, log,
        );
        let naval: Vec<&Own> = naval
            .into_iter()
            .filter(|ship| !ship_guard.contains(&ship.id))
            .collect();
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
            log,
        );
    }
    engineers(
        sim,
        rules,
        profiles,
        view,
        tuning,
        state,
        orders,
        dangers,
        home_reach,
        &outlook.mends,
        log,
    );
    if tuning.next_gen {
        bridges::protect_recapture(sim, rules, view, profiles, state, orders);
    }
    let team_report = (tuning.team_command && team_brief.is_some()).then(|| {
        let mut distress_value = 0i64;
        let mut worst_distress = 0i64;
        let mut distress_cell = state.rally;
        for alarm in &alarms {
            if alarm.approach.is_none() {
                distress_value += alarm.raiders.value;
                if alarm.raiders.value > worst_distress {
                    worst_distress = alarm.raiders.value;
                    distress_cell = alarm.cell;
                }
            } else if alarm.force.value >= 2500
                && distance_sq(alarm.cell, view.base_center) <= 30 * 30
            {
                let weight = alarm.force.value / 2;
                distress_value += weight;
                if weight > worst_distress {
                    worst_distress = weight;
                    distress_cell = alarm.cell;
                }
            }
        }
        let home_units: Vec<&Own> = land
            .iter()
            .copied()
            .filter(|u| distance_sq(u.cell, view.base_center) <= home_radius * home_radius)
            .collect();
        let mut home_defense_value = force_of(&home_units, profiles).value;
        for b in &own_buildings {
            if b.kind == Kind::Defense && near_base(view, b.cell) {
                home_defense_value += force_of(&[*b], profiles).value;
            }
        }
        // Report actual commit-able field force (main army net of home guard,
        // plus any units currently deployed on team relief so a Responder's
        // reported strength stays steady while marching to aid an Anchor).
        let mut commit_pool: Vec<&Own> = main.clone();
        commit_pool.extend(team_relief_sent.iter().copied());
        let commit_force = force_of(&commit_pool, profiles);
        let guard_keep = i64::from(tuning.home_guard_percent.clamp(0, 33));
        let commit_value = commit_force.value * (100 - guard_keep) / 100;
        let mobile_count = commit_pool
            .iter()
            .filter(|u| u.kind != Kind::Infantry && Some(u.id) != state.scout)
            .count()
            .min(usize::from(u16::MAX)) as u16;
        let proposal = propose_front(
            sim,
            rules,
            memory,
            profiles,
            tuning,
            state,
            &enemy_buildings,
            &bands,
            &main_fliers,
            &commit_force,
            &enemy_units,
            &hidden_force,
            view,
        );
        let rested = state.retreat_frame == 0
            || frame.saturating_sub(state.retreat_frame) >= RETREAT_COOLDOWN;
        let ready_to_push = !raided
            && !threatened
            && rested
            && commit_value >= i64::from(tuning.min_attack_value) * 4 / 5
            && mobile_count >= 3
            && land_open;
        let advancing = state.mode == Mode::Advance
            && state.wave.len() >= 3
            && frame.saturating_sub(state.progress_frame) <= 900;
        TeamReport {
            frame,
            base: view.base_center,
            rally: state.rally,
            army_value: commit_value,
            mobile_count,
            ready_to_push,
            land_open,
            distress_value,
            home_defense_value,
            distress_cell,
            front_ping: proposal.primary,
            alt_front_ping: proposal.alt,
            front_defense: proposal.defense,
            front_raw_odds: proposal.raw_odds,
            front_score: proposal.score,
            approach_time: team_brief.and_then(|brief| {
                let sector = brief.sector?;
                if !matches!(brief.role, TeamRole::Spearhead | TeamRole::Flank) {
                    return None;
                }
                if brief.posture == TeamPosture::Assault {
                    // Keep the last assembly estimate as the first column moves.
                    let prior = sim.houses().get(&view.owner)?.vera_commander()?.team.report?;
                    return prior.approach_time.filter(|&(goal, _)| goal == sector);
                }
                if brief.posture != TeamPosture::Stage {
                    return None;
                }
                // Without a ground route the whole front falls back to distance.
                let grid = dangers?;
                // Use the same reachable bands and home guard as the launch.
                let mut column = assault(sim, &bands, &main_fliers, sector);
                let guard: BTreeSet<_> = keep_guard(view, profiles, tuning, state, &column)
                    .into_iter()
                    .collect();
                column.retain(|unit| !guard.contains(&unit.id));
                let reach = group_reach(sim, profiles, &column)?;
                let mut speeds: Vec<_> = column
                    .iter()
                    .filter_map(|u| profiles.get(u.type_id))
                    .filter(|p| !p.flies && p.speed > 0)
                    .map(|p| p.speed)
                    .collect();
                if speeds.is_empty() {
                    return None;
                }
                let quartile = speeds.len() / 4;
                let speed = *speeds.select_nth_unstable(quartile).1;
                let force = force_of(&column, profiles);
                let fire = grid.defense_fire_at(profiles, &force);
                let way = army_way_with_fire(
                    sim, grid, &fire, force.hp, Some(reach), state.rally, sector,
                )?;
                Some((sector, approach_frames(state.rally, sector, &way.turns, speed)))
            }),
            mode: state.mode,
            mode_frame: state.mode_frame,
            army_centroid: centroid(&land).unwrap_or(state.rally),
            retreat_frame: state.retreat_frame,
            advancing,
        }
    });
    (outlook, team_report)
}

// Use the slow quartile of the assembled ground force. A single trailing
// specialist should not determine the departure of an entire allied army.
fn approach_frames(from: (u16, u16), goal: (u16, u16), turns: &[(u16, u16)], speed: i32) -> u32 {
    route_length(from, goal, turns).saturating_mul(128) / (speed.max(1) as u32)
}

/// Count the walk through the remaining turns, including a detour that
/// first takes the column away from its objective.
fn route_length(from: (u16, u16), goal: (u16, u16), turns: &[(u16, u16)]) -> u32 {
    let mut prev = from;
    let mut length = 0u32;
    for &cell in turns.iter().chain([&goal]) {
        length = length.saturating_add(isqrt(distance_sq(prev, cell)) as u32);
        prev = cell;
    }
    length
}

/// Reinforcements can pull the middle back while the front keeps marching.
/// Count the distance covered by at least a quarter of the wave, with a
/// minimum of three ground units. Aircraft can fly straight over the cliff.
fn march_remaining(
    group: &[&Own],
    center: (u16, u16),
    goal: (u16, u16),
    turns: &[(u16, u16)],
) -> i32 {
    let Some((&turn, rest)) = turns.split_first() else {
        return isqrt(distance_sq(center, goal));
    };
    let mut leg = distance_sq(center, turn);
    let needed = group.len().div_ceil(4).max(3);
    let mut ahead: Vec<_> = group
        .iter()
        .filter(|unit| unit.kind != Kind::Air && !unit.airborne)
        .map(|unit| distance_sq(unit.cell, turn))
        .filter(|&distance| distance < leg)
        .collect();
    if ahead.len() >= needed {
        leg = *ahead.select_nth_unstable(needed - 1).1;
    }
    let rest = route_length(turn, goal, rest).min(i32::MAX as u32) as i32;
    isqrt(leg).saturating_add(rest)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn approach_frames_include_detours_and_column_speed() {
    let direct = approach_frames((10, 10), (40, 10), &[], 8);
    assert_eq!(direct, 480);
    assert_eq!(
        approach_frames((10, 10), (40, 10), &[(10, 30), (40, 30)], 8),
        1120
    );
    assert_eq!(approach_frames((10, 10), (40, 10), &[], 4), direct * 2);
}

/// Cells the rally point keeps beyond the base's front.
const RALLY_MARGIN: i32 = 6;
/// With `HomeRally=`, cells the rally point keeps beyond the base's front,
/// and the most past `BaseRadius=`; and the share of the way to the enemy
/// it goes at most, in percent.
const HOME_RALLY_MARGIN: i64 = 3;
const HOME_RALLY_WAY_PERCENT: i64 = 33;

/// A distant oil derrick or occupied house must not drag the rally
/// point and the home guard halfway across the map.
fn near_base(view: &View, cell: (u16, u16)) -> bool {
    distance_sq(view.base_center, cell) <= 16 * 16
}

/// The enemy building the army faces: the nearest to `base`, unless the
/// front it gathers towards now (`current`) is nearly as near. Two rivals
/// about as far away would otherwise turn the whole army around with each
/// building either of them adds.
fn facing_front(
    buildings: impl Iterator<Item = (u16, u16)>,
    base: (u16, u16),
    current: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    let mut nearest: Option<(i32, (u16, u16))> = None;
    let mut faced: Option<(i32, (u16, u16))> = None;
    for cell in buildings {
        let distance = distance_sq(cell, base);
        if nearest.is_none_or(|(d, _)| distance < d) {
            nearest = Some((distance, cell));
        }
        if faced.is_none_or(|(d, _)| distance < d) && current(cell) {
            faced = Some((distance, cell));
        }
    }
    let (near, cell) = nearest?;
    // Another front has to be a fifth nearer to turn the army around.
    faced
        .filter(|&(d, _)| i64::from(d) * 16 <= i64::from(near) * 25)
        .map(|(_, cell)| cell)
        .or(Some(cell))
}

/// Where the army gathers to face `aim`, before it is fitted to the ground.
fn rally_toward(view: &View, tuning: &BrainTuning, lean: u32, aim: (u16, u16)) -> (u16, u16) {
    let shift = lean_pick(lean, 3, (2 * RALLY_SPREAD + 1) as u64) as i32 - RALLY_SPREAD;
    sideways(
        toward(view.base_center, aim, rally_distance(view, tuning, aim)),
        view.base_center,
        aim,
        shift,
    )
}

/// How far from the base center towards `home` the army rallies: at least
/// `RallyDistance=`, past the building farthest towards the enemy, and at
/// most half of the way. With `HomeRally=`, at the edge of the base:
/// `HOME_RALLY_MARGIN` past that building, at most that much past
/// `BaseRadius=`, and at most `HOME_RALLY_WAY_PERCENT` of the way, so the
/// army that waits stands within its defenses' reach, not out in the field.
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
    if tuning.home_rally {
        let least = i64::from(tuning.rally_distance);
        let most = (i64::from(tuning.base_radius) + HOME_RALLY_MARGIN).max(least);
        let wanted = (front + HOME_RALLY_MARGIN).clamp(least, most);
        return i32::try_from(wanted.min(far * HOME_RALLY_WAY_PERCENT / 100).max(1))
            .unwrap_or(tuning.rally_distance);
    }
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
    state.assembly = None;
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
    orders.march(state, &away, landing, tuning.next_gen);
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
    let defenses = RouteThreats::read(memory, profiles, None, &[]);
    let straight = defenses.along(center, target, tuning.guard_radius);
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
        let defense_value = defenses.along(center, cell, tuning.guard_radius)
            + defenses.along(cell, target, tuning.guard_radius);
        if defense_value * 100 <= straight * FLANK_PERCENT {
            choices.push(Some(cell));
        }
    }
    choices[lean_pick(lean, 4, choices.len() as u64) as usize]
}

/// A mass of fliers or amphibious vehicles can pass a gun it cannot
/// answer. Reassess a shorter exposure each think while it is moving.
/// Keep the full attrition check at the objective and the normal stall timeout.
fn crossing_wave(group: &[&Own], profiles: &Profiles, center: (u16,u16)) -> bool {
    let needed = 10.max((group.len()*2).div_ceil(3));
    group.iter().filter(|u| {
        distance_sq(u.cell, center) <= 15 * 15 &&
        profiles.get(u.type_id).is_some_and(|p| {
            p.speed > 0 && p.rate_vs_buildings() > 0 &&
                (p.flies || (p.kind == Kind::Vehicle && matches!(p.zone,
                    MovementZone::Amphibious | MovementZone::AmphibiousCrusher |
                    MovementZone::AmphibiousDestroyer)))
        })
    }).take(needed).count() >= needed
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
    team_active: bool,
) -> LocalFight {
    // Trailing reinforcements can catch up but cannot win a fight that
    // has already started on the far side of the map.
    let enemies = view.nearby(std::iter::once((center, 15)), |_| true);
    let present = (tuning.next_gen
        && group.iter().any(|u| distance_sq(u.cell, center) > 40 * 40)
        && !enemies.is_empty())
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
    for enemy in enemies {
        if (enemy.kind.fights() || enemy.kind == Kind::Defense || !enemy.cargo.is_empty())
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
        // Give credit only to friendly units visibly fighting beside us.
        // Under an active team coordinator, widen the visible radius slightly
        // so synchronized waves fighting shoulder-to-shoulder don't retreat apart.
        let (ally_radius, ally_weight) = if team_active && tuning.team_command {
            (16, 80)
        } else {
            (10, 50)
        };
        let mut together = force.clone();
        for ally in &view.allies {
            if distance_sq(ally.cell, center) <= ally_radius * ally_radius
                && let Some(p) = profiles.get(ally.type_id)
                && p.kind.fights()
                && !p.airport_bound
            {
                together.add_weighted(ally.type_id, p, p.hp, ally_weight);
            }
        }
        odds = odds.max(ratio(&together, &local, profiles));
    }
    let passing = tuning.next_gen && tuning.group_forces
        && force.value >= i64::from(tuning.min_attack_value)
        && distance_sq(center, target_cell) > 8*8
        && crossing_wave(group, profiles, center);
    let exposure = if passing { 150 } else { HARM_FRAMES };
    let harm = beyond.rate_vs(force, profiles) * exposure / 1000;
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
#[cfg(all(test, tests_sim_commander))]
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
    advance_with_team(
        sim,
        rules,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        main,
        bands,
        fliers,
        buildings,
        destroyed_at,
        dangers,
        None,
        log,
    );
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn advance_with_team(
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
    team_brief: Option<TeamBrief>,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    // A new target wants a new way to it.
    let mut new_way = false;
    let team_sweep_sector = team_brief
        .filter(|b| b.posture == TeamPosture::Assault)
        .and_then(|b| b.sector)
        .filter(|&s| state.target.is_none() && distance_sq(s, state.target_cell) <= 12 * 12);
    // The target: kept while it stands, else the best one left that the
    // attacking units reach. During a coordinated team sector sweep, only lock
    // onto buildings near the shared sector so a distant sighting cannot yank
    // the wave away from its ally's front.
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
        let sweep_nearby: Vec<_> = team_sweep_sector.map_or_else(Vec::new, |sector| {
            buildings
                .iter()
                .copied()
                .filter(|&(_, site, _)| distance_sq(site, sector) <= 32 * 32)
                .collect()
        });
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
        let next = if team_sweep_sector.is_some() {
            if sweep_nearby.is_empty() {
                None
            } else {
                choose_target(
                    sim,
                    rules,
                    memory,
                    profiles,
                    tuning,
                    state.strategy.approach,
                    &sweep_nearby,
                    bands,
                    fliers,
                    total,
                    &state.avoid,
                    &state.unreachable,
                    &state.repulses,
                    frame,
                    lean,
                )
            }
        } else {
            choose_target(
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
            })
        };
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
            None if team_sweep_sector.is_some() => {
                // Keep the planned defense-avoiding sweep route intact while
                // marching toward the shared sector without a nearby sighting yet.
                state.target = None;
            }
            None => {
                // A search keeps its way from think to think.
                if !tuning.next_gen || state.target.is_some() {
                    state.via = None;
                    state.route.clear();
                    new_way = tuning.next_gen;
                }
                state.target = None;
            }
        }
    }
    let checking_team_front = team_sweep_sector.is_some_and(|sector| {
        centroid(main).is_none_or(|c| distance_sq(c, sector) > 12 * 12)
            && frame.saturating_sub(state.progress_frame) <= STALL_FRAMES
    });
    if state.target.is_none() && !checking_team_front {
        // Nothing known: look for the enemy.
        match search_cell(
            sim,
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
                    if tuning.next_gen {
                        state.via = None;
                        state.route.clear();
                        new_way = true;
                    }
                }
                state.target_cell = cell;
            }
            None => {
                log.push(
                    "no enemy building known and nowhere left to look; army regroups".to_owned(),
                );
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
    let Some(wave_center) = column_center(&group, state, on_route) else {
        log.push("attack spent: none of its units are left, regrouping".to_owned());
        set_mode(state, Mode::Gather, frame);
        return;
    };
    let mut relief: Vec<&Own> = Vec::new();
    let mut waiting: Vec<&Own> = Vec::new();
    for unit in fresh {
        if distance_sq(unit.cell, wave_center) <= JOIN_CELLS * JOIN_CELLS {
            state.wave.push(unit.id);
            if let Some(record) = state.attack.as_mut()
                && !record.units.contains(&unit.id)
            {
                record.units.push(unit.id);
                record.value += super::model::unit_value(profiles, unit.type_id, unit.hp, &unit.cargo);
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
    if tuning.next_gen {
        // A moving wave shifts the join point on every think. Keep a safe
        // unfinished leg unless the new route saves a meaningful detour.
        relief.retain(|u| {
            if !formation::safe_return(view, profiles, u, relief_to) { return false; }
            let Some(last) = state.orders.get(&u.id) else { return true };
            if last.kind != ATTACK_MOVE || view.frame.saturating_sub(last.frame) >= 180
                || !matches!(u.mission,Some(MissionType::Move | MissionType::AttackMove)) { return true; }
            let old = decode_cell_key(last.target);
            distance_sq(u.cell,old) <= 16 || old == relief_to
                || change_course(u.cell,old,relief_to,wave_center)
                || dangers.is_some_and(|d| d.threats.iter().any(|e|
                    profiles.get(e.type_id).is_some_and(|p| p.ground_range > 0
                        && distance_to_way_sq(e.cell,u.cell,old) <= (p.ground_range.min(64)+3).pow(2))))
        });
    }
    orders.march(state, &relief, relief_to, tuning.next_gen);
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
    let away: Vec<_> = away.into_iter().filter(|u| !tuning.next_gen
        || formation::safe_return(view, profiles, u, state.rally)).collect();
    orders.during(Duty::Rally, |o| o.march(state, &away, state.rally, tuning.next_gen));
    hold_elsewhere(sim, profiles, state, orders, &elsewhere, tuning);
    let center = column_center(&group, state, on_route).unwrap_or(wave_center);
    if new_way
        && (tuning.next_gen || state.target.is_some())
        && let Some(way) = dangers
            .and_then(|dangers| army_way(sim, profiles, dangers, &group, center, target_cell))
    {
        state.route = turns_before_end(&way);
        state.via = state.route.first().copied();
        if !state.route.is_empty() {
            log.push(format!(
                "way to the next goal: {} turns from {:?}, it loses {} per mille to defenses",
                state.route.len(),
                state.route[0],
                way.lost
            ));
        }
    }
    if tuning.next_gen && new_way {
        // The current waypoint belongs to the old objective. Rebase the
        // column's next step on where it actually is after the fight.
        state.step = toward(
            way_start(sim, &group, center),
            state.via.unwrap_or(target_cell),
            tuning.step_cells,
        );
        state.step_frame = frame;
    }
    let LocalFight {
        local,
        beyond,
        met,
        odds,
        withdraw,
    } = local_fight(
        view,
        profiles,
        tuning,
        &group,
        &force,
        center,
        target_cell,
        team_brief.is_some(),
    );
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
    // A detour can increase the direct range. Only the moving column or
    // nearby destruction counts as progress, never an order issued ahead of it.
    let distance = isqrt(distance_sq(center, target_cell));
    let broke = destroyed_at
        .iter()
        .any(|&cell| distance_sq(cell, center) <= PROGRESS_CELLS * PROGRESS_CELLS);
    let remaining = if tuning.next_gen && !state.route.is_empty() {
        march_remaining(&group, center, target_cell, &state.route)
    } else {
        distance
    };
    if broke || remaining.saturating_add(2) < state.progress_distance {
        state.progress_frame = frame;
        state.progress_destroyed = memory.destroyed;
        state.progress_distance = remaining;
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
    if tuning.next_gen && tuning.group_forces
        && staging::regroup(sim, view, profiles, state, orders, &group, center)
    {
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
    // The artillery can clear a defended position before the escorts move on.
    let firing = tactics::focus_siege_standoff(sim, rules, view, profiles, tuning, state, orders, &group);
    let close = distance_sq(center, target_cell) <= tuning.step_cells * tuning.step_cells;
    if tuning.next_gen && tuning.multi_tactics {
        let goal = if close { target_cell } else { state.step };
        escorts::advance(sim, view, profiles, state, orders, &group, &firing, goal);
    }
    if tuning.next_gen {
        let contested = !local.is_empty();
        let on_site = close
            && state
                .target
                .and_then(|id| view.contact(id))
                .is_some_and(|site| !site.invulnerable);
        if close {
            let before = orders.groups().len();
            if let Some((cell, committed)) = objective::press(
                sim, &view.seen, profiles, state, orders, &group, odds, contested,
            ) && orders.groups().len() != before
            {
                log.push(format!("objective: {committed} in range press {cell:?}"));
            }
        }
        // Take free shots at exposed miners on the way in. At the objective
        // keep the rest of the wave focused unless it faces a real threat.
        let contacts = view.seen.iter().filter(|e| {
            (!on_site && e.kind == Kind::Harvester)
                || (contested
                    && (e.kind.fights() || e.kind == Kind::Defense)
                    && (!on_site || objective::threatens(e, &force, profiles)))
        });
        objective::engage(sim, rules, view, profiles, state, orders, &group, contacts);
    }
    // Close to the target: break it, defenses first, fighting what comes.
    if close {
        let enemies_close = view.seen.iter().any(|enemy| {
            enemy.kind.fights()
                && distance_sq(enemy.cell, center) <= 10 * 10
                && (!tuning.next_gen
                    || (orders.needs_fire(enemy) && objective::threatens(enemy, &force, profiles)))
        });
        if enemies_close {
            orders.attack_move(state, &group, target_cell);
            return;
        }
        let focus = view
            .seen
            .iter()
            .filter(|enemy| enemy.kind == Kind::Defense || !enemy.cargo.is_empty())
            .filter(|enemy| distance_sq(enemy.cell, center) <= 12 * 12)
            .filter(|enemy| {
                !tuning.next_gen
                    || (orders.needs_fire(enemy) && objective::threatens(enemy, &force, profiles))
            })
            .min_by_key(|enemy| distance_sq(enemy.cell, center))
            .or_else(|| {
                state
                    .target
                    .and_then(|id| view.contact(id))
                    .filter(|enemy| !tuning.next_gen || orders.needs_fire(enemy))
            })
            .or_else(|| {
                view.seen
                    .iter()
                    .filter(|enemy| {
                        // A scout across the map should not redirect the column
                        // when its objective is briefly out of sight or shielded.
                        enemy.kind.building()
                            && (!tuning.next_gen
                                || (orders.needs_fire(enemy)
                                    && distance_sq(enemy.cell, center) <= 12 * 12))
                    })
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
                orders.march(state, &others, target_cell, tuning.next_gen);
            }
            None => orders.march(state, &group, target_cell, tuning.next_gen),
        }
        return;
    }
    // Step on once most of the army has reached the step, or it waited long.
    let most_at = |cell: (u16, u16)| {
        let there = group
            .iter()
            .filter(|unit| distance_sq(unit.cell, cell) <= tuning.leash * tuning.leash)
            .count();
        there * 100 >= group.len() * tuning.step_percent.max(0) as usize
    };
    let reached = most_at(state.step);
    // A turn of its way, once the army or its step is at it, gives way to
    // the next; a flank's cell, once the army is near it, leaves the way
    // straight on.
    // A step can advance on a timer, even while the units are stuck.
    // Do not let it consume turns on the column's behalf. Stragglers can hold
    // the column's middle back, so most of the army at the turn is enough.
    if !state.route.is_empty() {
        while state.route.first().is_some_and(|&turn| {
            distance_sq(center, turn) <= tuning.leash * tuning.leash
                || if tuning.next_gen {
                    most_at(turn)
                } else {
                    distance_sq(state.step, turn) <= 16
                }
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
    if reached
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
        if tuning.next_gen && tuning.group_forces
            && staging::regroup(sim, view, profiles, state, orders, &group, center)
        {
            return;
        }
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
        let distant = distance_sq(unit.cell, center) > catchup_sq;
        if tuning.next_gen {
            let to_target = distance_sq(unit.cell, target_cell);
            let past_step = distance_sq(unit.cell, step) <= tuning.leash * tuning.leash
                && to_target < distance_sq(step, target_cell);
            if past_step || (distant && to_target < distance_sq(center, target_cell)) {
                // Wait for the column without reversing. A direct attack can
                // keep chasing after its target leaves range, so explicitly
                // end it unless this decision renewed the assignment.
                if !orders.held(unit.id)
                    && !orders.firing(unit.id)
                    && !unit.docked
                    && !unit.deploy_transitioning
                    && state
                        .orders
                        .get(&unit.id)
                        .is_some_and(|last| last.kind == ATTACK)
                {
                    orders.push([Command::Stop { entity_id: unit.id }]);
                    state.orders.remove(&unit.id);
                }
                continue;
            }
        }
        if distant {
            behind.push(unit);
        } else {
            marching.push(unit);
        }
    }
    orders.march(state, &behind, center, tuning.next_gen);
    if tuning.next_gen && tuning.multi_tactics {
        staging::spread(sim, view, profiles, state, orders, &mut marching, tuning.leash, step);
    }
    staging::column(sim, profiles, tuning, dangers, state, orders, &marching);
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

/// With no enemy building to attack, advance on the nearest reachable unit.
fn search_cell(
    sim: &Simulation,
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
    // Check the zones only when the contact can beat the current choice.
    // Equal distances keep the earlier ID in memory order.
    let mut best = None;
    for object in memory.objects.values().filter(|o| !o.building && !o.lost) {
        let distance = distance_sq(object.cell, from);
        if best.is_none_or(|(nearest, _)| distance < nearest)
            && reach.is_none_or(|r| reaches(sim, r, object.cell, 3))
        {
            best = Some((distance, object.cell));
        }
    }
    best.map(|(_, cell)| cell)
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
    forward: bool,
) -> Vec<(u16, u16)> {
    let fire = vec![0; dangers.threats.len()];
    let mut gates: Vec<(u16, u16)> = Vec::new();
    let mut shut: Vec<((u16, u16), i32)> = Vec::new();
    let mut crossing = None;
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
            if forward {
                crossing = crossing_post(&way.path, view.base_center, ring, |cell| {
                    bridges::deck_at(sim, cell)
                }, |cell| reach_at(sim, MovementZone::Water, cell).is_some())
                    .and_then(|cell| reach_cell(sim, reach, cell, 2));
            }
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
    if forward && !gates.is_empty() {
        // The route grid samples one point per four-cell tile. It can
        // miss the deck entirely, or sample only one of two levels.
        let posts = crossing_approaches(sim, reach, view.base_center, from);
        if posts.is_empty() {
            if let Some(post) = crossing
                && gates.iter().all(|&g| distance_sq(g, post) > PICKET_SKIP * PICKET_SKIP)
            {
                gates.push(post);
            }
        } else {
            for post in posts {
                if !gates.contains(&post) {
                    gates.push(post);
                }
            }
        }
    }
    gates
}

fn beside_span(sim: &Simulation, cell: (u16,u16)) -> bool {
    (-3..=3).any(|dx| (-3..=3).any(|dy| {
        bridges::deck_at(sim, (cell.0.saturating_add_signed(dx), cell.1.saturating_add_signed(dy)))
    }))
}

/// Look for the nearest contested crossing along the route between bases.
/// A passable lower level has its own approach perpendicular to the deck.
/// Use dry land beside each entrance so a posted unit never blocks the deck.
fn crossing_approaches(
    sim: &Simulation, reach: Reach, home: (u16,u16), enemy: (u16,u16),
) -> Vec<(u16,u16)> {
    let Some(map) = sim.zone_grid().and_then(|g| g.map_for(reach.zone)) else {
        return Vec::new();
    };
    let length = distance_sq(home, enemy);
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::new();
    for x in home.0.min(enemy.0).saturating_sub(6)..=home.0.max(enemy.0).saturating_add(6) {
        for y in home.1.min(enemy.1).saturating_sub(6)..=home.1.max(enemy.1).saturating_add(6) {
            let c = (x,y);
            if !bridges::deck_at(sim, c) || seen.contains(&c)
                || map.zone_at(x,y,MovementLayer::Bridge) != reach.component { continue; }
            let span = bridges::deck_of(sim, c);
            seen.extend(span.iter().copied());
            let near = distance_sq(c,home);
            let far = distance_sq(c,enemy);
            if near >= length || far >= length || near + far > length { continue; }
            let mut approaches = [None,None];
            for axis in [true,false] {
                let mut sides = [None,None];
                for &(a,b) in &span {
                    for (i,d) in [-1,1].into_iter().enumerate() {
                        let step = |n| if axis {(a.saturating_add_signed(n),b)}
                            else {(a,b.saturating_add_signed(n))};
                        let at = step(d);
                        if bridges::deck_at(sim,at) || reach_at(sim,reach.zone,at)!=Some(reach)
                            || reach_at(sim,reach.zone,step(2*d))!=Some(reach) {continue;}
                        let rank = (distance_sq(home,at),at);
                        if sides[i].is_none_or(|old| rank < old) {sides[i]=Some(rank);}
                    }
                }
                if let [Some(a),Some(b)] = sides {
                    approaches[usize::from(axis)] = Some(a.min(b));
                }
            }
            if approaches.iter().any(Option::is_some) {
                candidates.push((near + far + near / 2, c, approaches));
            }
        }
    }
    // A ramp may belong to the adjacent span of the same crossing.
    let Some(&(_,center,_)) = candidates.iter().min() else {return Vec::new()};
    let mut posts = Vec::new();
    for axis in 0..2 {
        if let Some((_,cell)) = candidates.iter()
            .filter(|(_,c,_)| distance_sq(center,*c) <= 8*8)
            .filter_map(|(_,_,slots)| slots[axis])
            .min()
            && !posts.contains(&cell)
        {
            posts.push(cell);
        }
    }
    posts
}

/// The home bank of a bridge or a narrow strip between two stretches of
/// water on the home half of the route. Path tiles run from enemy to home.
fn crossing_post(
    path: &[(u16, u16)],
    home: (u16, u16),
    ring: i32,
    deck: impl Fn((u16, u16)) -> bool,
    water: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    let mut strip = None;
    for pair in path[path.len() / 2..].windows(2).rev() {
        let (x, y) = pair[0];
        if distance_sq(pair[0], home) <= ring * ring {
            continue;
        }
        if deck(pair[0]) && !deck(pair[1]) {
            return Some(pair[1]);
        }
        let narrow = [(5, 0), (0, 5), (4, 4), (4, -4)].into_iter().any(|(dx, dy)| {
            water((x.saturating_add_signed(dx), y.saturating_add_signed(dy)))
                && water((x.saturating_add_signed(-dx), y.saturating_add_signed(-dy)))
        });
        if narrow && !deck(pair[0]) {
            strip = Some(pair[0]);
        }
    }
    strip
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
    let mut gates = state.gates.clone();
    let crossing = |cell| tuning.next_gen && beside_span(sim,cell);
    gates.sort_by_key(|&g| !crossing(g));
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
    let watched = |gate: (u16, u16)| !crossing(gate) && distance_sq(gate, rally) <= PICKET_SKIP * PICKET_SKIP;
    state.pickets.retain(|(id, gate)| {
        land.iter().any(|unit| unit.id == *id) && gates.contains(gate) && !watched(*gate)
    });
    for &gate in &gates {
        if watched(gate) || state.pickets.iter().any(|&(_, other)| other == gate) {
            continue;
        }
        if state.picket_frame != 0 && frame.saturating_sub(state.picket_frame) < if crossing(gate) { 150 } else { picket_frames } {
            break;
        }
        let forward = crossing(gate) || tuning.next_gen && distance_sq(gate, view.base_center) > home_radius * home_radius;
        let pick = land
            .iter()
            .filter(|unit| matches!(unit.kind, Kind::Infantry | Kind::Vehicle))
            .filter(|unit| Some(unit.id) != state.scout && !unit.deploy_transitioning
                && !orders.held(unit.id)
                && (!unit.deployed || (crossing(gate) && unit.kind == Kind::Infantry
                    && profiles.get(unit.type_id).is_some_and(|p| p.deploys))))
            .filter(|unit| {
                !state.wave.contains(&unit.id)
                    && !fronts::committed(state, unit.id)
                    && (!tuning.multi_tactics || !on_flank(state, unit.id))
                    && !state.pickets.iter().any(|(id, _)| *id == unit.id)
            })
            .filter(|unit| distance_sq(unit.cell, view.base_center) <= home_radius * home_radius)
            .filter(|unit| {
                profiles
                    .get(unit.type_id)
                    .is_some_and(|p| (p.cost <= picket_cost || crossing(gate) && p.cost <= picket_cost * 3)
                        && !p.parasite && p.hits_ground())
            })
            .filter(|unit| !crossing(gate) || profiles.get(unit.type_id)
                .is_some_and(|p| p.ground_range.max(p.deployed_range) >= 3
                    && !p.repairs && !p.parasite))
            .filter(|unit| unit_reaches(sim, profiles, unit, gate, 3))
            .min_by_key(|unit| {
                (
                    forward && !profiles.get(unit.type_id).is_some_and(|p| p.deploys),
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
            let arrival = if crossing(*gate) {4} else {9};
            if tuning.next_gen && tuning.deploy_infantry
                && (crossing(*gate) || distance_sq(*gate, view.base_center) > home_radius * home_radius)
                && distance_sq(unit.cell, cell) <= arrival
                && unit.kind == Kind::Infantry && !unit.deployed && !unit.deploy_transitioning
                && !orders.held(unit.id) && state.mode != Mode::Retreat
                && profiles.get(unit.type_id).is_some_and(|p| p.deploys && p.deployed_range > 0)
            {
                orders.deploy(state, unit);
                orders.hold(unit.id);
                log.push(format!("deploys lookout {} at {:?}", unit.id,unit.cell));
            } else if distance_sq(unit.cell, cell) > arrival && !unit.deploy_transitioning {
                if crossing(*gate) && unit.deployed && unit.kind == Kind::Infantry && !orders.held(unit.id) {
                    orders.deploy(state, unit);
                    orders.hold(unit.id);
                    continue;
                }
                if crossing(*gate) && distance_sq(unit.cell,cell) <= 9 && !orders.firing(unit.id) {
                    orders.move_to_exact(state, unit, cell);
                } else if tuning.group_forces {
                    orders.march(state, &[*unit], cell, tuning.next_gen);
                } else if tuning.next_gen {
                    orders.reposition(state, unit, cell);
                } else {
                    orders.move_to(state, &[*unit], cell);
                }
            }
        }
    }
    for &(id,gate) in &posts {
        if crossing(gate) { orders.hold(id); }
    }
    posts.into_iter().map(|(id, _)| id).collect()
}

/// The units an attack leaves home as its guard (`GuardPercent=`): the
/// nearest the base, worth that share of the biggest raid lately, and at
/// least `HomeGuardPercent=` of the attack's ground units, at most
/// `GUARD_MOST_PERCENT` of the attack.
fn keep_guard(
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
    group: &[&Own],
) -> Vec<u64> {
    if !tuning.guard {
        return Vec::new();
    }
    // The two assault groups have already left the pool available to
    // the ordinary wave. They still count toward the home guard budget.
    let committed: i64 = state
        .fronts
        .iter()
        .flat_map(|front| &front.units)
        .filter_map(|&id| view.unit(id))
        .map(|u| super::model::unit_value(profiles, u.type_id, u.hp, &u.cargo))
        .sum();
    let most = (force_of(group, profiles).value + committed) * GUARD_MOST_PERCENT / 100;
    // A guard is made of the units that can stand home: not aircraft.
    let ground: Vec<&Own> = group
        .iter()
        .copied()
        .filter(|unit| unit.kind != Kind::Air)
        .collect();
    let capped = tuning.home_guard_percent > 0;
    let least = if capped {
        (force_of(&ground, profiles).value + committed)
            .saturating_mul(i64::from(tuning.home_guard_percent))
            / 100
    } else {
        0
    };
    if tuning.guard_percent <= 0
        || state.raid <= 0
        || view.frame.saturating_sub(state.raid_frame) > GUARD_FRAMES
    {
        return guard_worth(view, profiles, &ground, least.min(most), most, capped, tuning.next_gen);
    }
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
    let want = (effective_raid * i64::from(tuning.guard_percent) / 100)
        .max(least)
        .min(most);
    guard_worth(view, profiles, &ground, want, most, capped, tuning.next_gen)
}

/// The units of `ground` nearest the base worth `want`. With `capped`
/// (`HomeGuardPercent=`), never more than `most` together: a unit that
/// would take the guard past it stays with the attack.
fn guard_worth(
    view: &View,
    profiles: &Profiles,
    ground: &[&Own],
    want: i64,
    most: i64,
    capped: bool,
    mix: bool,
) -> Vec<u64> {
    if want <= 0 {
        return Vec::new();
    }
    let mut home = ground.to_vec();
    home.sort_by_key(|unit| (distance_sq(unit.cell, view.base_center), unit.id));
    // Keep a nearby anti-armor vehicle and a rifleman together when the
    // existing guard budget covers both. Never borrow a distant raider.
    let mut kept = Vec::new();
    if mix && capped {
        let candidate = |kind| {
            home.iter().copied().find(|u| {
                u.kind == kind
                    && distance_sq(u.cell, view.base_center) <= 24 * 24
                    && fighting_profile(profiles, u).is_some_and(|p| {
                        p.hits_ground()
                            && p.repair_range == 0
                            && p.ground_range < 8
                            && !p.flies
                            && !p.parasite
                    })
            })
        };
        if let (Some(tank), Some(infantry)) = (candidate(Kind::Vehicle), candidate(Kind::Infantry))
        {
            let pair = [tank, infantry];
            let cost = force_of(&pair, profiles).value;
            if cost <= most {
                kept.extend([tank.id, infantry.id]);
                home.retain(|u| !kept.contains(&u.id));
            }
        }
    }
    let mut value = ground
        .iter()
        .filter(|u| kept.contains(&u.id))
        .map(|u| super::model::unit_value(profiles, u.type_id, u.hp, &u.cargo))
        .sum::<i64>();
    for unit in home {
        if value >= want {
            break;
        }
        let worth = super::model::unit_value(profiles, unit.type_id, unit.hp, &unit.cargo);
        if capped && value + worth > most {
            continue;
        }
        value += worth;
        kept.push(unit.id);
    }
    kept
}

/// Nearby idle units can relieve a comrade already trading fire. Stay
/// within a short response distance and leave special assignments intact.
fn reinforce<'a>(
    view: &View,
    sim: &Simulation,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    walkers: &[&'a Own],
    air_guard: &[u64],
    defenders: &mut Vec<&'a Own>,
) {
    // Missing health can predate this encounter. Require a combat mission
    // and a visible opponent that can return fire at this position.
    if !walkers
        .iter()
        .any(|u| u.mission == Some(MissionType::Attack))
    {
        return;
    }
    let contacts = super::view::ContactGrid::new(
        view.contacts()
            .filter(|e| e.kind.fights() && !e.invulnerable && e.hp > 0),
    );
    let mut fights = BTreeMap::new();
    for &u in walkers {
        if u.mission != Some(MissionType::Attack) || u.in_team || u.docked {
            continue;
        }
        let Some(p) = fighting_profile(profiles, u) else {
            continue;
        };
        if let Some(e) = contacts
            .within(u.cell, 18)
            .filter(|e| {
                profiles.get(e.type_id).is_some_and(|q| {
                    q.rate_vs(p) > 0
                        && q.ground_range > 0
                        && distance_sq(u.cell, e.cell)
                            <= q.ground_range.saturating_add(1).saturating_pow(2)
                        && !deck_between(sim, (u.cell, u.on_bridge), (e.cell, e.on_bridge))
                })
            })
            .min_by_key(|e| (distance_sq(e.cell, u.cell), e.id))
        {
            fights
                .entry(u.cell)
                .or_insert_with(BTreeMap::new)
                .insert(e.id, e);
        }
    }
    if fights.is_empty() {
        return;
    }
    let unavailable: BTreeSet<_> = air_guard
        .iter()
        .copied()
        .chain(defenders.iter().map(|u| u.id))
        .chain(state.guard.iter().copied())
        .chain(state.fronts.iter().flat_map(|p| p.units.iter().copied()))
        .chain(
            state
                .hunt
                .iter()
                .chain(&state.far_flank)
                .flat_map(|wing| wing.units.iter().copied()),
        )
        .chain(state.trips.iter().flat_map(|trip| trip.passengers.iter().copied()))
        .chain(state.drops.iter().flat_map(|drop| drop.passengers.iter().copied()))
        .chain(state.boarding.values().map(|&(carrier, _)| carrier))
        .chain(state.wave.iter().copied())
        .chain(state.relief.iter().copied())
        .collect();
    for &u in walkers {
        if unavailable.contains(&u.id)
            || orders.held(u.id)
            || u.docked
            || u.deployed
            || u.deploy_transitioning
            || u.in_team
            || state.scout == Some(u.id)
            || state.raiders.contains_key(&u.id)
            || state.boarding.contains_key(&u.id)
            || !matches!(
                u.mission,
                None | Some(MissionType::Guard | MissionType::AreaGuard | MissionType::Sleep)
            )
        {
            continue;
        }
        let Some(p) = fighting_profile(profiles, u) else {
            continue;
        };
        if p.repair_range > 0
            || p.speed <= 0
            || p.ground_range >= 8
            || p.parasite
            || i64::from(u.hp) * 2 < i64::from(p.hp)
        {
            continue;
        }
        let (x, y) = u.cell;
        let lo = (x.saturating_sub(8), y.saturating_sub(8));
        let hi = (x.saturating_add(8), y.saturating_add(8));
        if let Some(enemy) = fights
            .range(lo..=hi)
            .filter(|(cell, _)| distance_sq(**cell, u.cell) <= 8 * 8)
            .flat_map(|(_, targets)| targets.values().copied())
            .filter(|e| {
                distance_sq(u.cell, e.cell) <= 10 * 10
                    && !deck_between(sim, (u.cell, u.on_bridge), (e.cell, e.on_bridge))
                    && unit_reaches(sim, profiles, u, e.cell, 2)
                    && profiles.get(e.type_id).is_some_and(|q| p.rate_vs(q) > 0)
            })
            .min_by_key(|e| (distance_sq(u.cell, e.cell), e.id))
        {
            orders.attack(state, &[u], enemy);
            orders.hold(u.id);
            defenders.push(u);
        }
    }
}

/// Frames infantry sent into a carrier has to get in.
const BOARD_FRAMES: u32 = 900;
/// How far from a carrier, in cells, stands the infantry it takes in: at
/// home, and out with an attack, where the two must be near each other.
const BOARD_CELLS: i32 = 30;
const BOARD_NEAR: i32 = 6;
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
/// Admit vehicles and ships below 80% HP. Active repairs can finish.
fn needs_repair(hp: i32, max: i32) -> bool {
    hp > 0 && i64::from(hp) * 5 < i64::from(max) * 4
}

/// How far the repairer travels and how far the patient must be from danger.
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

// The first wing shares its slot with ordinary hunts. Drop stale orders
// before other missions reserve their units. A retreat can keep both wings.
fn prepare_flanks(state: &mut ArmyState, tuning: &BrainTuning) {
    if tuning.multi_tactics && matches!(state.mode, Mode::Gather | Mode::Advance) {
        // During an advance the first flank can only form on the next turn.
        // A hunt issued on the launch frame still belongs to the gathering army.
        if state.hunt.as_ref().is_some_and(|h| {
            h.frame < state.mode_frame
                || (state.mode == Mode::Advance && h.frame == state.mode_frame)
        }) {
            state.hunt = None;
        }
        if state
            .far_flank
            .as_ref()
            .is_some_and(|h| h.frame < state.mode_frame)
        {
            state.far_flank = None;
        }
    }
    if state.mode == Mode::Gather || !tuning.next_gen || !tuning.multi_tactics || tuning.turtle {
        state.far_flank = None;
    }
    // Older games saved the first wing in selection order.
    if state.mode != Mode::Gather {
        for wing in state.hunt.iter_mut().chain(&mut state.far_flank) {
            wing.units.sort_unstable();
        }
    }
}

fn on_flank(state: &ArmyState, unit: u64) -> bool {
    state.mode != Mode::Gather
        && state
            .hunt
            .iter()
            .chain(&state.far_flank)
            .any(|wing| wing.units.binary_search(&unit).is_ok())
}

/// Whether `unit` is out with the attack under way, or on its way to it.
pub(super) fn out_with_attack(state: &ArmyState, unit: u64) -> bool {
    fronts::committed(state, unit)
        || on_flank(state, unit)
        || (state.mode == Mode::Advance
            && (state.wave.contains(&unit) || state.relief.contains(&unit)))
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
fn seats_left(profile: &Profile, carrier: &Own, state: &ArmyState, view: &View, profiles: &Profiles) -> i32 {
    if profile.no_manual_enter {
        return 0;
    }
    if profile.gunner {
        return i32::from(carrier.passengers == 0 && !state.boarding.values().any(|t|t.0 == carrier.id));
    }
    if !profile.open_topped {return 0}
    let available = profile.passengers.saturating_sub(carrier.passengers as i32);
    let extra = carrier.cargo.iter().map(|&ty| fire_team::size(profile,profiles,ty)-1);
    let inbound = state.boarding.iter().filter(|(_,t)| t.0 == carrier.id)
        .map(|(&id,_)| view.unit(id).map_or(1,|u| fire_team::size(profile,profiles,u.type_id)));
    extra.chain(inbound).fold(available,i32::saturating_sub).max(0)
}

/// The house's `Gunner=` carriers, and how many of them have a gunner
/// aboard or on its way in (`CrewPlan=`, [`super::crew_plan::may_crew`]).
fn gunner_carriers(
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
) -> (i64, i64) {
    if !tuning.crew_plan {
        return (0, 0);
    }
    let mut carriers = 0;
    let mut crewed = 0;
    for unit in view.own.iter().filter(|unit| unit.kind.fights()) {
        if !profiles
            .get(unit.type_id)
            .is_some_and(|p| p.gunner && !p.no_manual_enter)
        {
            continue;
        }
        carriers += 1;
        if unit.passengers > 0 || state.boarding.values().any(|&(to, _)| to == unit.id) {
            crewed += 1;
        }
    }
    (carriers, crewed)
}

/// Production needs the current fleet's limit for repairers and the
/// expanded fleet's limit when planning a new carrier with its crew.
pub(super) struct FreeSeats {
    pub gunners: Vec<(u64, InternedId)>,
    pub riders: Vec<fire_team::Vacancy>,
    pub can_crew_existing: bool,
    pub can_crew_new: bool,
}

/// Whether the C4 commando `unit` has a charge to plant (`MultiTactics=`,
/// [`tactics::manage_c4`]): a building it plants on stands in its reach.
fn c4_job(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    unit: &Own,
) -> bool {
    tuning.multi_tactics
        && profiles.get(unit.type_id).is_some_and(|p| p.c4)
        && tactics::c4_target(sim, view, profiles, unit).is_some()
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
/// With `CrewPlan=`, past ten `Gunner=` carriers only the gunners' seats
/// that leave more than half of them empty
/// ([`super::crew_plan::may_crew`]).
pub(super) fn free_seats(
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
) -> FreeSeats {
    let mut kept = repair_need(view, profiles, tuning, state).map_or(0, |need| need.more);
    let (carriers, mut crewed) = gunner_carriers(view, profiles, tuning, state);
    let can_crew_existing = !tuning.crew_plan || super::crew_plan::may_crew(carriers, crewed);
    let can_crew_new = !tuning.crew_plan || super::crew_plan::may_crew(carriers + 1, crewed);
    let mut gunners = Vec::new();
    let mut riders = Vec::new();
    for unit in view.army().filter(|unit| can_board(state, unit)) {
        let Some(profile) = profiles.get(unit.type_id) else {
            continue;
        };
        let left = seats_left(profile, unit, state, view, profiles);
        if profile.gunner && left > 0 {
            if tuning.crew_plan {
                if !super::crew_plan::may_crew(carriers, crewed) {
                    continue;
                }
                crewed += 1;
            }
            if kept > 0
                && profiles
                    .repair_kit()
                    .is_some_and(|(carrier, _, _)| carrier == unit.type_id)
            {
                kept -= 1;
                continue;
            }
            gunners.push((unit.id, unit.type_id));
        } else if profile.open_topped && left > 0 {
            let need = if tuning.next_gen && tuning.crew_plan && fire_team::carrier(profile)
                && fire_team::at_home(view, profiles, unit.cell)
            {
                fire_team::missing(unit, profiles, view, state)
            } else { 0 };
            riders.push(fire_team::Vacancy { car: unit.type_id, room: left, need });
        }
    }
    FreeSeats {
        gunners,
        riders,
        can_crew_existing,
        can_crew_new,
    }
}

/// The repairers the army wants (`FillCarriers=`): `Gunner=` carriers with
/// the gunner that makes them mend vehicles (an IFV with an engineer), one
/// for each `REPAIR_VALUE` credits of vehicles they mend, at most
/// `REPAIRERS_MOST`.
pub(crate) struct RepairNeed {
    pub carrier: InternedId,
    /// How many more than it has and has on the way.
    pub more: i64,
    pub unstaffed: bool,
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
    // Budget for patients at any production or service site. A crew
    // dispatched to the shore still counts against its local demand.
    let sites: Vec<_> = view.own.iter().filter(|b| b.kind.building()
        && profiles.get(b.type_id).is_some_and(|p| p.factory.is_some()
            || p.construction_yard || p.repairs)).map(|b| b.cell).collect();
    let near_site = |unit: &Own, radius: i32| {
        let near = |&cell: &(u16, u16)| distance_sq(unit.cell, cell) <= radius * radius;
        if sites.is_empty() { near(&view.base_center) } else { sites.iter().any(near) }
    };
    let mut patients = 0_i64;
    let mut surface_fleet = 0_i64;
    let mut local = 0_i64;
    for unit in view.army() {
        let Some(profile) = fighting_profile(profiles, unit) else {
            continue;
        };
        if profile.repairs() {
            // An engineer travelling to a capture is not a home mechanic.
            if !tuning.next_gen || (!insertion::reserved(state, unit.id)
                && !tech_rides::committed_to_trip(view, state, unit)
                && state.tech_ride.is_none_or(|ride| ride.carrier != unit.id)
                && !out_with_attack(state, unit.id))
            {
                have += 1;
                local += i64::from(recovery::home_crew(view, state, unit)
                    && (near_site(unit, shore::COAST)
                        || state.repair_queue.values().any(|q| q.0 == unit.id)));
            }
        } else if kit.repair[profile.armor] > 0 {
            let surface = tuning.next_gen && unit.kind == Kind::Naval && !profile.underwater
                && kit.repair_range >= 1
                && (near_site(unit, shore::COAST)
                    || state.repair_queue.contains_key(&unit.id) && near_site(unit, 2 * shore::COAST));
            surface_fleet += i64::from(surface);
            if unit.kind == Kind::Vehicle {
                value += i64::from(profile.cost);
            }
            if tuning.next_gen
                && !state.repair_queue.get(&unit.id).is_some_and(|q| q.0 == unit.id)
                && (surface || unit.kind == Kind::Vehicle && near_site(unit, 26))
                && profiles.get(unit.type_id).is_some_and(|hull| needs_repair(unit.hp, hull.hp))
            {
                patients += 1;
            }
        }
    }
    // Gunners on their way into a carrier that make it a repairer.
    for (&id, &(to, _)) in &state.boarding {
        if let Some(car) = view.unit(to).filter(|u| u.type_id == carrier)
            && view.unit(id).is_some_and(|r| profiles.repairs_in(carrier, r.type_id))
        {
            have += 1;
            local += i64::from(near_site(car, shore::COAST));
        }
    }
    // Budget for one active repair and one waiting patient per crew.
    // A damaged surface fleet can justify crews even without a tank column.
    let field = (value / REPAIR_VALUE).min(REPAIRERS_MOST) - have;
    // Keep one shore crew available for a working surface fleet. A bay
    // finishing its last patient must not cancel a replacement engineer.
    let standby = surface_fleet >= 3;
    let home = ((patients + 1) / 2).max(i64::from(standby)).min(REPAIRERS_MOST) - local;
    Some(RepairNeed {
        carrier,
        more: field.max(home).max(0),
        unstaffed: tuning.next_gen && local == 0 && (patients > 0 || standby),
    })
}

pub(super) fn free_mechanic(view: &View, state: &ArmyState, unit: &Own) -> bool {
    unit.kind == Kind::Engineer && !unit.in_team && !unit.docked
        && !state.boarding.contains_key(&unit.id) && !state.hut_trips.contains_key(&unit.id)
        && !tech_rides::committed_to_trip(view, state, unit)
        && state.tech_ride.is_none_or(|r| r.engineer != unit.id)
        && !insertion::reserved(state, unit.id) && unit.mission != Some(MissionType::Capture)
}

pub(super) fn can_staff(
    sim: &Simulation, rules: &RuleSet, profiles: &Profiles, state: &ArmyState,
    carrier: &Own, unit: &Own,
) -> bool {
    let reach = board_reach(state, carrier, unit);
    distance_sq(unit.cell, carrier.cell) <= reach * reach
        && tech_rides::fits(sim, rules, carrier, unit)
        && unit_reaches(sim, profiles, unit, carrier.cell, 2)
}

// Reserve the closest empty carriers for engineers, in boarding order.
fn repair_seats<'a>(
    sim: &Simulation, rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &ArmyState,
    candidates: &[&'a Own],
    need: &RepairNeed,
) -> Vec<&'a Own> {
    let mut empty: Vec<&Own> = candidates
        .iter()
        .copied()
        .filter(|unit| unit.type_id == need.carrier && !unit.docked)
        .filter(|unit| !need.unstaffed || recovery::home_crew(view, state, unit)
            || state.boarding.values().any(|&(target, _)| target == unit.id))
        .filter(|unit| {
            profiles
                .get(unit.type_id)
                .is_some_and(|p| seats_left(p, unit, state, view, profiles) > 0)
        })
        .collect();
    // A more distant seat may be the only one the engineer can board.
    // Rank pairs before truncation in both raid selection and loading.
    empty.sort_by_cached_key(|unit| {
        let ready = need.unstaffed && view.own.iter().any(|u|
            free_mechanic(view, state, u) && profiles.repairs_in(unit.type_id, u.type_id)
                && can_staff(sim, rules, profiles, state, unit, u));
        (!ready, distance_sq(unit.cell, view.base_center), unit.id)
    });
    empty.truncate(usize::try_from(need.more).unwrap_or(0));
    empty
}

/// `army` with `unit` aboard `carrier`, as its gunner or firing out of it;
/// false where it does neither.
fn board(army: &mut Force, profiles: &Profiles, unit: &Own, carrier: &Own) -> bool {
    super::crew_plan::board(
        army,
        profiles,
        unit.type_id,
        unit.hp,
        carrier.type_id,
        carrier.hp,
    )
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
/// and aircraft come, none where deployed infantry can do the same job.
/// With CrewPlan enabled the passenger must select a combat weapon.
/// Commandos with a charge to plant stay out. Past ten IFVs more than
/// half stay empty, including those reserved for repairs.
/// At home they walk across the base to it; out with an attack only infantry
/// close by goes in. The carrier stops for them. Returns the units on their
/// way in, which the army leaves be.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn fill_carriers(
    sim: &Simulation,
    rules: &RuleSet,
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
        .filter(|unit| unit.kind == Kind::Engineer && !unit.in_team && !unit.docked && !orders.held(unit.id))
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
                        && profiles.get(carrier.type_id).is_some_and(|p| {
                            !p.no_manual_enter && (p.gunner || (p.open_topped
                                && unit.kind == Kind::Infantry
                                && (sim.can_enter_transport(rules, unit.id, carrier.id)
                                    || (tuning.next_gen && fire_team::carrier(p)
                                        && tech_rides::fits_type(sim, rules, carrier, unit.type_id)))))
                        })
                })
        })
        .collect();

    // With `CrewPlan=`, past ten `Gunner=` carriers more than half stay
    // empty ([`super::crew_plan::may_crew`]).
    let (gunners, mut crewed) = gunner_carriers(view, profiles, tuning, state);
    let crew_room = |crewed: i64| !tuning.crew_plan || super::crew_plan::may_crew(gunners, crewed);

    // The repairers first: engineers into the empty carriers farthest back.
    let mut kept: Vec<u64> = Vec::new();
    if let Some(need) = repair_need(view, profiles, tuning, state)
        && need.more > 0
    {
        let empty = repair_seats(sim, rules, view, profiles, state, free, &need);
        let mut idle: Vec<&Own> = engineers
            .iter()
            .copied()
            .filter(|unit| {
                profiles.repairs_in(need.carrier, unit.type_id)
                    && !state.boarding.contains_key(&unit.id)
                    && (!need.unstaffed || free_mechanic(view, state, unit))
            })
            .collect();
        for (seat, carrier) in empty.into_iter().enumerate() {
            if !(seat == 0 && need.unstaffed) && !crew_room(crewed) {
                break;
            }
            crewed += 1;
            let nearest = idle
                .iter()
                .enumerate()
                .filter(|(_, unit)| can_staff(sim, rules, profiles, state, carrier, unit))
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

    let mut declined = BTreeSet::new();
    let carriers: Vec<(&Own, &Profile)> = free
        .iter()
        .copied()
        .filter(|unit| !unit.docked && !kept.contains(&unit.id))
        .filter_map(|unit| Some((unit, profiles.get(unit.type_id)?)))
        .filter(|&(unit, profile)| seats_left(profile, unit, state, view, profiles) > 0)
        .collect();
    if !carriers.is_empty() {
        let enemy = super::production::planning_enemy(view, memory, profiles, tuning, sim).whole;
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
        // With `CrewPlan=`, a SEAL or Tanya with a charge to plant mans no
        // IFV.
        let planting: Vec<u64> = if tuning.crew_plan {
            crew.iter()
                .filter(|unit| c4_job(sim, view, profiles, tuning, unit))
                .map(|unit| unit.id)
                .collect()
        } else {
            Vec::new()
        };
        // The army as it will be with the infantry on its way in aboard.
        let mut army = army_force.clone();
        for (&id, &(to, _)) in &state.boarding {
            if let (Some(unit), Some(carrier)) = (find(id), find(to)) {
                board(&mut army, profiles, unit, carrier);
            }
        }
        let mut current = edge(&army, &enemy, profiles);
        for &(carrier, profile) in &carriers {
            let mut left = seats_left(profile, carrier, state, view, profiles);
            while left > 0 && !enemy.is_empty() {
                if profile.gunner && !crew_room(crewed) {
                    break;
                }
                let need = if tuning.next_gen && tuning.crew_plan && barracks && fire_team::carrier(profile) {
                    fire_team::missing(carrier, profiles, view, state)
                } else {0};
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
                    let size = fire_team::size(profile, profiles, unit.type_id);
                    if size > left || (left - size < need.count_ones() as i32
                        && fire_team::role(profiles,carrier.type_id,unit.type_id) & need == 0
                        && fire_team::save_seat(sim,rules,profiles,view,carrier,state,need,left-size))
                    {
                        continue;
                    }
                    if profile.open_topped && !profile.gunner
                        && !sim.can_enter_transport(rules, unit.id, carrier.id)
                    {
                        continue;
                    }
                    if profile.gunner && planting.contains(&unit.id) {
                        continue;
                    }
                    if tried.contains(&unit.type_id) {
                        continue;
                    }
                    tried.push(unit.type_id);
                    if profile.gunner && tuning.next_gen && tuning.crew_plan
                        && gunner_cover::keep_missiles(sim, rules, profiles, view, carrier, unit.type_id)
                    {
                        declined.insert(carrier.id);
                        continue;
                    }
                    if !unit_reaches(sim, profiles, unit, carrier.cell, 2) {
                        continue;
                    }
                    // With `CrewPlan=`, weighed against it walking beside
                    // the carrier's hull ([`super::crew_plan::aboard`]).
                    let weighed = if tuning.crew_plan {
                        super::crew_plan::aboard(
                            &army,
                            &enemy,
                            profiles,
                            unit.type_id,
                            unit.hp,
                            carrier.type_id,
                            carrier.hp,
                        )
                    } else {
                        let mut with = army.clone();
                        board(&mut with, profiles, unit, carrier)
                            .then(|| (edge(&with, &enemy, profiles) - current, current, with))
                    };
                    let Some((gain, against, with)) = weighed else {
                        continue;
                    };
                    if need & fire_team::role(profiles, carrier.type_id, unit.type_id) == 2
                        && fire_team::bomber_alert(profiles, view)
                    {
                        best = Some((gain, index, with));
                        break;
                    }
                    if super::crew_plan::gains(gain, against)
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
                if profile.gunner {
                    crewed += 1;
                }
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
                left -= fire_team::size(profile, profiles, unit.type_id);
            }
        }
    }
    // Each goes in, its carrier stopping for it, out of the army while it is
    // at home.
    let mut crewing = Vec::new();
    let mut crews = BTreeMap::<u64, Vec<&Own>>::new();
    for (&id, &(to, _)) in &state.boarding {
        if let Some(unit) = find(id) {
            crews.entry(to).or_default().push(unit);
        }
    }
    for (to, riders) in crews {
        let Some(carrier) = find(to) else { continue };
        if orders.held(to) || !orders.reserve(to, Duty::Crew) {
            continue;
        }
        // A single stop serves every assigned rider. Holding the vehicle
        // after the first passenger used to silence the rest of the group.
        if profiles.get(carrier.type_id).is_some_and(|p| p.open_topped && !p.gunner) {
            if !carrier.docked && !orders.firing(carrier.id) {
                let post = fire_team::loading_post(sim, profiles, state, orders, carrier);
                orders.during(Duty::Crew, |o| o.park(state, carrier, post));
            }
            let ready: Vec<_> = riders.iter().copied()
                .filter(|u| sim.can_enter_transport(rules, u.id, to)).collect();
            orders.during(Duty::Crew, |o| o.enter(state, &ready, to));
        } else {
            orders.enter(state, &riders, to);
            orders.during(Duty::Crew, |o| o.move_to(state, &[carrier], carrier.cell));
        }
        orders.hold(to);
        for rider in &riders {
            if state.orders.get(&rider.id).is_some_and(|o| o.kind == ENTER && o.target == to) {
                orders.hold(rider.id);
            }
        }
        crewing.extend(riders.iter().map(|unit| unit.id));
        if can_board(state, carrier) {
            crewing.push(to);
        }
    }
    // A carrier with seats free waits at the rally point, once and for a
    // while, for the infantry it was built to carry, which the barracks
    // builds first ([`free_seats`]); the carriers kept for repairers wait
    // for their engineers. Out of the army meanwhile, it neither sets out
    // nor counts in the odds.
    state.crew_wait.retain(|id, _| view.unit(*id).is_some());
    if barracks {
        let mut posts = BTreeSet::new();
        for &carrier in free {
            if carrier.docked || crewing.contains(&carrier.id) || !can_board(state, carrier) {
                continue;
            }
            let Some(profile) = profiles.get(carrier.type_id) else {
                continue;
            };
            if seats_left(profile, carrier, state, view, profiles) <= 0 {
                continue;
            }
            // Past ten, a `Gunner=` carrier waits only for a seat that leaves
            // more than half of them empty; those kept for repairers have one.
            if profile.gunner && !kept.contains(&carrier.id) {
                // A declined gunner cannot justify an empty trip to rally.
                if declined.contains(&carrier.id) {
                    state.crew_wait.remove(&carrier.id);
                    continue;
                }
                if !crew_room(crewed) {
                    continue;
                }
                crewed += 1;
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
            if tuning.next_gen && tuning.crew_plan && fire_team::carrier(profile) {
                // No forward rally while waiting for a fighting crew. The
                // timeout frees specialist seats, never an unfinished team.
                if !orders.held(carrier.id) && orders.reserve(carrier.id, Duty::Crew) {
                    if !orders.firing(carrier.id) {
                        let post = fire_team::loading_post(sim, profiles, state, orders, carrier);
                        orders.during(Duty::Crew, |o| o.park(state, carrier, post));
                    }
                    orders.hold(carrier.id);
                }
                crewing.push(carrier.id);
                continue;
            }
            if frame.saturating_sub(since) >= CREW_WAIT_FRAMES {
                continue;
            }
            if !orders.reserve(carrier.id, Duty::Crew) { continue; }
            if distance_sq(carrier.cell, state.rally) > CREW_RALLY_CELLS * CREW_RALLY_CELLS {
                let post = if tuning.next_gen {
                    fire_team::crew_post(sim, profiles, state, orders, carrier, &posts)
                } else {
                    Some(state.rally)
                };
                if let Some(at) = post {
                    posts.insert(at);
                    orders.during(Duty::Crew, |o| o.move_to(state, &[carrier], at));
                }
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
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&Own],
    main: &[&Own],
    coordinated: bool,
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
    // Gathering splits the force between posts. Its centroid jumps
    // whenever a responder leaves or rejoins, even with a stationary rally.
    let behind = if state.mode == Mode::Gather {
        middle.map(|_| state.rally)
    } else {
        middle.map(|cell| toward(cell, state.rally, REPAIR_BEHIND))
    };
    let safe = |cell: (u16, u16)| {
        !view.seen.iter().any(|enemy| {
            enemy.kind.fights() && distance_sq(enemy.cell, cell) <= REPAIR_SAFE * REPAIR_SAFE
        })
    };
    let mut mended: Vec<u64> = Vec::new();
    for (repairer, kit) in &repairers {
        let current = sim.entities().attack_target_of(repairer.id).and_then(|t| t.object_id());
        if coordinated && orders.held(repairer.id) {
            continue;
        }
        let hurt = vehicles
            .iter()
            .copied()
            .filter(|unit| !mended.contains(&unit.id))
            .filter(|unit| distance_sq(unit.cell, repairer.cell) <= REPAIR_CELLS * REPAIR_CELLS)
            .filter_map(|unit| {
                let profile = profiles.get(unit.type_id)?;
                let missing = i64::from(profile.hp - unit.hp.clamp(0, profile.hp));
                (kit.repair[profile.armor] > 0
                    && missing > 0 && (current == Some(unit.id) || needs_repair(unit.hp, profile.hp))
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
                    !coordinated || !recovery::heals(sim, rules, unit.id),
                    current == Some(unit.id), worth,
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
        } else if coordinated && state.mode == Mode::Gather && safe(repairer.cell)
            && vehicles.iter().any(|u| distance_sq(u.cell, repairer.cell) <= 36)
        {
            tasks::settle(sim, state, orders, repairer);
        } else if let Some(spot) = behind
            && safe(spot)
            && distance_sq(repairer.cell, spot) > 100
            && !(state.mode == Mode::Gather && safe(repairer.cell)
                && vehicles.iter().any(|u| distance_sq(u.cell, repairer.cell) <= 36))
        {
            orders.reposition(state, repairer, spot);
        }
        if coordinated {
            orders.hold(repairer.id);
        }
    }
    repairers.iter().map(|(repairer, _)| repairer.id).collect()
}

/// Infantry that fights better deployed (a GI against anything, a Guardian
/// GI against vehicles and aircraft) deploys where an enemy its deployed
/// weapon hurts more is in reach, and holds there while one is: the army's
/// orders pass it by meanwhile. With no such enemy near it takes its orders
/// again, and an order to move on undeploys it. A retreat takes all of it.
#[allow(clippy::too_many_arguments)]
fn deploy_infantry(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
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
    let mut waiting: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| {
            state
                .crew_wait
                .get(&unit.id)
                .is_some_and(|&since| view.frame.saturating_sub(since) < CREW_WAIT_FRAMES)
                && profiles
                    .get(unit.type_id)
                    .is_some_and(|profile| seats_left(profile, unit, state, view, profiles) > 0)
        })
        .collect();
    if !waiting.is_empty() {
        let (gunners, mut crewed) = gunner_carriers(view, profiles, tuning, state);
        if let Some(need) = repair_need(view, profiles, tuning, state)
            && need.more > 0
        {
            let reserved = repair_seats(sim, rules, view, profiles, state, &waiting, &need);
            crewed += reserved.len() as i64;
            waiting.retain(|unit| !reserved.iter().any(|seat| seat.id == unit.id));
        }
        // The fleet can grow past the crew limit while an old wait is live.
        // Riding in an open transport does not use a gunner allowance.
        waiting.retain(|unit| {
            if !tuning.crew_plan || !profiles.get(unit.type_id).is_some_and(|p| p.gunner) {
                return true;
            }
            let room = super::crew_plan::may_crew(gunners, crewed);
            crewed += i64::from(room);
            room
        });
    }
    let mut available = Vec::new();
    for unit in view.own.iter().filter(|unit| {
        unit.kind == Kind::Infantry
            && !unit.in_team
            && !unit.docked
            && Some(unit.id) != scout
            && !boarding.contains(&unit.id)
            && !drop_boarding.contains(&unit.id)
    }) {
        if orders.held(unit.id) {
            continue;
        }
        let Some(profile) = profiles.get(unit.type_id).filter(|profile| profile.deploys) else {
            continue;
        };
        // Only a seat this infantry may take should keep it from deploying.
        if !unit.deployed
            && waiting.iter().any(|carrier| {
                if distance_sq(carrier.cell, unit.cell) > BOARD_CELLS * BOARD_CELLS {
                    return false;
                }
                let gunner = Part::Gunner(carrier.type_id, unit.type_id);
                let rider = Part::Rider(carrier.type_id, unit.type_id);
                let can_man = if tuning.crew_plan {
                    profiles.combat_gunner(carrier.type_id, unit.type_id)
                        && !(tuning.next_gen && gunner_cover::keep_missiles(
                            sim, rules, profiles, view, carrier, unit.type_id,
                        ))
                } else {
                    profiles.part(gunner).is_some()
                };
                can_man || profiles.part(rider).is_some()
            })
        {
            continue;
        }
        let reach = profile.deployed_range + 1;
        let is_raider = state.raiders.contains_key(&unit.id);
        let sentry = line_guard::enabled(tuning) && line_guard::guard(profile);
        let in_range = |enemy: &Seen| {
            let r = if enemy.kind == Kind::Building { profile.deployed_range } else { reach };
            (enemy.kind.fights()
                || enemy.kind == Kind::Defense
                || (is_raider && enemy.kind == Kind::Building))
                && distance_sq(enemy.cell, unit.cell) <= r * r
                && !deck_between(sim, (unit.cell, unit.on_bridge), (enemy.cell, enemy.on_bridge))
                && profiles
                    .get(enemy.type_id)
                    .is_some_and(|their| profile.deploy_gain(their) > 0)
        };
        if !view.seen.iter().any(in_range) && !(sentry && view.formation_members().any(in_range)) {
            if sentry {
                available.push(unit);
            }
            continue;
        }
        orders.hold(unit.id);
        if !unit.deployed {
            orders.deploy(state, unit);
            *deploying.entry(unit.type_id).or_default() += 1;
            place.get_or_insert(unit.cell);
        }
    }
    if !available.is_empty() {
        line_guard::post(sim, view, profiles, state, orders, available);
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
#[path = "army/objective_tests.rs"]
mod objective_tests;

#[cfg(all(test, tests_sim_commander))]
#[path = "army/formation_tests.rs"]
mod formation_tests;

#[cfg(all(test, tests_sim_commander))]
#[path = "army_tests.rs"]
mod tests;
