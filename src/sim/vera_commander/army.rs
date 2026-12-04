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

use serde::{Deserialize, Serialize};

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

/// What the land army is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum Mode {
    #[default]
    Gather,
    Advance,
    Retreat,
}

/// The last order a unit got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct LastOrder {
    pub kind: u8,
    pub target: u64,
    pub frame: u32,
}

/// An engineer's way to a bridge repair hut: the hut, where it stands,
/// since when the engineer goes there, and the nearest it came to it
/// (squared cells) and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct HutTrip {
    pub hut: u64,
    pub cell: (u16, u16),
    pub since: u32,
    pub nearest: i32,
    pub nearer_at: u32,
}

const MOVE: u8 = 1;
const ATTACK_MOVE: u8 = 2;
const ATTACK: u8 = 3;
const CAPTURE: u8 = 4;
const ENTER: u8 = 5;
const DEPLOY: u8 = 6;
const FIRE_CELL: u8 = 7;

/// A leg of a transport's trip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum Leg {
    /// Its passengers walk in.
    Boarding,
    /// Loaded, it waits for the others.
    Ready,
    /// It drives to the landing place.
    Crossing,
    /// It unloads there.
    Landing,
    /// It drives home.
    Returning,
}

/// One transport's trip over the water.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Trip {
    pub transport: u64,
    pub passengers: Vec<u64>,
    pub leg: Leg,
    /// When the leg began.
    pub frame: u32,
}

/// A flying transport's drop ([`air_drops`]): the infantry it carries, the
/// enemy building they go for, where it lands, its way there and how far it
/// has got.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Drop {
    pub lift: u64,
    pub passengers: Vec<u64>,
    pub target: u64,
    pub landing: (u16, u16),
    /// The turns of its way to the landing, around the anti-aircraft fire it
    /// knows of.
    pub turns: Vec<(u16, u16)>,
    pub leg: Leg,
    /// When the leg began.
    pub frame: u32,
}

/// A place where an attack was beaten back (`Repulses=`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Repulse {
    pub cell: (u16, u16),
    pub frame: u32,
    /// The enemy that beat it there: each unit's type and health.
    pub enemy: Vec<(InternedId, i32)>,
}

/// The army's state between thinks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct ArmyState {
    pub mode: Mode,
    pub mode_frame: u32,
    /// The enemy building the attack aims at.
    pub target: Option<u64>,
    pub target_cell: (u16, u16),
    /// The cell the army moves to now.
    pub step: (u16, u16),
    pub step_frame: u32,
    pub rally: (u16, u16),
    pub scout: Option<u64>,
    pub scout_cell: (u16, u16),
    pub scout_frame: u32,
    /// Whether its land units reach the enemy base, and when it last looked.
    pub land_reach: Option<bool>,
    pub naval_reach: Option<bool>,
    pub reach_frame: u32,
    pub reach_cell: (u16, u16),
    pub strike_target: Option<u64>,
    pub naval_target: Option<u64>,
    pub orders: BTreeMap<u64, LastOrder>,
    pub factories_rally: (u16, u16),
    /// Transports on their way.
    pub trips: Vec<Trip>,
    /// Where transports land their passengers, and the building it is for.
    pub landing: Option<(u16, u16)>,
    pub landing_target: Option<u64>,
    /// The army found nothing more to look at: the commander forgets what
    /// it explored and looks again, once in `EXPLORE_FRAMES`.
    pub explore_again: bool,
    pub explore_frame: u32,
    /// When an attack last fell back.
    pub retreat_frame: u32,
    /// The attack under way, for its report when it ends.
    pub attack: Option<AttackRecord>,
    /// The units of the attack under way: those that set out and those that
    /// caught up with them.
    pub wave: Vec<u64>,
    /// Units sent after the wave together.
    pub relief: Vec<u64>,
    /// When the attack last broke something or came closer to its target,
    /// what the commander had destroyed then, and how far it was.
    pub progress_frame: u32,
    pub progress_destroyed: i64,
    pub progress_distance: i32,
    /// Targets an attack stalled at, and the frame until which the army
    /// leaves each be.
    pub avoid: Vec<(u64, u32)>,
    /// How much better than `AttackPercent=` the odds must look, in percent:
    /// attacks that lost more than they broke raise it, attacks that broke
    /// twice what they lost lower it, and it wears off while the army waits.
    pub doubt: i64,
    /// When the doubt last changed.
    #[serde(default)]
    pub doubt_frame: u32,
    /// The share of its attacks' odds it does not trust, in percent
    /// (`TrustOdds=`): its attacks this match that lost more than they
    /// broke raised it ([`trust_after`]). It wears off while the army
    /// waits, as the doubt does.
    #[serde(default)]
    pub distrust: i64,
    /// The leaning of the attack being prepared, rolled after each launch:
    /// it picks among choices about equally good. 0: not rolled yet.
    #[serde(default)]
    pub lean: u32,
    /// Where an attack comes in from a flank: the cell it passes first.
    #[serde(default)]
    pub via: Option<(u16, u16)>,
    /// Its engineers on their way to mend a bridge, each by its id.
    #[serde(default)]
    pub hut_trips: BTreeMap<u64, HutTrip>,
    /// Bridge repair huts an engineer gave up on its way to, and when:
    /// its engineers leave them a while.
    #[serde(default)]
    pub hut_fails: Vec<(u64, u32)>,
    /// Buildings an attack stalled at once, and those it stalled at twice:
    /// the land army cannot get at them (a shipyard out on the water, a
    /// building past a broken bridge), so only fliers, ships and transports
    /// go for them.
    #[serde(default)]
    pub stalled: Vec<u64>,
    #[serde(default)]
    pub unreachable: Vec<u64>,
    /// The turns left of the way the attack takes around the enemy defenses
    /// (`Routes=`); the first is [`Self::via`].
    #[serde(default)]
    pub route: Vec<(u16, u16)>,
    /// The ways into the base from the enemy: where each comes near it, the
    /// shortest first, and when they were last found.
    #[serde(default)]
    pub gates: Vec<(u16, u16)>,
    #[serde(default)]
    pub gates_frame: u32,
    /// The units that watch the ways in, each at its gate, and when the last
    /// one was posted.
    #[serde(default)]
    pub pickets: Vec<(u64, (u16, u16))>,
    #[serde(default)]
    pub picket_frame: u32,
    /// The map's ore fields, a cell of each block that holds ore, and when
    /// they were last found.
    #[serde(default)]
    pub ore: Vec<(u16, u16)>,
    #[serde(default)]
    pub ore_frame: u32,
    /// The victim each terror drone goes after.
    #[serde(default)]
    pub prey: BTreeMap<u64, u64>,
    /// The worth of the biggest raid on the base lately, and when it came.
    #[serde(default)]
    pub raid: i64,
    #[serde(default)]
    pub raid_frame: u32,
    /// The units kept home while the attack is out.
    #[serde(default)]
    pub guard: Vec<u64>,
    /// Where the army gathers to clear the ground at a broken bridge's hut
    /// that an engineer cannot get to alive, while that bridge is the land
    /// army's only way to the enemy.
    #[serde(default)]
    pub escort: Option<(u16, u16)>,
    /// Infantry on its way into a carrier it fires from ([`fill_carriers`]):
    /// the carrier, and when it was sent.
    #[serde(default)]
    pub boarding: BTreeMap<u64, (u64, u32)>,
    /// The frame each carrier began to wait at home for the infantry it
    /// fires with ([`fill_carriers`]): a carrier waits once.
    #[serde(default)]
    pub crew_wait: BTreeMap<u64, u32>,
    /// Flying transports' drops ([`air_drops`]).
    #[serde(default)]
    pub drops: Vec<Drop>,
    /// Landings where a drop failed lately, and when (`DropLessons=`).
    #[serde(default)]
    pub drop_fails: Vec<((u16, u16), u32)>,
    /// What its army was worth at the start of the match (`HiddenArmy=`).
    #[serde(default)]
    pub start_army: i64,
    /// Infantry a drop set down, and the enemy building each goes for.
    #[serde(default)]
    pub raiders: BTreeMap<u64, u64>,
    /// A drop would pay with a flying transport the army does not have:
    /// its war factory builds one.
    #[serde(default)]
    pub lift_wanted: bool,
    /// Where its attacks were beaten back lately, the latest last
    /// (`Repulses=`).
    #[serde(default)]
    pub repulses: Vec<Repulse>,
    /// The deck cell of the bridge it fires on to drop the enemy on it, and
    /// since when (`BlowBridges=`).
    #[serde(default)]
    pub blowing: Option<((u16, u16), u32)>,
    /// Bridges it broke, a deck cell of each and when: its engineers leave
    /// them broken while its land army reaches the enemy.
    #[serde(default)]
    pub blown: Vec<((u16, u16), u32)>,
    /// The enemy groups it has seen lately (`ReadGroups=`).
    #[serde(default)]
    pub groups: Vec<EnemyGroup>,
    /// Its fast units' hunt under way (`HuntExposed=`).
    #[serde(default)]
    pub hunt: Option<Hunt>,
    /// Where its hunts were called off lately, with when: the place the
    /// hunters met the enemy, and their prey's.
    #[serde(default)]
    pub hunt_fails: Vec<((u16, u16), u32)>,
}

/// An attack as it set out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct AttackRecord {
    pub frame: u32,
    pub units: Vec<u64>,
    pub value: i64,
    pub odds: i64,
    /// [`Memory::destroyed`] then.
    pub destroyed: i64,
    /// The worth of the defense it weighed against.
    #[serde(default)]
    pub defense: i64,
}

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
/// `DOUBT_FRAMES` takes off.
const DISTRUST_MOST: i64 = 80;
const DISTRUST_STEP: i64 = 10;

/// Enemies destroyed this close to an attack's middle count as its
/// progress.
const PROGRESS_CELLS: i32 = 20;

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
/// The dearest unit that watches the map, and the fewest units the army has
/// before one does.
const WATCH_COST: i32 = 700;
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
pub(crate) struct Orders {
    owner: InternedId,
    tick: u64,
    frame: u32,
    pub groups: Vec<Vec<CommandEnvelope>>,
    /// Units that hold where they stand this think: deployed infantry with
    /// an enemy in reach. Other orders pass them by.
    hold: BTreeSet<u64>,
}

impl Orders {
    pub(crate) fn new(owner: InternedId, tick: u64, frame: u32) -> Self {
        Self {
            owner,
            tick,
            frame,
            groups: Vec::new(),
            hold: BTreeSet::new(),
        }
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
            let idle = !unit.deployed
                && matches!(
                    unit.mission,
                    None | Some(
                        MissionType::Guard
                            | MissionType::AreaGuard
                            | MissionType::Sleep
                            | MissionType::Stop
                            | MissionType::None
                    )
                );
            let away = destination.is_none_or(|cell| distance_sq(cell, unit.cell) > 9);
            let fresh = state
                .orders
                .get(&unit.id)
                .is_some_and(|last| last.kind == kind && last.target == target && (!idle || !away));
            let stale = state.orders.get(&unit.id).is_some_and(|last| {
                last.kind == kind
                    && last.target == target
                    && idle
                    && away
                    && self.frame.saturating_sub(last.frame) > 150
            });
            if !fresh || stale {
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

    pub(crate) fn attack_move(&mut self, state: &mut ArmyState, units: &[&Own], cell: (u16, u16)) {
        let ids = self.needing(state, units, ATTACK_MOVE, cell_key(cell), Some(cell));
        self.push(
            ids.into_iter()
                .map(|entity_id| Command::AttackMove {
                    entity_id,
                    target: None,
                    destination: Some(TargetKind::Cell(cell.0, cell.1)),
                })
                .collect(),
        );
    }

    pub(crate) fn move_to(&mut self, state: &mut ArmyState, units: &[&Own], cell: (u16, u16)) {
        let ids = self.needing(state, units, MOVE, cell_key(cell), Some(cell));
        self.push(
            ids.into_iter()
                .map(|entity_id| Command::Move {
                    entity_id,
                    target_rx: cell.0,
                    target_ry: cell.1,
                })
                .collect(),
        );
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

/// Where a ground unit can go: its `MovementZone=` and the connected zone of
/// its cell, as the path finder's zone map has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reach {
    zone: MovementZone,
    component: ZoneId,
}

impl Reach {
    pub(crate) fn zone(self) -> MovementZone {
        self.zone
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
    let map = sim.map.zone_grid.as_ref()?.map_for(zone)?;
    let component = map.zone_at(cell.0, cell.1, MovementLayer::Ground);
    (component != ZONE_INVALID).then_some(Reach { zone, component })
}

/// `unit`'s reach; a unit on a bridge reaches what the bridge's ends do.
pub(crate) fn reach_of(sim: &Simulation, profiles: &Profiles, unit: &Own) -> Option<Reach> {
    let zone = profiles.get(unit.type_id)?.zone;
    if zone == MovementZone::Fly {
        return None;
    }
    let map = sim.map.zone_grid.as_ref()?.map_for(zone)?;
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
    let Some(map) = sim
        .map
        .zone_grid
        .as_ref()
        .and_then(|grid| grid.map_for(reach.zone))
    else {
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

/// A cell of `zone` near `around`, for a unit of that zone to start from.
fn zone_cell(sim: &Simulation, zone: MovementZone, around: (u16, u16)) -> Option<(u16, u16)> {
    let grid = sim.map.zone_grid.as_ref()?;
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
    let Some(object) = sim.interner.object_type(type_id, rules) else {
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
        } else if object.garrisoned(profile) {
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
        } else if object.garrisoned(profile) {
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

/// Its own buildings infantry occupies and fires out of (a Battle Bunker)
/// near its base get the infantry at home that fires best from them, the
/// nearest first, till they are full or a third of the infantry at home
/// stands in them (`RateGarrisons=`): five GIs in a bunker hold a way in
/// against far more than five in the open. Returns the units on their way in.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn man_bunkers(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    walkers: &[&Own],
    home_radius: i32,
    log: &mut Vec<String>,
) -> Vec<u64> {
    let reach = tuning.base_radius + MANNED_REACH;
    let bunkers: Vec<(&Own, i32)> = view
        .own
        .iter()
        .filter(|object| {
            object.kind.building() && distance_sq(object.cell, view.base_center) <= reach * reach
        })
        .filter_map(|object| {
            let profile = profiles.get(object.type_id)?;
            (profile.occupy_fire
                && object.cargo.len() < usize::try_from(profile.occupants_most).unwrap_or(0))
            .then_some((object, profile.occupants_most))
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
            && bunkers.iter().any(|(bunker, _)| bunker.id == order.target)
        {
            coming.entry(order.target).or_default().push(*unit);
        }
    }
    let on_way: usize = coming.values().map(Vec::len).sum();
    let mut room = ((home.len() + inside) * MANNED_PERCENT / 100).saturating_sub(inside + on_way);
    let mut sent: Vec<u64> = coming.values().flatten().map(|unit| unit.id).collect();
    for &(bunker, most) in &bunkers {
        let going = coming.get(&bunker.id).map_or(0, Vec::len);
        let mut open = usize::try_from(most)
            .unwrap_or(0)
            .saturating_sub(bunker.cargo.len() + going);
        if open == 0 || room == 0 {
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
                    .part(Part::Rider(bunker.type_id, unit.type_id))
                    .is_some()
            })
            .collect();
        able.sort_by_key(|unit| (distance_sq(unit.cell, bunker.cell), unit.id));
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
            "{} infantry go into its {} at {:?} ({} inside)",
            chosen.len(),
            sim.interner.resolve(bunker.type_id),
            bunker.cell,
            bunker.cargo.len()
        ));
        sent.extend(chosen.iter().map(|unit| unit.id));
        // A player garrisons a building with the click that captures one.
        for unit in chosen {
            orders.capture(state, unit, bunker.id);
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
        .houses
        .get(&view.owner)
        .map_or(0, |house| i64::from(house.economy().spent_credits().max(0)));
    let enemies = view.enemies.len().max(1) as i64;
    let hidden = if tuning.hidden_army {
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
            if let Some(type_id) = sim.interner.get(name)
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
            && (profile.kind == Kind::Defense || object.garrisoned(profile))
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
    orders: &mut Orders,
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
    if state.mode == Mode::Gather
        && (state.doubt > 0 || state.distrust > 0)
        && frame.saturating_sub(state.doubt_frame) >= DOUBT_FRAMES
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
    let fliers: Vec<&Own> = view
        .army()
        .filter(|unit| unit.kind == Kind::Air && !airport_bound(profiles, unit))
        .collect();
    let land: Vec<&Own> = walkers.iter().chain(fliers.iter()).copied().collect();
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
            sim.interner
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
    if frame == 0 {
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
    if distance_sq(rally, state.rally) > 16 {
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
        &sim.houses,
        &sim.ext_modules,
        view.owner,
        vera20k_wasm_ext::DOMAIN_PRODUCTION,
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

    // Its own buildings infantry fires out of get infantry from home
    // (`RateGarrisons=`); those on their way in leave the army.
    let manning = if tuning.rate_garrisons {
        man_bunkers(
            sim,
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
        post_pickets(sim, view, profiles, state, orders, &land, home_radius, log)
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
    // A group worth a third of the army on its way in: no attack sets out
    // either.
    let mut threatened = false;
    if !alarms.is_empty() {
        let home: Vec<&Own> = land
            .iter()
            .copied()
            .filter(|unit| distance_sq(unit.cell, view.base_center) <= home_radius * home_radius)
            .collect();
        let home_value = force_of(&home, profiles);
        for alarm in &alarms {
            let cell = alarm.cell;
            let mut static_defense = Force::default();
            for object in &own_buildings {
                if distance_sq(object.cell, cell) <= 100
                    && let Some(profile) = profiles.get(object.type_id)
                    && (object.kind == Kind::Defense
                        || (profile.occupy_fire && !object.cargo.is_empty()))
                {
                    static_defense.add_loaded(profiles, object.type_id, object.hp, &object.cargo);
                }
            }
            let mut home_force = home_value.clone();
            home_force.merge(&static_defense);
            if alarm.approach.is_none() {
                // The raiders alone weigh whether the attack comes home: a
                // group passing a far miner with one unit is no raid on the
                // base by all of it.
                let hold = ratio(&home_force, &alarm.raiders, profiles);
                let big = hold < i64::from(tuning.defend_percent)
                    && alarm.raiders.value * 3 >= army_force.value;
                if state.mode == Mode::Advance && big {
                    log.push(format!(
                        "base raided at {:?}: raid {} vs home {} (ratio {}%), army called home",
                        cell, alarm.raiders.value, home_force.value, hold
                    ));
                    set_mode(state, Mode::Retreat, frame);
                    state.retreat_frame = frame;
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
            pool.sort_by_key(|unit| (distance_sq(unit.cell, cell), unit.id));
            let mut sent = static_defense.clone();
            let mut chosen: Vec<&Own> = Vec::new();
            for unit in pool {
                if ratio(&sent, &alarm.force, profiles) >= i64::from(tuning.defend_percent) {
                    break;
                }
                sent.add_loaded(profiles, unit.type_id, unit.hp, &unit.cargo);
                chosen.push(unit);
            }
            let noted = frame % 300 < tuning.think_frames.max(1) as u32;
            if let Some((asset, at)) = alarm.approach {
                // A group on its way is met only where its units beat it,
                // out of the reach of the enemy defenses; else they wait for
                // it at home.
                let odds = ratio(&sent, &alarm.force, profiles);
                let covered = dangers.is_some_and(|dangers| dangers.defended(cell));
                if odds < i64::from(tuning.defend_percent) || covered {
                    if noted {
                        log.push(format!(
                            "enemy group of {} worth {} heads for its {} at {:?}: not met on its way ({}), its units wait for it",
                            alarm.enemies.len(),
                            alarm.force.value,
                            sim.interner.resolve(asset),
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
                        sim.interner.resolve(asset),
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
            orders.attack_move(state, &chosen, cell);
            defenders.extend(chosen);
        }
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
        sim, view, memory, profiles, dangers, state, orders, &drones, log,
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
    // defenses (`HuntExposed=`); they leave the army meanwhile.
    let hunting = if tuning.hunt_exposed && !tuning.turtle {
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
    } else {
        state.hunt = None;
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
    // Flying transports drop infantry by enemy buildings.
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
            log,
        )
    };
    // Infantry boards the carriers it fires from.
    let free: Vec<&Own> = free
        .into_iter()
        .filter(|unit| !dropping.contains(&unit.id))
        .collect();
    let barracks = super::production::Factories::of(view, profiles, rules, sim).barracks > 0;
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
        .filter(|unit| Some(unit.id) != state.scout)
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
    let (held, main): (Vec<&Own>, Vec<&Own>) = main.into_iter().partition(|unit| {
        tuning.hold_drones
            && profiles
                .get(unit.type_id)
                .is_some_and(|p| p.parasite && !p.naval)
    });
    hold_drones(memory, profiles, state, orders, &held, &main);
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
        // the odds next time.
        let trusted = if tuning.trust_odds {
            let trust = trust_after(100 - state.distrust, &record, lost, destroyed);
            state.distrust = (100 - trust).clamp(0, DISTRUST_MOST);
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
        sim, profiles, view, tuning, state, orders, dangers, home_reach, log,
    );
}

/// Cells the rally point keeps beyond the base's front.
const RALLY_MARGIN: i32 = 6;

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
            .map(|&(count, type_id)| format!("{}x{}", count, sim.interner.resolve(type_id)))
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
    orders: &mut Orders,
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
    orders: &mut Orders,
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
        .collect();
    orders.attack_move(state, &away, post);
    hold_elsewhere(sim, profiles, state, orders, &elsewhere, tuning);
    // Choose the target and weigh the attack.
    let total = force_of(main, profiles).value;
    let target = choose_target(
        sim,
        rules,
        memory,
        profiles,
        tuning,
        buildings,
        bands,
        fliers,
        total,
        &state.avoid,
        &state.unreachable,
        &state.repulses,
        frame,
        state.lean,
    );
    let main_force = force_of(main, profiles);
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
        let way = dangers
            .and_then(|dangers| army_way(sim, profiles, dangers, &group, center, target.cell));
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
        let rested = state.retreat_frame == 0
            || frame.saturating_sub(state.retreat_frame) >= RETREAT_COOLDOWN;
        // The odds each rule asks for, raised by the doubt that attacks
        // which went badly left, and moved a little by the leaning.
        let shift = timing_shift(state.lean);
        let need = |percent: i64| percent * (100 + state.doubt + shift) / 100;
        let gather_frames = (i64::from(tuning.gather_frames)
            + lean_pick(state.lean, 2, (2 * GATHER_SPREAD + 1) as u64) as i64
            - GATHER_SPREAD)
            .max(0) as u32;
        let go = !tuning.turtle
            && rested
            && !raided
            && ((force.value >= i64::from(tuning.min_attack_value)
                && odds >= need(i64::from(tuning.attack_percent)))
                || (force.value >= i64::from(tuning.full_attack_value)
                    && odds >= need(i64::from(tuning.full_attack_percent)))
                || (gathered >= gather_frames
                    && odds >= need(100)
                    && force.value >= i64::from(tuning.min_attack_value) / 2));
        if go {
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
        && unexplored.len() <= 1
    {
        // No building known: the army looks for the enemy itself, where its
        // land units reach the enemy; transports look over the water. While
        // more than one start place is left to look at, the scout looks and
        // the army stays to guard the base.
        let search = if state.land_reach == Some(false) {
            None
        } else {
            search_cell(
                sim,
                view,
                memory,
                profiles,
                main,
                centroid(main).unwrap_or(state.rally),
            )
        };
        match search {
            Some(cell) => {
                log.push(format!(
                    "army {} sweeps for the enemy towards {:?}",
                    main_force.value, cell
                ));
                state.target = None;
                state.target_cell = cell;
                state.via = None;
                state.route.clear();
                state.step = toward(
                    centroid(main).unwrap_or(state.rally),
                    cell,
                    tuning.step_cells,
                );
                state.step_frame = frame;
                launch(state, memory, main, frame);
            }
            None => explore_again(state, frame),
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
    let scored: Vec<Target> = buildings
        .iter()
        .filter(|(id, _, _)| !avoid.iter().any(|(avoided, _)| avoided == id))
        .filter_map(|&(id, cell, _)| {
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
                .map(|&(_, _, other)| building_worth(sim, rules, other))
                .sum::<i64>()
                + unpowers;
            let distance = i64::from(isqrt(distance_sq(cell, from)));
            let score = worth * 1000 / (1000 + defense.value) * 100 / (40 + distance) * reaching
                / total.max(1);
            Some(Target {
                id,
                cell,
                score,
                unpowers,
            })
        })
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
    orders: &mut Orders,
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
        let next = choose_target(
            sim,
            rules,
            memory,
            profiles,
            tuning,
            buildings,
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
                        sim.interner.resolve(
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
    if state.target.is_none() {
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
    let Some(wave_center) = centroid(&group) else {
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
        .collect();
    orders.attack_move(state, &away, state.rally);
    hold_elsewhere(sim, profiles, state, orders, &elsewhere, tuning);
    let center = centroid(&group).unwrap_or(wave_center);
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
            } else {
                beyond.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
            }
            if enemy.kind.fights() && met.len() < REPULSE_UNITS {
                met.push((enemy.type_id, enemy.hp));
            }
        }
    }
    let odds = ratio(&force, &local, profiles);
    let harm = beyond.rate_vs(&force, profiles) * HARM_FRAMES / 1000;
    let worn = harm * 100 > force.hp * HARM_PERCENT;
    if (!local.is_empty() && odds * i64::from(tuning.retreat_percent) < 10000) || worn {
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
    if force.value < i64::from(tuning.min_attack_value) / 4 {
        log.push(format!("attack spent: {} left, regrouping", force.value));
        if tuning.repulses {
            remember_repulse(sim, state, center, frame, met, log);
        }
        set_mode(state, Mode::Gather, frame);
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
    // Close to the target: break it, defenses first, fighting what comes.
    if distance_sq(center, target_cell) <= tuning.step_cells * tuning.step_cells {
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
    let (behind, ahead): (Vec<&Own>, Vec<&Own>) = group
        .iter()
        .copied()
        .partition(|unit| distance_sq(unit.cell, center) > 25 * 25);
    orders.attack_move(state, &behind, center);
    orders.attack_move(state, &ahead, step);
}

/// Whether a bridge's deck lies between two objects, each a cell and
/// whether it stands on a deck: one on a deck and the other on the ground
/// under a deck. Nothing under a deck fires up through it
/// (`TechnoClass::InRange`'s under-bridge refusal), and the deck shields
/// what stands under it from what is on top.
pub(crate) fn deck_between(sim: &Simulation, a: ((u16, u16), bool), b: ((u16, u16), bool)) -> bool {
    let under_deck = |cell: (u16, u16)| {
        sim.map
            .resolved_terrain
            .as_ref()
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
fn post_pickets(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders,
    land: &[&Own],
    home_radius: i32,
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    let gates = state.gates.clone();
    let rally = state.rally;
    let watched = |gate: (u16, u16)| distance_sq(gate, rally) <= PICKET_SKIP * PICKET_SKIP;
    state.pickets.retain(|(id, gate)| {
        land.iter().any(|unit| unit.id == *id) && gates.contains(gate) && !watched(*gate)
    });
    for &gate in &gates {
        if watched(gate) || state.pickets.iter().any(|&(_, other)| other == gate) {
            continue;
        }
        if state.picket_frame != 0 && frame.saturating_sub(state.picket_frame) < PICKET_FRAMES {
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
                    .is_some_and(|p| p.cost <= PICKET_COST && !p.parasite && p.hits_ground())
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
                sim.interner.resolve(unit.type_id),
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
                orders.move_to(state, &[*unit], cell);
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
    let want = (state.raid * i64::from(tuning.guard_percent) / 100).min(most);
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

/// The scout's way to `cell` around the fire it knows, if it lives through
/// it; without `Routes=`, the straight way.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn scout_way(
    sim: &Simulation,
    profiles: &Profiles,
    dangers: Option<&Dangers>,
    fire: &[i64],
    scout: &Own,
    cell: (u16, u16),
) -> Option<Option<Way>> {
    let Some(dangers) = dangers else {
        return Some(None);
    };
    let reach = reach_of(sim, profiles, scout);
    let way = route::find(
        sim,
        dangers,
        fire,
        i64::from(scout.hp),
        reach,
        scout.cell,
        cell,
        &[],
    )?;
    (way.lost < SCOUT_LOSS).then_some(Some(way))
}

/// The places a scout watches once the enemy is found, each with its
/// weight: the ways in to the base and halfway to the enemy, where an
/// attack comes by; the ore fields, where the enemy may spread; the start
/// places; and the ground around the enemy base.
fn watch_places(
    view: &View,
    state: &ArmyState,
    buildings: &[(u64, (u16, u16), InternedId)],
    enemy_home: Option<(u16, u16)>,
) -> Vec<((u16, u16), i64)> {
    let mut places: Vec<((u16, u16), i64)> = Vec::new();
    for &gate in &state.gates {
        places.push((gate, 3));
    }
    if let Some(home) = enemy_home {
        let half = isqrt(distance_sq(view.base_center, home)) / 2;
        places.push((toward(view.base_center, home, half), 3));
    }
    for &ore in &state.ore {
        places.push((ore, 2));
    }
    for &start in view.starts.iter().skip(1) {
        places.push((start, 1));
    }
    if !buildings.is_empty() {
        let n = buildings.len() as i64;
        let x = buildings
            .iter()
            .map(|(_, cell, _)| i64::from(cell.0))
            .sum::<i64>()
            / n;
        let y = buildings
            .iter()
            .map(|(_, cell, _)| i64::from(cell.1))
            .sum::<i64>()
            / n;
        let middle = (x as u16, y as u16);
        let extent = buildings
            .iter()
            .map(|(_, cell, _)| isqrt(distance_sq(*cell, middle)))
            .max()
            .unwrap_or(0)
            .min(30)
            + SCOUT_BASE_MARGIN;
        for (dx, dy) in [
            (10, 0),
            (7, 7),
            (0, 10),
            (-7, 7),
            (-10, 0),
            (-7, -7),
            (0, -10),
            (7, -7),
        ] {
            let cx = (x as i32 + dx * extent / 10).clamp(0, i32::from(u16::MAX));
            let cy = (y as i32 + dy * extent / 10).clamp(0, i32::from(u16::MAX));
            places.push(((cx as u16, cy as u16), 2));
        }
    }
    places
}

/// The ore fields of the map away from the base: a cell of each block of
/// `BLOCK` cells that holds at least `ORE_CELLS` cells of ore or gems, the
/// richest first, none within `ORE_APART` cells of a richer one.
fn ore_fields(
    view: &View,
    previous: &[(u16, u16)],
    is_ore: impl Fn((u16, u16)) -> bool,
) -> Vec<(u16, u16)> {
    let block = super::view::BLOCK;
    let (width, height) = view.map_size;
    let columns = usize::from(width / block + 1);
    let mut counts = vec![0u16; columns * usize::from(height / block + 1)];
    for y in 0..height {
        for x in 0..width {
            if view.sight.sees((x, y)) && is_ore((x, y)) {
                counts[usize::from(y / block) * columns + usize::from(x / block)] += 1;
            }
        }
    }
    let mut blocks: Vec<(u16, (u16, u16))> = counts
        .iter()
        .enumerate()
        .filter(|&(_, &count)| count >= ORE_CELLS)
        .map(|(index, &count)| {
            let (bx, by) = ((index % columns) as u16, (index / columns) as u16);
            (count, (bx * block + block / 2, by * block + block / 2))
        })
        .filter(|&(_, cell)| distance_sq(cell, view.base_center) > ORE_APART * ORE_APART)
        .collect();
    blocks.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    // Keep an old field until its block is in view again. Mining under fog
    // must not change the scout's waypoints.
    let mut fields: Vec<_> = previous
        .iter()
        .copied()
        .filter(|&(x, y)| {
            let (left, top) = (x / block * block, y / block * block);
            (top..top.saturating_add(block).min(height)).any(|ry| {
                (left..left.saturating_add(block).min(width)).any(|rx| !view.sight.sees((rx, ry)))
            })
        })
        .collect();
    for (_, cell) in blocks {
        if fields
            .iter()
            .all(|&field| distance_sq(field, cell) > ORE_APART * ORE_APART)
        {
            fields.push(cell);
        }
    }
    fields
}

/// Scouting. While a start place is not yet seen and no enemy building is
/// known, the scout looks at the nearest such start place. After that
/// (`KeepScouting=`) a cheap unit keeps watching all match: the place it
/// has seen least lately for its weight, near before far ([`watch_places`]),
/// by a way around the fire it knows that it lives through. A scout that
/// dies is replaced `ScoutFrames=` after it set out.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn scout(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    land: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    unexplored: &[(u16, u16)],
    enemy_home: Option<(u16, u16)>,
    dangers: Option<&Dangers>,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    let finding = buildings.is_empty() && !unexplored.is_empty();
    if !finding && (!tuning.keep_scouting || land.len() < WATCH_ARMY) {
        state.scout = None;
        return;
    }
    if tuning.keep_scouting
        && (state.ore_frame == 0 || frame.saturating_sub(state.ore_frame) >= ORE_FRAMES)
    {
        if let Some(terrain) = sim.map.resolved_terrain.as_ref() {
            let ore = crate::rules::terrain_rules::LandType::Tiberium.as_index();
            state.ore = ore_fields(view, &state.ore, |(x, y)| {
                terrain.cell(x, y).is_some_and(|cell| cell.land_type == ore)
            });
        }
        state.ore_frame = frame.max(1);
    }
    let alive = state
        .scout
        .is_some_and(|id| land.iter().any(|unit| unit.id == id));
    if !alive {
        if frame.saturating_sub(state.scout_frame) < tuning.scout_frames as u32
            && state.scout.is_some()
        {
            return;
        }
        // The fastest cheap unit: one that reaches a start place not yet
        // seen while it looks for the enemy, else a cheap one at home that
        // hunts nothing.
        let pick = land
            .iter()
            .filter(|unit| {
                !unit.deployed && !state.wave.contains(&unit.id) && unit.cargo.is_empty()
            })
            .filter(|unit| {
                if finding {
                    unexplored
                        .iter()
                        .any(|&cell| unit_reaches(sim, profiles, unit, cell, 5))
                } else {
                    profiles
                        .get(unit.type_id)
                        .is_some_and(|p| p.cost <= WATCH_COST && !p.parasite)
                }
            })
            .max_by_key(|unit| {
                let profile = profiles.get(unit.type_id);
                let speed = profile.map_or(0, |p| p.speed);
                let cost = profile.map_or(1000, |p| p.cost);
                (speed * 100 - cost / 10, std::cmp::Reverse(unit.id))
            });
        state.scout = pick.map(|unit| unit.id);
        state.scout_frame = frame;
        if let Some(unit) = pick {
            log.push(format!(
                "scout {} sent to {}",
                sim.interner.resolve(unit.type_id),
                if finding {
                    "find the enemy"
                } else {
                    "watch the map"
                }
            ));
        }
    }
    let Some(scout) = state
        .scout
        .and_then(|id| land.iter().find(|unit| unit.id == id))
    else {
        return;
    };
    let fire = match (dangers, profiles.get(scout.type_id)) {
        (Some(dangers), Some(own)) => dangers.fire_at(profiles, own),
        _ => Vec::new(),
    };
    let (cell, way) = if finding {
        let cell = unexplored
            .iter()
            .copied()
            .filter(|&cell| unit_reaches(sim, profiles, scout, cell, 5))
            .min_by_key(|&cell| distance_sq(cell, scout.cell))
            .unwrap_or(state.scout_cell);
        (
            cell,
            scout_way(sim, profiles, dangers, &fire, scout, cell).flatten(),
        )
    } else {
        let mut scored: Vec<(i64, (u16, u16))> = watch_places(view, state, buildings, enemy_home)
            .into_iter()
            .filter(|&(cell, _)| unit_reaches(sim, profiles, scout, cell, 4))
            .filter_map(|(cell, weight)| {
                let seen = memory.seen_frame(cell);
                let stale = i64::from(frame.saturating_sub(seen).min(SCOUT_STALE_MOST));
                if seen > 0 && stale < i64::from(SCOUT_FRESH) {
                    return None;
                }
                let distance = i64::from(isqrt(distance_sq(scout.cell, cell)));
                let keep = if cell == state.scout_cell { 2 } else { 1 };
                Some((weight * stale * keep / (distance + 20), cell))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let chosen = scored.iter().take(SCOUT_TRIES).find_map(|&(_, cell)| {
            Some((cell, scout_way(sim, profiles, dangers, &fire, scout, cell)?))
        });
        let Some((cell, way)) = chosen else {
            // Nothing to watch it lives to see: it waits at the rally point.
            orders.move_to(state, &[scout], state.rally);
            return;
        };
        if cell != state.scout_cell {
            log.push(format!(
                "scout {} watches {:?}, not seen for {} frames",
                sim.interner.resolve(scout.type_id),
                cell,
                frame.saturating_sub(memory.seen_frame(cell))
            ));
        }
        (cell, way)
    };
    let _ = tuning;
    state.scout_cell = cell;
    let to = way
        .and_then(|way| way.next_from(scout.cell, ROUTE_NEAR))
        .unwrap_or(cell);
    orders.move_to(state, &[scout], to);
}

/// Whether unit `id` rides in `transport`.
fn aboard(sim: &Simulation, id: u64, transport: u64) -> bool {
    sim.substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.passenger_role().inside_transport_id() == Some(transport))
}

/// Transports carry land units over the water to the enemy: each one at
/// home boards the strongest units that fit, they cross together once the
/// landing force is worth sending, unload at a landing place on the
/// target's shore with the fewest defenses near, and come back for more.
/// Returns the units boarding, which the army leaves to them.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn ferry(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    walkers: &[&Own],
    transports: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    unexplored: &[(u16, u16)],
    home_reaches: &[Reach],
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    let own = |id: u64| view.own.iter().find(|object| object.id == id);
    // Trips of transports that are gone end; passengers that are gone leave.
    state.trips.retain(|trip| {
        transports
            .iter()
            .any(|transport| transport.id == trip.transport)
    });
    for trip in &mut state.trips {
        let transport = trip.transport;
        trip.passengers
            .retain(|&id| own(id).is_some() || aboard(sim, id, transport));
    }
    // The targets over the water: the enemy buildings no unit at home
    // reaches, best first, and while no enemy building is known the start
    // places not yet seen that no unit at home reaches, nearest first.
    let over_land = |cell: (u16, u16)| {
        home_reaches.is_empty()
            || home_reaches
                .iter()
                .any(|&reach| reaches(sim, reach, cell, 5))
    };
    let over_water: Vec<&(u64, (u16, u16), InternedId)> = buildings
        .iter()
        .filter(|(_, cell, _)| !over_land(*cell))
        .collect();
    // While the land army reaches some of them, it fights those first.
    let over_water: Vec<&(u64, (u16, u16), InternedId)> = if over_water.len() == buildings.len() {
        over_water
    } else {
        Vec::new()
    };
    let mut targets: Vec<(i64, u64, (u16, u16))> = over_water
        .iter()
        .map(|&&(id, cell, type_id)| {
            let defense = enemy_near(memory, profiles, cell, tuning.guard_radius, true);
            let distance = i64::from(isqrt(distance_sq(cell, view.base_center)));
            let score = building_worth(sim, rules, type_id) * 1000 / (1000 + defense.value) * 100
                / (40 + distance);
            (score, id, cell)
        })
        .collect();
    targets.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    if buildings.is_empty() {
        let mut starts: Vec<(u16, u16)> = unexplored
            .iter()
            .copied()
            .filter(|&cell| !over_land(cell))
            .collect();
        starts.sort_by_key(|&cell| (distance_sq(cell, view.base_center), cell));
        targets.extend(starts.into_iter().map(|cell| (0, cell_key(cell), cell)));
    }
    // The target it goes for stays while it is one.
    if let Some(current) = state.landing_target
        && let Some(index) = targets.iter().position(|&(_, id, _)| id == current)
    {
        let kept = targets.remove(index);
        targets.insert(0, kept);
    }
    let Some(&(_, target_id, _)) = targets.first() else {
        // Nothing over the water: trips not yet under way end at home.
        for trip in &mut state.trips {
            if matches!(trip.leg, Leg::Boarding | Leg::Ready) {
                if own(trip.transport).is_some_and(|transport| transport.passengers > 0) {
                    orders.unload(trip.transport);
                }
                trip.leg = Leg::Returning;
                trip.frame = frame;
            }
        }
        state.trips.retain(|trip| trip.leg != Leg::Returning);
        state.landing = None;
        state.landing_target = None;
        return Vec::new();
    };
    if transports.is_empty() {
        return Vec::new();
    }
    // The landing place, chosen again for a new target, or every 900 frames
    // while no trip is under way: the first target with one. A target
    // without one keeps the place it had.
    let under_way = state
        .trips
        .iter()
        .any(|trip| matches!(trip.leg, Leg::Crossing | Leg::Landing));
    if state.landing_target != Some(target_id)
        || state.landing.is_none()
        || (!under_way && frame % 900 < tuning.think_frames.max(1) as u32)
    {
        let carrier = transports
            .iter()
            .find_map(|transport| reach_of(sim, profiles, transport));
        let found = carrier.and_then(|carrier| {
            targets.iter().take(4).find_map(|&(_, id, cell)| {
                landing_cell(sim, memory, profiles, cell, carrier)
                    .map(|landing| (id, cell, landing))
            })
        });
        if let Some((id, cell, landing)) = found {
            if state.landing != Some(landing) {
                log.push(format!(
                    "ferry: {} at {:?} is over the water; landing at {:?}",
                    memory
                        .objects
                        .get(&id)
                        .map_or("the start place", |object| sim
                            .interner
                            .resolve(object.type_id)),
                    cell,
                    landing
                ));
            }
            state.landing = Some(landing);
            state.landing_target = Some(id);
        } else if !targets
            .iter()
            .any(|&(_, id, _)| Some(id) == state.landing_target)
        {
            // The old target is gone or seen, and no new one has a landing.
            state.landing = None;
            state.landing_target = None;
        }
    }
    let Some(landing) = state.landing else {
        return Vec::new();
    };
    // Transports at home without a trip board the strongest units that fit,
    // once half a load is there.
    let home_radius = isqrt(distance_sq(state.rally, view.base_center)) + tuning.base_radius;
    let mut taken: Vec<u64> = state
        .trips
        .iter()
        .flat_map(|trip| trip.passengers.iter().copied())
        .collect();
    let mut candidates: Vec<&Own> = walkers
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, view.base_center) <= home_radius * home_radius)
        .collect();
    candidates.sort_by_key(|unit| {
        (
            std::cmp::Reverse(profiles.get(unit.type_id).map_or(0, |p| p.cost)),
            unit.id,
        )
    });
    for transport in transports {
        if state
            .trips
            .iter()
            .any(|trip| trip.transport == transport.id)
        {
            continue;
        }
        let Some(profile) = profiles.get(transport.type_id) else {
            continue;
        };
        if distance_sq(transport.cell, view.base_center) > home_radius * home_radius {
            orders.move_to(state, &[transport], state.rally);
            continue;
        }
        let mut load = Vec::new();
        let mut used = 0;
        for unit in &candidates {
            if taken.contains(&unit.id) {
                continue;
            }
            let size = profiles.get(unit.type_id).map_or(1, |p| p.size);
            if size > profile.size_limit.max(1) || used + size > profile.passengers {
                continue;
            }
            used += size;
            load.push(unit.id);
        }
        if load.is_empty() || used * 2 < profile.passengers {
            continue;
        }
        taken.extend(load.iter().copied());
        state.trips.push(Trip {
            transport: transport.id,
            passengers: load,
            leg: Leg::Boarding,
            frame,
        });
    }
    // Boarding: the passengers walk in; those that take too long stay.
    let mut boarding = Vec::new();
    for index in 0..state.trips.len() {
        if state.trips[index].leg != Leg::Boarding {
            continue;
        }
        let transport = state.trips[index].transport;
        let outside: Vec<&Own> = state.trips[index]
            .passengers
            .iter()
            .filter_map(|&id| own(id))
            .collect();
        let inside = state.trips[index]
            .passengers
            .iter()
            .any(|&id| aboard(sim, id, transport));
        let late = frame.saturating_sub(state.trips[index].frame) > 900;
        if outside.is_empty() || late {
            let trip = &mut state.trips[index];
            trip.passengers.retain(|&id| aboard(sim, id, transport));
            trip.leg = if inside { Leg::Ready } else { Leg::Returning };
            trip.frame = frame;
        } else {
            boarding.extend(outside.iter().map(|unit| unit.id));
            if let Some(carrier) = own(transport)
                && distance_sq(carrier.cell, state.rally) > 16
            {
                orders.move_to(state, &[carrier], state.rally);
            }
            orders.enter(state, &outside, transport);
        }
    }
    // Crossing together, once the landing force is worth sending, every
    // transport is loaded, or the first has waited long.
    let ready: Vec<usize> = (0..state.trips.len())
        .filter(|&index| state.trips[index].leg == Leg::Ready)
        .collect();
    let still_boarding = state.trips.iter().any(|trip| trip.leg == Leg::Boarding);
    let ready_value: i64 = ready
        .iter()
        .flat_map(|&index| state.trips[index].passengers.iter())
        .filter_map(|&id| sim.substrate.entities.get(id))
        .filter_map(|entity| profiles.get(entity.type_ref()))
        .map(|profile| i64::from(profile.cost))
        .sum();
    let waited = ready
        .iter()
        .map(|&index| frame.saturating_sub(state.trips[index].frame))
        .max()
        .unwrap_or(0);
    let all_loaded = transports.iter().all(|transport| {
        state
            .trips
            .iter()
            .any(|trip| trip.transport == transport.id)
    });
    // The landing force against what it knows near the landing: one too
    // weak to win there waits at home for more, or for the ships and
    // fliers to break the defenses there.
    let mut landing_force = Force::default();
    for &index in &ready {
        for &id in &state.trips[index].passengers {
            if let Some(entity) = sim.substrate.entities.get(id)
                && let Some(profile) = profiles.get(entity.type_ref())
            {
                landing_force.add(entity.type_ref(), profile, entity.health.current());
            }
        }
    }
    let defense = enemy_near(memory, profiles, landing, tuning.guard_radius, true);
    let odds = ratio(&landing_force, &defense, profiles);
    let strong = !tuning.ferry_odds || odds >= i64::from(tuning.attack_percent);
    // A landing force smaller than an attack only feeds the enemy one load
    // at a time, so the transports wait for each other.
    if !ready.is_empty()
        && !still_boarding
        && strong
        && (ready_value >= i64::from(tuning.min_attack_value) || all_loaded || waited > 1800)
    {
        log.push(format!(
            "ferry: {} transports carry units worth {} to {:?} (odds {}% against {} there)",
            ready.len(),
            ready_value,
            landing,
            odds,
            defense.value
        ));
        for &index in &ready {
            state.trips[index].leg = Leg::Crossing;
            state.trips[index].frame = frame;
        }
    }
    // Crossing, landing and coming home.
    for index in 0..state.trips.len() {
        let trip = state.trips[index].clone();
        let Some(transport) = own(trip.transport) else {
            continue;
        };
        match trip.leg {
            Leg::Crossing => {
                let there = distance_sq(transport.cell, landing) <= 9;
                let stuck = frame.saturating_sub(trip.frame) > 3000
                    || (transport.mission.is_none_or(|mission| {
                        matches!(
                            mission,
                            MissionType::Guard | MissionType::Sleep | MissionType::Stop
                        )
                    }) && frame.saturating_sub(trip.frame) > 450
                        && distance_sq(transport.cell, landing) <= 15 * 15);
                if there || stuck {
                    orders.unload(transport.id);
                    state.trips[index].leg = Leg::Landing;
                    state.trips[index].frame = frame;
                } else {
                    orders.move_to(state, &[transport], landing);
                }
            }
            Leg::Landing => {
                if transport.passengers == 0 {
                    state.trips[index].leg = Leg::Returning;
                    state.trips[index].frame = frame;
                    state.trips[index].passengers.clear();
                } else if frame.saturating_sub(trip.frame) > 300 {
                    // It stopped short of the landing place, out on the
                    // water: it drives on to unload there.
                    if distance_sq(transport.cell, landing) > 9 {
                        state.trips[index].leg = Leg::Crossing;
                        orders.move_to(state, &[transport], landing);
                    } else {
                        orders.unload(transport.id);
                    }
                    state.trips[index].frame = frame;
                }
            }
            Leg::Returning => orders.move_to(state, &[transport], state.rally),
            Leg::Boarding | Leg::Ready => {}
        }
    }
    state.trips.retain(|trip| {
        trip.leg != Leg::Returning
            || own(trip.transport).is_some_and(|transport| {
                distance_sq(transport.cell, state.rally) > 64
                    && frame.saturating_sub(trip.frame) < 3000
            })
    });
    boarding
}

/// Where transports land for `target`: land that reaches the target, that
/// a transport of `carrier` reach gets to, with the fewest enemy defenses
/// and units near, the nearer the better.
fn landing_cell(
    sim: &Simulation,
    memory: &Memory,
    profiles: &Profiles,
    target: (u16, u16),
    carrier: Reach,
) -> Option<(u16, u16)> {
    let land = zone_cell(sim, MovementZone::Normal, target)
        .and_then(|cell| reach_at(sim, MovementZone::Normal, cell))?;
    let grid = sim.map.zone_grid.as_ref()?;
    let land_map = grid.map_for(land.zone)?;
    let carrier_map = grid.map_for(carrier.zone)?;
    let mut best: Option<(i64, (u16, u16))> = None;
    for r in 4..=30i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let x = i32::from(target.0) + dx;
                let y = i32::from(target.1) + dy;
                if x < 1 || y < 1 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                    continue;
                }
                let cell = (x as u16, y as u16);
                if land_map.zone_at(cell.0, cell.1, MovementLayer::Ground) != land.component
                    || carrier_map.zone_at(cell.0, cell.1, MovementLayer::Ground)
                        != carrier.component
                {
                    continue;
                }
                let danger = enemy_near(memory, profiles, cell, 10, true).value;
                let score = danger * 100 + i64::from(r);
                if best.is_none_or(|(s, _)| score < s) {
                    best = Some((score, cell));
                }
            }
        }
        if best.is_some_and(|(score, _)| score < 100) {
            break;
        }
    }
    best.map(|(_, cell)| cell)
}

/// Drops (`AirDrops=`): the most flying transports the army keeps for them;
/// the share of a lift's health, per mille, its way to the landing may
/// cost; how near the target it lands, in cells; how long its load may take
/// to break the target, in frames; how many targets a lift weighs; how long
/// a leg may last; how near its building a raider looks for the next one,
/// in cells; and how often the army weighs a lift it lacks, in frames.
const LIFTS_MOST: usize = 2;
const DROP_LOSS: i64 = 350;
const DROP_NEAR: i32 = 7;
const DROP_KILL_FRAMES: i64 = 1200;
const DROP_TARGETS: usize = 4;
const DROP_LEG_FRAMES: u32 = 1800;
const RAID_CELLS: i32 = 12;
const LIFT_CHECK_FRAMES: u32 = 300;
/// How long a landing a drop failed at stays shunned, in frames, and how
/// near it a landing counts as the same, in cells (`DropLessons=`).
const DROP_FAIL_FRAMES: u32 = 5400;
const DROP_FAIL_CELLS: i32 = 8;

/// A drop worth flying: the building, where the lift lands, the infantry it
/// takes, and its way there.
struct DropPlan {
    target: u64,
    target_type: InternedId,
    landing: (u16, u16),
    load: Vec<u64>,
    odds: i64,
    defense: i64,
    lost: i64,
    turns: Vec<(u16, u16)>,
}

/// Flying transports (a Nighthawk: a [`Kind::Transport`] that flies) drop
/// infantry by an enemy building: a lift at home takes the infantry there
/// that hurts the building most, once a load would break it in time and
/// beat what it knows near the landing by `AttackPercent=`; it flies a way
/// around the anti-aircraft fire it knows of, lands beside the building,
/// unloads, and comes home for more. The infantry it set down go for that
/// building, then the next one near, until none is left. Returns the units
/// the drops take from the army.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn air_drops(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders,
    free: &[&Own],
    lifts: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    search: bool,
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    if !tuning.air_drops {
        state.drops.clear();
        state.raiders.clear();
        state.lift_wanted = false;
        return Vec::new();
    }
    let own = |id: u64| view.own.iter().find(|object| object.id == id);
    let name = |id: u64| {
        memory
            .objects
            .get(&id)
            .map_or("?", |object| sim.interner.resolve(object.type_id))
    };
    let names = |ids: &[u64]| {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for unit in ids.iter().filter_map(|&id| own(id)) {
            *counts
                .entry(sim.interner.resolve(unit.type_id))
                .or_default() += 1;
        }
        counts
            .iter()
            .map(|(type_name, count)| format!("{count}x{type_name}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    // Drops of lifts that are gone end; passengers that are gone leave. A
    // lift lost on its way out marks its landing as one that fails
    // (`DropLessons=`), as does one that does not get there.
    state
        .drop_fails
        .retain(|&(_, at)| frame.saturating_sub(at) < DROP_FAIL_FRAMES);
    if !tuning.drop_lessons {
        state.drop_fails.clear();
    }
    let mut shot_down = Vec::new();
    state.drops.retain(|drop| {
        let alive = lifts.iter().any(|lift| lift.id == drop.lift);
        if !alive && matches!(drop.leg, Leg::Crossing | Leg::Landing) {
            shot_down.push((drop.lift, drop.landing));
        }
        alive
    });
    for (lift, landing) in shot_down {
        log.push(format!(
            "drop: lift {} was lost on its way to {:?}",
            lift, landing
        ));
        if tuning.drop_lessons {
            state.drop_fails.push((landing, frame));
        }
    }
    for drop in &mut state.drops {
        let lift = drop.lift;
        drop.passengers
            .retain(|&id| own(id).is_some() || aboard(sim, id, lift));
    }
    // Raiders go for their building, then the next one near; with none
    // left they rejoin the army.
    let raiders = std::mem::take(&mut state.raiders);
    for (id, target) in raiders {
        let Some(unit) = own(id) else {
            continue;
        };
        let next = if memory
            .objects
            .get(&target)
            .is_some_and(|object| object.building)
        {
            Some(target)
        } else {
            buildings
                .iter()
                .filter(|&&(_, cell, type_id)| {
                    distance_sq(cell, unit.cell) <= RAID_CELLS * RAID_CELLS
                        && building_worth(sim, rules, type_id) > 0
                })
                .min_by_key(|&&(other, cell, _)| (distance_sq(cell, unit.cell), other))
                .map(|&(other, _, _)| other)
        };
        if let Some(next) = next {
            if let Some(contact) = view.contact(next) {
                orders.attack(state, &[unit], contact);
            } else if let Some(last) = memory.objects.get(&next) {
                orders.attack_move(state, &[unit], last.cell);
            }
            state.raiders.insert(id, next);
        }
    }
    let mut taken: Vec<u64> = state.raiders.keys().copied().collect();
    // The lifts on a drop go on with it.
    for index in 0..state.drops.len() {
        let drop = state.drops[index].clone();
        let Some(lift) = own(drop.lift) else {
            continue;
        };
        taken.extend(drop.passengers.iter().copied());
        let since = frame.saturating_sub(drop.frame);
        let mut leg = drop.leg;
        match drop.leg {
            Leg::Boarding | Leg::Ready => {
                let outside: Vec<&Own> = drop.passengers.iter().filter_map(|&id| own(id)).collect();
                let inside = drop.passengers.iter().any(|&id| aboard(sim, id, lift.id));
                if outside.is_empty() || since > BOARD_FRAMES {
                    // Off with whoever got in; with nobody, no drop.
                    let passengers: Vec<u64> = drop
                        .passengers
                        .iter()
                        .copied()
                        .filter(|&id| aboard(sim, id, lift.id))
                        .collect();
                    if inside {
                        log.push(format!(
                            "drop: {} {} sets out with {} aboard for {} at landing {:?}",
                            sim.interner.resolve(lift.type_id),
                            lift.id,
                            passengers.len(),
                            name(drop.target),
                            drop.landing
                        ));
                        leg = Leg::Crossing;
                    } else {
                        leg = Leg::Returning;
                    }
                    state.drops[index].passengers = passengers;
                } else {
                    orders.enter(state, &outside, lift.id);
                    orders.hold(lift.id);
                }
            }
            Leg::Crossing => {
                if distance_sq(lift.cell, drop.landing) <= 4 {
                    orders.unload(lift.id);
                    leg = Leg::Landing;
                } else if since > DROP_LEG_FRAMES {
                    log.push(format!(
                        "drop: {} {} did not get to {:?}; it brings its load home",
                        sim.interner.resolve(lift.type_id),
                        lift.id,
                        drop.landing
                    ));
                    if tuning.drop_lessons {
                        state.drop_fails.push((drop.landing, frame));
                    }
                    leg = Leg::Returning;
                } else {
                    // The turns of its way it reached drop off, so it heads
                    // for the next and never back; each one reached gives
                    // the flight a new leg's time (`DropLessons=`).
                    let mut turns = drop.turns.clone();
                    let mut reached = false;
                    if tuning.drop_lessons {
                        while turns.len() > 1
                            && distance_sq(lift.cell, turns[0]) <= ROUTE_NEAR * ROUTE_NEAR
                        {
                            turns.remove(0);
                            reached = true;
                        }
                    }
                    let turn = if tuning.drop_lessons {
                        turns.first().copied().unwrap_or(drop.landing)
                    } else {
                        let way = Way {
                            turns: drop.turns.clone(),
                            ..Way::default()
                        };
                        way.next_from(lift.cell, ROUTE_NEAR).unwrap_or(drop.landing)
                    };
                    if reached {
                        state.drops[index].turns = turns;
                        state.drops[index].frame = frame;
                    }
                    orders.move_to(state, &[lift], turn);
                }
            }
            Leg::Landing => {
                if lift.passengers == 0 {
                    for &id in &drop.passengers {
                        state.raiders.insert(id, drop.target);
                    }
                    log.push(format!(
                        "drop: {} {} set {} down at {:?} for {}",
                        sim.interner.resolve(lift.type_id),
                        lift.id,
                        drop.passengers.len(),
                        lift.cell,
                        name(drop.target)
                    ));
                    state.drops[index].passengers.clear();
                    leg = Leg::Returning;
                } else if since > DROP_LEG_FRAMES / 2 {
                    leg = Leg::Returning;
                } else if since > 0 && since % 300 < tuning.think_frames.max(1) as u32 {
                    orders.unload(lift.id);
                }
            }
            Leg::Returning => {
                if lift.passengers > 0 && distance_sq(lift.cell, state.rally) <= 36 {
                    orders.unload(lift.id);
                } else {
                    orders.move_to(state, &[lift], state.rally);
                }
            }
        }
        if leg != drop.leg {
            state.drops[index].leg = leg;
            state.drops[index].frame = frame;
        }
    }
    // A drop ends home, empty.
    state.drops.retain(|drop| {
        drop.leg != Leg::Returning
            || own(drop.lift)
                .is_none_or(|lift| lift.passengers > 0 || distance_sq(lift.cell, state.rally) > 64)
    });
    taken.extend(
        state
            .drops
            .iter()
            .flat_map(|drop| drop.passengers.iter().copied()),
    );

    // Lifts at home without a drop: one sets out once a load of the
    // infantry there pays.
    let home_radius = isqrt(distance_sq(state.rally, view.base_center)) + tuning.base_radius;
    let at_home =
        |cell: (u16, u16)| distance_sq(cell, view.base_center) <= home_radius * home_radius;
    let mut candidates: Vec<&Own> = free
        .iter()
        .copied()
        .filter(|unit| {
            unit.kind == Kind::Infantry
                && !unit.docked
                && at_home(unit.cell)
                && !taken.contains(&unit.id)
                && !state.boarding.contains_key(&unit.id)
                && !orders.held(unit.id)
        })
        .collect();
    let idle: Vec<&Own> = lifts
        .iter()
        .copied()
        .filter(|lift| !state.drops.iter().any(|drop| drop.lift == lift.id))
        .collect();
    let fails = state.drop_fails.clone();
    for lift in &idle {
        let plan = at_home(lift.cell)
            .then(|| profiles.get(lift.type_id))
            .flatten()
            .and_then(|profile| {
                plan_drop(
                    sim,
                    rules,
                    memory,
                    profiles,
                    tuning,
                    dangers,
                    profile,
                    lift.cell,
                    &candidates,
                    buildings,
                    &fails,
                )
            });
        let Some(plan) = plan else {
            // Nothing to drop: while the enemy hides and no flier of the
            // army looks for it, the lift searches where nobody has looked;
            // else it waits at the rally point.
            let look = search
                .then(|| {
                    unexplored_blocks(sim, view, memory, lift.cell)
                        .first()
                        .copied()
                })
                .flatten();
            match look {
                Some(cell) => {
                    if frame % 900 < tuning.think_frames.max(1) as u32 {
                        log.push(format!(
                            "{} {} searches the map for the enemy towards {:?}",
                            sim.interner.resolve(lift.type_id),
                            lift.id,
                            cell
                        ));
                    }
                    orders.move_to(state, &[*lift], cell);
                }
                None if distance_sq(lift.cell, state.rally) > 64 => {
                    orders.move_to(state, &[*lift], state.rally);
                }
                None => {}
            }
            continue;
        };
        log.push(format!(
            "drop: {} {} takes {} to {} at {:?}, landing at {:?} (odds {}% against {} there; its way costs it {} per mille)",
            sim.interner.resolve(lift.type_id),
            lift.id,
            names(&plan.load),
            sim.interner.resolve(plan.target_type),
            memory.objects.get(&plan.target).map_or((0, 0), |object| object.cell),
            plan.landing,
            plan.odds,
            plan.defense,
            plan.lost
        ));
        candidates.retain(|unit| !plan.load.contains(&unit.id));
        taken.extend(plan.load.iter().copied());
        state.drops.push(Drop {
            lift: lift.id,
            passengers: plan.load,
            target: plan.target,
            landing: plan.landing,
            turns: plan.turns,
            leg: Leg::Boarding,
            frame,
        });
    }
    // A lift it lacks, weighed now and then: one is wanted while a drop
    // would pay with the infantry at home and no lift is free for it.
    // One is wanted, too, to search the map while the enemy hides and
    // nothing flies to look for it.
    if frame % LIFT_CHECK_FRAMES < tuning.think_frames.max(1) as u32 {
        let lift_type = (lifts.len() < LIFTS_MOST && idle.is_empty())
            .then(|| {
                profiles.lifts().find(|&(type_id, _)| {
                    sim.interner
                        .object_type(type_id, rules)
                        .is_some_and(|object| {
                            super::production::buildable(sim, rules, view.owner, object)
                        })
                })
            })
            .flatten();
        state.lift_wanted = lift_type.is_some_and(|(_, profile)| {
            search && lifts.is_empty()
                || plan_drop(
                    sim,
                    rules,
                    memory,
                    profiles,
                    tuning,
                    dangers,
                    profile,
                    state.rally,
                    &candidates,
                    buildings,
                    &fails,
                )
                .is_some()
        });
    }
    taken
}

/// The best drop a lift of `lift` at `from` makes with `candidates`: the
/// enemy building worth most for what defends it that a load of them
/// breaks in time, beats what stands near the landing by `AttackPercent=`,
/// and gets to by a way that costs the lift little.
#[allow(
    clippy::too_many_arguments,
    reason = "the drop's inputs, kept explicit"
)]
fn plan_drop(
    sim: &Simulation,
    rules: &RuleSet,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    lift: &Profile,
    from: (u16, u16),
    candidates: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    fails: &[((u16, u16), u32)],
) -> Option<DropPlan> {
    if candidates.is_empty() || lift.passengers <= 0 {
        return None;
    }
    let mut targets: Vec<(i64, u64, (u16, u16), InternedId)> = buildings
        .iter()
        .filter_map(|&(id, cell, type_id)| {
            let worth = building_worth(sim, rules, type_id);
            (worth > 0).then(|| {
                let defense = enemy_near(memory, profiles, cell, tuning.guard_radius, true);
                (worth * 1000 / (1000 + defense.value), id, cell, type_id)
            })
        })
        .collect();
    targets.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let fire = dangers.map(|dangers| dangers.fire_at(profiles, lift));
    let mut best: Option<(i64, DropPlan)> = None;
    for &(score, id, cell, type_id) in targets.iter().take(DROP_TARGETS) {
        let Some(their) = profiles.get(type_id) else {
            continue;
        };
        let hp = i64::from(
            memory
                .objects
                .get(&id)
                .map_or(their.hp, |object| object.hp)
                .max(1),
        );
        // The load: the infantry that hurts it most, as many as fit.
        let mut pool: Vec<(&Own, &Profile)> = candidates
            .iter()
            .filter_map(|unit| Some((*unit, profiles.get(unit.type_id)?)))
            .filter(|(_, profile)| {
                profile.size <= lift.size_limit.max(1) && profile.rate_vs(their) > 0
            })
            .collect();
        pool.sort_by_key(|(unit, profile)| {
            (
                std::cmp::Reverse(profile.rate_vs(their)),
                std::cmp::Reverse(profile.cost),
                unit.id,
            )
        });
        let mut load = Vec::new();
        let mut used = 0;
        let mut force = Force::default();
        let mut rate = 0;
        let mut zone = None;
        for (unit, profile) in pool {
            if used + profile.size.max(1) > lift.passengers {
                continue;
            }
            used += profile.size.max(1);
            load.push(unit.id);
            force.add(unit.type_id, profile, unit.hp);
            rate += profile.rate_vs(their);
            zone.get_or_insert(profile.zone);
        }
        if load.is_empty() || used * 2 < lift.passengers {
            continue;
        }
        // It breaks the building in time.
        if rate * DROP_KILL_FRAMES / 1000 < hp {
            continue;
        }
        let Some(landing) =
            zone.and_then(|zone| drop_landing(sim, rules, memory, profiles, cell, zone))
        else {
            continue;
        };
        // Not where a drop failed lately (`DropLessons=`).
        if fails
            .iter()
            .any(|&(failed, _)| distance_sq(failed, landing) <= DROP_FAIL_CELLS * DROP_FAIL_CELLS)
        {
            continue;
        }
        let defense = enemy_near(memory, profiles, landing, tuning.guard_radius, true);
        let odds = ratio(&force, &defense, profiles);
        if odds < i64::from(tuning.attack_percent) {
            continue;
        }
        // Its way there, around the anti-aircraft fire it knows of.
        let (turns, lost) = match (dangers, fire.as_ref()) {
            (Some(dangers), Some(fire)) => {
                match route::find(
                    sim,
                    dangers,
                    fire,
                    i64::from(lift.hp),
                    None,
                    from,
                    landing,
                    &[],
                ) {
                    Some(way) if way.lost <= DROP_LOSS => (way.turns, way.lost),
                    _ => continue,
                }
            }
            _ => (vec![landing], 0),
        };
        let score = score * (1000 - lost) / 1000;
        if best.as_ref().is_none_or(|(top, _)| score > *top) {
            best = Some((
                score,
                DropPlan {
                    target: id,
                    target_type: type_id,
                    landing,
                    load,
                    odds,
                    defense: defense.value,
                    lost,
                    turns,
                },
            ));
        }
    }
    best.map(|(_, plan)| plan)
}

/// Where a lift sets infantry of `zone` down for `target`: ground within
/// `DROP_NEAR` cells from which they walk to it, off the buildings it knows
/// of, with the fewest enemy units and defenses near, the nearer the better.
fn drop_landing(
    sim: &Simulation,
    rules: &RuleSet,
    memory: &Memory,
    profiles: &Profiles,
    target: (u16, u16),
    zone: MovementZone,
) -> Option<(u16, u16)> {
    let reach = zone_cell(sim, zone, target).and_then(|cell| reach_at(sim, zone, cell))?;
    let map = sim.map.zone_grid.as_ref()?.map_for(zone)?;
    // The cells the buildings it knows stand on, with a cell around them.
    let blocked: Vec<((u16, u16), (i32, i32))> = memory
        .objects
        .values()
        .filter(|object| {
            object.building && distance_sq(object.cell, target) <= (DROP_NEAR + 6) * (DROP_NEAR + 6)
        })
        .map(|object| {
            let size = sim
                .interner
                .object_type(object.type_id, rules)
                .map_or((1, 1), |ty| ty.foundation.dimensions());
            (object.cell, (i32::from(size.0), i32::from(size.1)))
        })
        .collect();
    let on_building = |cell: (u16, u16)| {
        blocked.iter().any(|&(at, (w, h))| {
            let (dx, dy) = (
                i32::from(cell.0) - i32::from(at.0),
                i32::from(cell.1) - i32::from(at.1),
            );
            dx >= -w && dx <= w && dy >= -h && dy <= h
        })
    };
    let mut best: Option<(i64, (u16, u16))> = None;
    for r in 2..=DROP_NEAR {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let x = i32::from(target.0) + dx;
                let y = i32::from(target.1) + dy;
                if x < 1 || y < 1 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                    continue;
                }
                let cell = (x as u16, y as u16);
                if map.zone_at(cell.0, cell.1, MovementLayer::Ground) != reach.component
                    || on_building(cell)
                {
                    continue;
                }
                let danger = enemy_near(memory, profiles, cell, 6, true).value;
                let score = danger * 100 + i64::from(r);
                if best.is_none_or(|(top, _)| score < top) {
                    best = Some((score, cell));
                }
            }
        }
    }
    best.map(|(_, cell)| cell)
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn strike_air(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    strike: &[&Own],
    intruders: &[&super::view::Seen],
    log: &mut Vec<String>,
) {
    if strike.is_empty() {
        return;
    }
    // Ready: armed and on the ground.
    let ready: Vec<&Own> = strike
        .iter()
        .copied()
        .filter(|unit| unit.ammo_full && !unit.airborne)
        .collect();
    if ready.len() * 2 < strike.len() || ready.is_empty() {
        return;
    }
    let air = force_of(&ready, profiles);
    // A new airstrike needs a current contact. Remembered anti-air cover
    // still informs the risk of flying there.
    const COVER_RADIUS: u16 = 10;
    let mut anti_air_by_cell = BTreeMap::<(u16, u16), Vec<_>>::new();
    for other in memory.objects.values() {
        if let Some(profile) = profiles.get(other.type_id)
            && profile.hits_air()
        {
            anti_air_by_cell
                .entry(other.cell)
                .or_default()
                .push((other, profile));
        }
    }
    let mut best: Option<(i64, &Seen)> = None;
    for object in &view.seen {
        let id = object.id;
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        if matches!(profile.kind, Kind::Other) {
            continue;
        }
        // Its anti-aircraft cover.
        let mut cover = Force::default();
        let (x, y) = object.cell;
        let (top, bottom) = (
            y.saturating_sub(COVER_RADIUS),
            y.saturating_add(COVER_RADIUS),
        );
        for column in x.saturating_sub(COVER_RADIUS)..=x.saturating_add(COVER_RADIUS) {
            for (&cell, defenders) in anti_air_by_cell.range((column, top)..=(column, bottom)) {
                if distance_sq(cell, object.cell) <= i32::from(COVER_RADIUS).pow(2) {
                    for &(other, profile) in defenders {
                        cover.add(other.type_id, profile, other.hp);
                    }
                }
            }
        }
        let anti_air = cover.anti_air_vs(&air, profiles);
        // Strike when the cover's anti-air fire is small next to the strike.
        let odds = ratio(&air, &cover, profiles);
        if anti_air > 0 && odds * i64::from(tuning.air_percent) < 10000 {
            continue;
        }
        let raider = intruders.iter().any(|enemy| enemy.id == id);
        let worth = match profile.kind {
            Kind::Harvester => i64::from(profile.cost) * 3,
            Kind::Defense | Kind::Building => building_worth(sim, rules, object.type_id) / 2,
            _ => i64::from(profile.cost),
        } * if raider { 4 } else { 1 };
        // What one load of the strike deals it: the share of its health it
        // takes, and all of its worth, and half again, when it destroys it.
        let sortie: i64 = ready
            .iter()
            .filter_map(|unit| Some(profiles.get(unit.type_id)?.sortie_vs(profile)))
            .sum();
        if sortie <= 0 {
            continue;
        }
        let hp = i64::from(object.hp.max(1));
        let taken = worth * (sortie * 100 / hp).min(100) / 100;
        let taken = if sortie >= hp { taken * 3 / 2 } else { taken };
        // What the anti-air around it would take of the strike.
        let risk = (anti_air * STRIKE_EXPOSURE_FRAMES / 1000 * 100 / air.hp.max(1)).min(100);
        let distance = i64::from(isqrt(distance_sq(object.cell, view.base_center)));
        let score = taken * (100 - risk) / 100 * 100 / (60 + distance);
        if best.is_none_or(|(s, other)| score > s || score == s && id < other.id) {
            best = Some((score, object));
        }
    }
    if let Some((_, target)) = best {
        let id = target.id;
        if state.strike_target != Some(id) {
            log.push(format!(
                "air strike: {} aircraft on {} at {:?}",
                ready.len(),
                sim.interner.resolve(target.type_id),
                target.cell
            ));
        }
        state.strike_target = Some(id);
        orders.attack(state, &ready, target);
    }
}

/// Cells behind the middle of the army that terror drones keep, and how far
/// past a known defense's reach.
const DRONE_BEHIND: i32 = 6;
const DRONE_CLEAR: i32 = 3;

/// Terror drones that hunt nothing keep behind the middle of the army,
/// towards home, out of reach of the enemy defenses it knows that hurt them
/// (`HoldDrones=`): sent in with the army they die to the defenses and catch
/// nothing. They hunt the vehicles that come in reach ([`hunt_with_drones`]).
fn hold_drones(
    memory: &Memory,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders,
    drones: &[&Own],
    main: &[&Own],
) {
    let Some(own) = drones.first().and_then(|drone| profiles.get(drone.type_id)) else {
        return;
    };
    let mut front: Vec<&Own> = main
        .iter()
        .copied()
        .filter(|unit| unit.kind != Kind::Air)
        .collect();
    if state.mode == Mode::Advance && front.iter().any(|unit| state.wave.contains(&unit.id)) {
        front.retain(|unit| state.wave.contains(&unit.id));
    }
    let middle = centroid(&front).unwrap_or(state.rally);
    let covered = |cell: (u16, u16)| {
        memory
            .objects
            .values()
            .filter(|object| object.building)
            .any(|object| {
                profiles.get(object.type_id).is_some_and(|defense| {
                    let reach = defense.ground_range + DRONE_CLEAR;
                    defense.kind == Kind::Defense
                        && defense.rate_vs(own) > 0
                        && distance_sq(object.cell, cell) <= reach * reach
                })
            })
    };
    let far = isqrt(distance_sq(middle, state.rally));
    let mut spot = state.rally;
    let mut back = DRONE_BEHIND;
    while back < far {
        let cell = toward(middle, state.rally, back);
        if !covered(cell) {
            spot = cell;
            break;
        }
        back += DRONE_BEHIND;
    }
    let away: Vec<&Own> = drones
        .iter()
        .copied()
        .filter(|drone| distance_sq(drone.cell, spot) > 9)
        .collect();
    orders.move_to(state, &away, spot);
}

/// Terror drones go after enemy vehicles in sight that carry no parasite
/// yet, one drone to a victim: miners first, then the dearest, near before
/// far, where the fire around the victim and the defenses along the way
/// would not kill the drone before it latches on. A drone keeps its victim
/// while that holds. Returns the drones sent.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn hunt_with_drones(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders,
    drones: &[&Own],
    log: &mut Vec<String>,
) -> Vec<u64> {
    if drones.is_empty() {
        state.prey.clear();
        return Vec::new();
    }
    let victims: Vec<&super::view::Seen> = view
        .seen
        .iter()
        .filter(|enemy| {
            matches!(
                enemy.kind,
                Kind::Vehicle | Kind::Harvester | Kind::Mcv | Kind::Transport
            )
        })
        .filter(|enemy| {
            sim.substrate.entities.get(enemy.id).is_some_and(|entity| {
                entity.category() == crate::map::entities::EntityCategory::Unit
                    && !entity.parasite.is_infested()
            })
        })
        .filter(|enemy| profiles.get(enemy.type_id).is_some_and(|p| !p.naval))
        .collect();
    // Every drone and victim it may go after, best first.
    let mut pairs: Vec<(i64, u64, u64)> = Vec::new();
    for drone in drones {
        let Some(own) = profiles.get(drone.type_id) else {
            continue;
        };
        let keeps = state.prey.get(&drone.id).copied().or_else(|| {
            state
                .orders
                .get(&drone.id)
                .filter(|order| order.kind == ATTACK)
                .map(|order| order.target)
        });
        for victim in &victims {
            let distance = isqrt(distance_sq(drone.cell, victim.cell));
            if distance > DRONE_HUNT_CELLS {
                continue;
            }
            let Some(their) = profiles.get(victim.type_id) else {
                continue;
            };
            if own.rate_vs(their) <= 0 {
                continue;
            }
            // The fire it meets: what stands around the victim, the victim
            // too, and the defenses it passes.
            let mut fire: i64 = view
                .seen
                .iter()
                .filter(|enemy| distance_sq(enemy.cell, victim.cell) <= 36)
                .filter_map(|enemy| Some(profiles.get(enemy.type_id)?.rate_vs(own)))
                .sum();
            // Without ways around them, the defenses by the straight way;
            // with them, its way weighs them below.
            if dangers.is_none() {
                fire += memory
                    .objects
                    .values()
                    .filter(|object| object.building)
                    .filter(|object| {
                        distance_to_way_sq(object.cell, drone.cell, victim.cell)
                            <= DRONE_WAY_CELLS * DRONE_WAY_CELLS
                    })
                    .filter_map(|object| Some(profiles.get(object.type_id)?.rate_vs(own)))
                    .sum::<i64>();
            }
            if fire * DRONE_EXPOSURE_FRAMES / 1000 >= i64::from(drone.hp.max(1)) {
                continue;
            }
            let worth = i64::from(their.cost)
                * match their.kind {
                    Kind::Harvester => 3,
                    Kind::Mcv => 2,
                    _ => 1,
                };
            let mut score = worth * 100 / (30 + i64::from(distance));
            // The victim it already goes after comes first.
            if keeps == Some(victim.id) {
                score = score.saturating_mul(4);
            }
            pairs.push((score, drone.id, victim.id));
        }
    }
    pairs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    // One drone to a victim, best pair first; with ways around the known
    // fire, a drone takes a victim only by a way it lives through.
    let mut sent: Vec<(u64, u64)> = Vec::new();
    let mut ways: BTreeMap<u64, Way> = BTreeMap::new();
    let mut fire_at: BTreeMap<InternedId, Vec<i64>> = BTreeMap::new();
    let mut searched = 0;
    for (_, drone, victim) in pairs {
        if sent.iter().any(|&(d, v)| d == drone || v == victim) {
            continue;
        }
        if let Some(dangers) = dangers
            && let Some(unit) = drones.iter().find(|unit| unit.id == drone)
            && let Some(own) = profiles.get(unit.type_id)
            && let Some(prey) = victims.iter().find(|enemy| enemy.id == victim)
        {
            if searched >= DRONE_WAYS {
                continue;
            }
            searched += 1;
            let fire = fire_at
                .entry(unit.type_id)
                .or_insert_with(|| dangers.fire_at(profiles, own));
            let reach = reach_of(sim, profiles, unit);
            match route::find(
                sim,
                dangers,
                fire,
                i64::from(unit.hp),
                reach,
                unit.cell,
                prey.cell,
                &[],
            ) {
                Some(way) if way.lost < 1000 => {
                    ways.insert(drone, way);
                }
                _ => continue,
            }
        }
        sent.push((drone, victim));
    }
    let fresh = sent
        .iter()
        .filter(|&&(drone, victim)| state.prey.get(&drone) != Some(&victim))
        .count();
    state.prey = sent.iter().copied().collect();
    if fresh > 0 {
        let miners = sent
            .iter()
            .filter(|&&(_, victim)| {
                victims
                    .iter()
                    .any(|enemy| enemy.id == victim && enemy.kind == Kind::Harvester)
            })
            .count();
        log.push(format!(
            "drones: {} hunt enemy vehicles ({} after miners), {} newly sent",
            sent.len(),
            miners,
            fresh
        ));
    }
    for &(drone, victim) in &sent {
        let Some(unit) = drones.iter().find(|unit| unit.id == drone) else {
            continue;
        };
        // Far from its victim, it goes by the turns of its way; near, it
        // jumps.
        let turn = ways.get(&drone).and_then(|way| {
            let end = *way.turns.last()?;
            (distance_sq(unit.cell, end) > DRONE_JUMP_CELLS * DRONE_JUMP_CELLS)
                .then(|| way.next_from(unit.cell, ROUTE_NEAR))
                .flatten()
                .filter(|&turn| turn != end)
        });
        match turn {
            Some(turn) => orders.move_to(state, &[*unit], turn),
            None => {
                if let Some(prey) = view.contact(victim) {
                    orders.attack(state, &[*unit], prey);
                }
            }
        }
    }
    sent.into_iter().map(|(drone, _)| drone).collect()
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn lead_navy(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    naval: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    unexplored: &[(u16, u16)],
    log: &mut Vec<String>,
) {
    if naval.is_empty() {
        return;
    }
    let force = force_of(naval, profiles);
    let Some(from) = naval.first().map(|unit| unit.cell) else {
        return;
    };
    // Targets the ships reach: enemy buildings and ships near water.
    let mut best: Option<(i64, u64, (u16, u16))> = None;
    for &(id, cell, type_id) in buildings {
        let Some(water) = reachable_near(sim, MovementZone::Water, from, cell, 6) else {
            continue;
        };
        let defense = enemy_near(memory, profiles, water, tuning.guard_radius, true);
        let odds = ratio(&force, &defense, profiles);
        if odds < i64::from(tuning.attack_percent) {
            continue;
        }
        let worth = building_worth(sim, rules, type_id);
        let distance = i64::from(isqrt(distance_sq(cell, from)));
        let score = worth * 100 / (40 + distance);
        if best.is_none_or(|(s, b, _)| score > s || score == s && id < b) {
            best = Some((score, id, water));
        }
    }
    match best {
        Some((_, id, water)) if force.value >= i64::from(tuning.min_attack_value) / 2 => {
            if state.naval_target != Some(id) {
                log.push(format!(
                    "navy {} ({} ships) attacks {} from {:?}",
                    force.value,
                    naval.len(),
                    memory
                        .objects
                        .get(&id)
                        .map_or("?", |object| sim.interner.resolve(object.type_id)),
                    water
                ));
            }
            state.naval_target = Some(id);
            let center = centroid(naval).unwrap_or(from);
            if distance_sq(center, water) <= 12 * 12
                && let Some(contact) = view.contact(id)
            {
                let (sieging, others): (Vec<&Own>, Vec<&Own>) =
                    naval.iter().copied().partition(|unit| {
                        profiles
                            .get(unit.type_id)
                            .is_some_and(|p| p.rate_vs_buildings() > 0)
                    });
                orders.attack(state, &sieging, contact);
                orders.attack_move(state, &others, water);
            } else {
                orders.attack_move(state, naval, water);
            }
        }
        None if buildings.is_empty()
            && let Some(water) = unexplored
                .iter()
                .filter_map(|&cell| reachable_near(sim, MovementZone::Water, from, cell, 14))
                .min_by_key(|&water| (distance_sq(water, from), water)) =>
        {
            // No enemy building known: the ships look for the enemy at the
            // start places not yet seen.
            if state.naval_target.is_some() || view.frame % 900 < 30 {
                log.push(format!(
                    "navy ({} ships) looks for the enemy at {:?}",
                    naval.len(),
                    water
                ));
            }
            state.naval_target = None;
            orders.attack_move(state, naval, water);
        }
        None if tuning.search_map
            && buildings.is_empty()
            && unexplored.is_empty()
            && let Some(water) = unexplored_blocks(sim, view, memory, from)
                .into_iter()
                .take(40)
                .find_map(|cell| reachable_near(sim, MovementZone::Water, from, cell, 6)) =>
        {
            // Every start place seen and no enemy building known: the ships
            // search the water for the enemy.
            if state.naval_target.is_some() || view.frame % 900 < 30 {
                log.push(format!(
                    "navy ({} ships) searches the water for the enemy towards {:?}",
                    naval.len(),
                    water
                ));
            }
            state.naval_target = None;
            orders.attack_move(state, naval, water);
        }
        _ => {
            state.naval_target = None;
            // Guard the water near the base.
            let home = reachable_near(sim, MovementZone::Water, from, view.base_center, 14)
                .unwrap_or(from);
            let away: Vec<&Own> = naval
                .iter()
                .copied()
                .filter(|unit| distance_sq(unit.cell, home) > 64)
                .collect();
            orders.attack_move(state, &away, home);
        }
    }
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
    orders: &mut Orders,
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
    // Engineers that no building waits for: none sent to capture or mend
    // one, nor on their way there ([`engineer_goes`] leads them turn by
    // turn).
    let engineers: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| unit.kind == Kind::Engineer && !unit.in_team && !unit.docked)
        .filter(|unit| {
            state.boarding.contains_key(&unit.id)
                || state.orders.get(&unit.id).is_none_or(|last| {
                    last.kind != CAPTURE
                        && !(last.kind == MOVE
                            && frame.saturating_sub(last.frame) < ENGINEER_TRIP_FRAMES)
                })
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
                    sim.interner.resolve(engineer.type_id),
                    engineer.id,
                    sim.interner.resolve(carrier.type_id),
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
                    sim.interner.resolve(unit.type_id),
                    unit.id,
                    sim.interner.resolve(carrier.type_id),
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
                    sim.interner.resolve(carrier.type_id),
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
    orders: &mut Orders,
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
                    sim.interner.resolve(repairer.type_id),
                    repairer.id,
                    sim.interner.resolve(vehicle.type_id),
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
    orders: &mut Orders,
    log: &mut Vec<String>,
) {
    if state.mode == Mode::Retreat {
        return;
    }
    let mut deploying: BTreeMap<InternedId, usize> = BTreeMap::new();
    let mut place = None;
    let scout = state.scout;
    let boarding: Vec<u64> = state.boarding.keys().copied().collect();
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
        let in_reach = view.seen.iter().any(|enemy| {
            (enemy.kind.fights() || enemy.kind == Kind::Defense)
                && distance_sq(enemy.cell, unit.cell) <= reach * reach
                && !deck_between(
                    sim,
                    (unit.cell, unit.on_bridge),
                    (enemy.cell, enemy.on_bridge),
                )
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
            .map(|(type_id, count)| format!("{}x{}", count, sim.interner.resolve(*type_id)))
            .collect();
        log.push(format!(
            "deploys {} near {:?}: enemies its deployed weapons hurt more are in reach",
            mix.join(","),
            place
        ));
    }
}

/// The enemy's worth on a bridge's deck that it starts to fire on the
/// bridge for, and the worth it keeps firing for once it fires.
const BLOW_VALUE: i64 = 1500;
const BLOW_KEEP: i64 = 500;
/// The most cells of one bridge's deck it looks through.
const DECK_MOST: usize = 96;
/// Frames it fires on one bridge before it looks at it afresh.
const BLOW_FRAMES: u32 = 600;
/// Frames its engineers leave a bridge it broke broken, and how near that
/// bridge's deck cell a hut of it stands, in cells.
const BLOWN_FRAMES: u32 = 18000;
pub(crate) const BLOWN_HUT_CELLS: i32 = 16;
/// Cells about each deck cell that a way without the bridge keeps out of.
const DECK_SHUN: i32 = 3;

/// Whether `cell` is part of a bridge's deck.
fn deck_at(sim: &Simulation, cell: (u16, u16)) -> bool {
    sim.map
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .is_some_and(|cell| cell.bridge_facts.has_structural_bridge())
}

/// The deck cells joined to the deck cell `cell`: its bridge's deck.
fn deck_of(sim: &Simulation, cell: (u16, u16)) -> Vec<(u16, u16)> {
    let mut deck = vec![cell];
    let mut next = 0;
    while next < deck.len() && deck.len() < DECK_MOST {
        let (x, y) = deck[next];
        next += 1;
        for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (i32::from(x) + dx, i32::from(y) + dy);
            let (Ok(nx), Ok(ny)) = (u16::try_from(nx), u16::try_from(ny)) else {
                continue;
            };
            if !deck.contains(&(nx, ny)) && deck_at(sim, (nx, ny)) {
                deck.push((nx, ny));
            }
        }
    }
    deck
}

/// Whether its land army at `home` (of `reach`) reaches the enemy at `to`
/// as well without the bridge of `deck`: by a way at most half as long
/// again, or it reaches the enemy no way by land at all.
fn spare_bridge(
    sim: &Simulation,
    dangers: &Dangers,
    reach: Reach,
    home: (u16, u16),
    to: (u16, u16),
    deck: &[(u16, u16)],
) -> bool {
    let Some(with) = route::find(sim, dangers, &[], 1, Some(reach), home, to, &[]) else {
        return true;
    };
    let shun: Vec<((u16, u16), i32)> = deck.iter().map(|&cell| (cell, DECK_SHUN)).collect();
    route::find(sim, dangers, &[], 1, Some(reach), home, to, &shun)
        .is_some_and(|without| without.path.len() * 2 <= with.path.len() * 3)
}

/// Its units whose shells break bridges fire on the deck of a bridge that
/// enemy units worth [`BLOW_VALUE`] or more stand on, where they reach it,
/// so the bridge falls with them: one bridge at a time, at one deck cell,
/// while enemy units worth [`BLOW_KEEP`] or more stay on it, for at most
/// [`BLOW_FRAMES`], while none of its own units stands on it and its land
/// army reaches the enemy as well without it ([`spare_bridge`]). A bridge
/// that fell is remembered, so its engineers leave it broken.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn blow_bridges(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders,
    dangers: Option<&Dangers>,
    home_reach: Option<Reach>,
    enemy_home: Option<(u16, u16)>,
    units: &[&Own],
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    state
        .blown
        .retain(|&(_, at)| frame.saturating_sub(at) < BLOWN_FRAMES);
    if let Some((cell, from)) = state.blowing {
        if !deck_at(sim, cell) {
            log.push(format!(
                "the bridge at {:?} fell under its fire after {} frames",
                cell,
                frame.saturating_sub(from)
            ));
            state.blown.push((cell, frame));
            state.blowing = None;
        } else if frame.saturating_sub(from) > BLOW_FRAMES {
            stop_blowing(state, frame, "its time is up", log);
        }
    }
    // The enemy on each deck: the deck, its worth and where it stands.
    type Loaded = (Vec<(u16, u16)>, i64, Vec<(u16, u16)>);
    let mut bridges: Vec<Loaded> = Vec::new();
    for enemy in view
        .seen
        .iter()
        .filter(|enemy| enemy.on_bridge && enemy.kind.fights())
    {
        let Some(profile) = profiles.get(enemy.type_id) else {
            continue;
        };
        let worth = i64::from(profile.cost) * i64::from(enemy.hp.clamp(0, profile.hp))
            / i64::from(profile.hp.max(1));
        if let Some(bridge) = bridges
            .iter_mut()
            .find(|bridge| bridge.0.contains(&enemy.cell))
        {
            bridge.1 += worth;
            bridge.2.push(enemy.cell);
        } else if deck_at(sim, enemy.cell) {
            bridges.push((deck_of(sim, enemy.cell), worth, vec![enemy.cell]));
        }
    }
    bridges.sort_by(|a, b| b.1.cmp(&a.1).then(a.2[0].cmp(&b.2[0])));
    let (Some(dangers), Some(reach), Some(to)) = (dangers, home_reach, enemy_home) else {
        stop_blowing(state, frame, "it cannot weigh the ways", log);
        cease_fire(state, orders, units, &[]);
        return;
    };
    // Why it stops firing on the bridge it fired on, should it stop.
    let mut why = "no enemy it sees stands on it";
    for (deck, worth, cells) in bridges {
        // The deck cell it fires on already.
        let firing = state
            .blowing
            .map(|(cell, _)| cell)
            .filter(|cell| deck.contains(cell));
        let mut skip = |reason: &'static str| {
            if firing.is_some() {
                why = reason;
            }
        };
        if view
            .own
            .iter()
            .any(|own| own.on_bridge && deck.contains(&own.cell))
        {
            skip("its own units stand on it");
            continue;
        }
        if worth
            < if firing.is_some() {
                BLOW_KEEP
            } else {
                BLOW_VALUE
            }
        {
            skip("too little of the enemy stands on it");
            continue;
        }
        // Else the deck cell amid the enemy on it.
        let count = cells.len() as i64;
        let middle = (
            (cells.iter().map(|cell| i64::from(cell.0)).sum::<i64>() / count) as u16,
            (cells.iter().map(|cell| i64::from(cell.1)).sum::<i64>() / count) as u16,
        );
        let Some(target) = firing.or_else(|| {
            deck.iter()
                .copied()
                .min_by_key(|&cell| (distance_sq(cell, middle), cell))
        }) else {
            continue;
        };
        let shooters: Vec<&Own> = units
            .iter()
            .copied()
            .filter(|unit| !(unit.on_bridge && deck.contains(&unit.cell)))
            .filter(|unit| {
                profiles.get(unit.type_id).is_some_and(|profile| {
                    let reach = profile.ground_range + 2;
                    profile.bridge_blow > 0
                        && !profile.airport_bound
                        && distance_sq(unit.cell, target) <= reach * reach
                })
            })
            .collect();
        if shooters.is_empty() {
            skip("none of its units reach it");
            continue;
        }
        if !spare_bridge(sim, dangers, reach, view.base_center, to, &deck) {
            skip("its army needs the bridge");
            continue;
        }
        if firing.is_none() {
            stop_blowing(state, frame, why, log);
            log.push(format!(
                "fires on the bridge at {:?} with {} units: {} enemy units worth {} stand on it",
                target,
                shooters.len(),
                cells.len(),
                worth
            ));
            state.blowing = Some((target, frame));
        }
        cease_fire(state, orders, units, &shooters);
        orders.fire_at_cell(state, &shooters, target);
        return;
    }
    stop_blowing(state, frame, why, log);
    cease_fire(state, orders, units, &[]);
}

/// It no longer fires on the bridge it fired on, if any, for `why`.
fn stop_blowing(state: &mut ArmyState, frame: u32, why: &str, log: &mut Vec<String>) {
    if let Some((cell, from)) = state.blowing.take() {
        log.push(format!(
            "stops firing on the bridge at {:?} after {} frames: {}",
            cell,
            frame.saturating_sub(from),
            why
        ));
    }
}

/// Its units still firing on a bridge ([`blow_bridges`]) that are not in
/// `keep` stop and go back to the army's post: the engine keeps a unit
/// firing on a cell till it is told otherwise.
fn cease_fire(state: &mut ArmyState, orders: &mut Orders, units: &[&Own], keep: &[&Own]) {
    let firing: Vec<&Own> = units
        .iter()
        .copied()
        .filter(|unit| {
            state
                .orders
                .get(&unit.id)
                .is_some_and(|last| last.kind == FIRE_CELL)
                && !keep.iter().any(|kept| kept.id == unit.id)
        })
        .collect();
    if !firing.is_empty() {
        let post = state.rally;
        orders.move_to(state, &firing, post);
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn engineers(
    sim: &Simulation,
    profiles: &Profiles,
    view: &View,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    dangers: Option<&Dangers>,
    home_reach: Option<Reach>,
    log: &mut Vec<String>,
) {
    let safe = |cell: (u16, u16)| {
        !view.seen.iter().any(|enemy| {
            (enemy.kind.fights() && distance_sq(enemy.cell, cell) <= 64)
                || ((enemy.kind == Kind::Defense || !enemy.cargo.is_empty())
                    && distance_sq(enemy.cell, cell) <= 100)
        })
    };
    let frame = view.frame;
    let cut_off = state.land_reach == Some(false);
    follow_hut_trips(state, view, log);
    // While the land army cannot reach the enemy, the broken bridges its
    // engineers cannot get to alive: the army clears the ground around the
    // one nearest its base.
    let mut blocked: Vec<(u16, u16)> = Vec::new();
    // Engineers on their way into a carrier are its repairers.
    let boarding: Vec<u64> = state.boarding.keys().copied().collect();
    for engineer in view
        .own
        .iter()
        .filter(|unit| unit.kind == Kind::Engineer && !unit.in_team && !boarding.contains(&unit.id))
    {
        // A broken bridge first while the land army cannot reach the enemy:
        // mending it may open the way. Else a tech building, else any broken
        // bridge (`MendBridges=`): a mended bridge opens the way to ore and
        // to the enemy.
        let hut = view
            .huts
            .iter()
            .filter(|_| cut_off || tuning.mend_bridges)
            .filter(|hut| cut_off || !blew(state, hut.1))
            .filter(|hut| !hut_given_up(state, hut.0, frame))
            .filter(|hut| safe(hut.1) && unit_reaches(sim, profiles, engineer, hut.1, 2))
            .min_by_key(|hut| (distance_sq(hut.1, engineer.cell), hut.0));
        let tech_first = !cut_off && view.tech.iter().any(|tech| safe(tech.1));
        if let Some(&(id, cell)) = hut.filter(|_| !tech_first) {
            if state
                .hut_trips
                .get(&engineer.id)
                .is_none_or(|trip| trip.hut != id)
            {
                log.push(format!(
                    "engineer {} goes to mend the bridge at the hut at {:?} from {:?}",
                    engineer.id, cell, engineer.cell
                ));
                state.hut_trips.insert(
                    engineer.id,
                    HutTrip {
                        hut: id,
                        cell,
                        since: frame,
                        nearest: distance_sq(engineer.cell, cell),
                        nearer_at: frame,
                    },
                );
            }
            if !engineer_goes(sim, profiles, state, orders, dangers, engineer, id, cell) && cut_off
            {
                blocked.push(cell);
            }
            continue;
        }
        state.hut_trips.remove(&engineer.id);
        let target = view
            .tech
            .iter()
            .filter(|tech| safe(tech.1))
            .min_by_key(|tech| distance_sq(tech.1, engineer.cell));
        if let Some(&(id, cell)) = target {
            engineer_goes(sim, profiles, state, orders, dangers, engineer, id, cell);
        }
    }
    let mut escort = blocked
        .into_iter()
        .min_by_key(|&cell| (distance_sq(cell, view.base_center), cell));
    if cut_off && escort.is_none() {
        escort = view
            .huts
            .iter()
            .filter(|hut| !safe(hut.1))
            .filter(|hut| home_reach.is_some_and(|reach| reaches(sim, reach, hut.1, 3)))
            .min_by_key(|hut| (distance_sq(hut.1, view.base_center), hut.0))
            .map(|hut| hut.1);
    }
    let post = escort.and_then(|cell| home_reach.and_then(|reach| reach_cell(sim, reach, cell, 3)));
    if post.is_some() && post != state.escort {
        log.push(format!(
            "the army clears the ground at the broken bridge's hut near {:?} for an engineer",
            post
        ));
    }
    state.escort = post;
}

/// Frames an engineer on its way to a bridge repair hut may come no nearer
/// to it before it gives that hut up, and frames its engineers then leave
/// that hut.
const HUT_STALL_FRAMES: u32 = 1800;
const HUT_SHUN_FRAMES: u32 = 9000;

/// Ends its engineers' ways to bridge repair huts that are over: the
/// bridge is whole again (mended by the engineer, which went into the hut,
/// or by another), the engineer is gone, or it came no nearer to the hut
/// for [`HUT_STALL_FRAMES`]: its engineers leave that hut a while then.
fn follow_hut_trips(state: &mut ArmyState, view: &View, log: &mut Vec<String>) {
    let frame = view.frame;
    state
        .hut_fails
        .retain(|&(_, at)| frame.saturating_sub(at) < HUT_SHUN_FRAMES);
    for (engineer, mut trip) in std::mem::take(&mut state.hut_trips) {
        let broken = view.huts.iter().any(|hut| hut.0 == trip.hut);
        let unit = view.own.iter().find(|unit| unit.id == engineer);
        let frames = frame.saturating_sub(trip.since);
        match (broken, unit) {
            // Taken for other work: its way there is over.
            (_, Some(unit)) if unit.in_team || state.boarding.contains_key(&unit.id) => {}
            (false, None) => log.push(format!(
                "engineer {} mended the bridge at the hut at {:?}, {} frames after it set out",
                engineer, trip.cell, frames
            )),
            (false, Some(_)) => log.push(format!(
                "the bridge at the hut at {:?} is whole again before engineer {} got there",
                trip.cell, engineer
            )),
            (true, None) => log.push(format!(
                "engineer {} on its way to the hut at {:?} is lost, {} frames after it set out",
                engineer, trip.cell, frames
            )),
            (true, Some(unit)) => {
                let near = distance_sq(unit.cell, trip.cell);
                if near < trip.nearest {
                    trip.nearest = near;
                    trip.nearer_at = frame;
                }
                if frame.saturating_sub(trip.nearer_at) > HUT_STALL_FRAMES {
                    log.push(format!(
                        "engineer {} gives up the hut at {:?}: at {:?} it came no nearer for {} frames",
                        engineer,
                        trip.cell,
                        unit.cell,
                        frame.saturating_sub(trip.nearer_at)
                    ));
                    state.hut_fails.push((trip.hut, frame));
                } else {
                    state.hut_trips.insert(engineer, trip);
                }
            }
        }
    }
}

/// Whether its engineers leave the bridge repair hut `hut` a while: one
/// gave it up lately ([`follow_hut_trips`]).
pub(crate) fn hut_given_up(state: &ArmyState, hut: u64, frame: u32) -> bool {
    state
        .hut_fails
        .iter()
        .any(|&(id, at)| id == hut && frame.saturating_sub(at) < HUT_SHUN_FRAMES)
}

/// Whether the bridge repair hut at `hut` stands by a bridge it broke
/// lately (`BlowBridges=`).
pub(crate) fn blew(state: &ArmyState, hut: (u16, u16)) -> bool {
    state
        .blown
        .iter()
        .any(|&(cell, _)| distance_sq(cell, hut) <= BLOWN_HUT_CELLS * BLOWN_HUT_CELLS)
}

/// An engineer goes into building `id` at `cell`; with ways around the
/// known fire, by the turns of a way it lives through, else not at all:
/// false then.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn engineer_goes(
    sim: &Simulation,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders,
    dangers: Option<&Dangers>,
    engineer: &Own,
    id: u64,
    cell: (u16, u16),
) -> bool {
    let Some(dangers) = dangers else {
        orders.capture(state, engineer, id);
        return true;
    };
    let Some(own) = profiles.get(engineer.type_id) else {
        return true;
    };
    let fire = dangers.fire_at(profiles, own);
    let reach = reach_of(sim, profiles, engineer);
    let Some(way) = route::find(
        sim,
        dangers,
        &fire,
        i64::from(engineer.hp),
        reach,
        engineer.cell,
        cell,
        &[],
    ) else {
        orders.capture(state, engineer, id);
        return true;
    };
    if way.lost >= ENGINEER_LOSS {
        return false;
    }
    let turn = (distance_sq(engineer.cell, cell) > ENGINEER_NEAR_CELLS * ENGINEER_NEAR_CELLS)
        .then(|| way.next_from(engineer.cell, ROUTE_NEAR))
        .flatten()
        .filter(|&turn| Some(&turn) != way.turns.last());
    match turn {
        Some(turn) => orders.move_to(state, &[engineer], turn),
        None => orders.capture(state, engineer, id),
    }
    true
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "army_tests.rs"]
mod tests;
