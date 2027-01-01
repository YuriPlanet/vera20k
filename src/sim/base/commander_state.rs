// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Serialized state for VERA AI's commander (`CommanderState`).
//!
//! Kept in `vera20k-sim-base` as pure data so `HouseState`, save/load
//! snapshots, world hashing, and factory unit-choice reads depend only on
//! these data types while the commander decision logic lives above
//! `vera20k-sim` in `vera20k-sim-commander`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::sim::intern::InternedId;
use vera20k_sim_storage::sim::dense_id_map::DenseIdMap;

/// A wanted building whose node failed to find a site this often is no
/// longer moved ahead in the base plan, until its next try comes: every
/// `SITE_RETRY_FRAMES` the failures of the refineries, naval yard, radar and
/// battle lab it may want are forgiven, since a site blocked by units or
/// buildings now may be free then.
pub const FAILED_SITES: i32 = 2;

/// Cells per side of an exploration block.
pub const BLOCK: u16 = 8;

/// Enemies destroyed this close to an attack's middle count as its progress.
pub const PROGRESS_CELLS: i32 = 20;

/// Squared distance between two cells.
#[inline]
pub fn distance_sq(a: (u16, u16), b: (u16, u16)) -> i32 {
    let dx = i64::from(a.0) - i64::from(b.0);
    let dy = i64::from(a.1) - i64::from(b.1);
    i32::try_from(dx * dx + dy * dy).unwrap_or(i32::MAX)
}

/// Integer square root, for distances in cells.
#[inline]
pub fn isqrt(value: i32) -> i32 {
    value.max(0).isqrt()
}

/// The factories' choices, best first: type array indices of each unit-choice
/// kind (`0` = Unit, `1` = NavalUnit, `2` = Infantry, `3` = Aircraft).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Plan {
    pub unit: Vec<i32>,
    pub naval: Vec<i32>,
    pub infantry: Vec<i32>,
    pub aircraft: Vec<i32>,
    /// Where war factory and naval yard share one choice (no NPatch): a
    /// ship before a land unit.
    pub naval_first: bool,
    /// Credits the factories leave for the building the base builds next.
    #[serde(default)]
    pub reserve: i32,
    /// For each kind, in slot order (`unit`, `naval`, `infantry`, `aircraft`):
    /// how many choices come first because the house needs them (a
    /// construction yard, an engineer, transports), and how many after them
    /// are about equally good.
    #[serde(default)]
    pub lead: [u8; 4],
    #[serde(default)]
    pub near: [u8; 4],
}

impl Plan {
    #[inline]
    pub fn choices_for_slot(&self, slot: usize) -> &[i32] {
        match slot {
            0 => &self.unit,
            1 => &self.naval,
            2 => &self.infantry,
            _ => &self.aircraft,
        }
    }

    /// How many of slot `slot`'s choices come first because the house needs
    /// them, and how many after them are about equally good.
    #[inline]
    pub fn spread_for_slot(&self, slot: usize) -> (usize, usize) {
        let slot = slot.min(3);
        (usize::from(self.lead[slot]), usize::from(self.near[slot]))
    }
}

/// What the land army is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Gather,
    Advance,
    Retreat,
}

/// A grinder reserving a site for a pending genetic conversion.
pub const STAGE_MUTATION: u8 = 26;
pub const COLLECT_MUTANTS: u8 = 27;
pub const MUTATION_TIMEOUT: u32 = 3600;

/// The last order a unit got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LastOrder {
    pub kind: u8,
    pub target: u64,
    pub frame: u32,
}

/// A short, committed vehicle move onto a crushable target.
pub const CRUSH_MOVE: u8 = 48;

/// An engineer's way to a bridge repair hut: the hut, where it stands,
/// since when the engineer goes there, and the nearest it came to it
/// (squared cells) and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HutTrip {
    pub hut: u64,
    pub cell: (u16, u16),
    pub since: u32,
    pub nearest: i32,
    pub nearer_at: u32,
}

/// A leg of a transport's trip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Leg {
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
pub struct Trip {
    pub transport: u64,
    pub passengers: Vec<u64>,
    pub leg: Leg,
    /// When the leg began.
    pub frame: u32,
}

/// A flying transport's drop (`air_drops`): the infantry it carries, the
/// enemy building they go for, where it lands, its way there and how far it
/// has got.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Drop {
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
pub struct Repulse {
    pub cell: (u16, u16),
    pub frame: u32,
    /// The enemy that beat it there: each unit's type and health.
    pub enemy: Vec<(InternedId, i32)>,
}

/// An attack as it set out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AttackRecord {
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

/// An enemy group.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EnemyGroup {
    /// Its units, by id, in order.
    pub members: Vec<u64>,
    /// The middle of its units.
    pub cell: (u16, u16),
    /// What it is worth.
    pub value: i64,
    /// The last frame it was seen.
    pub seen: u32,
    /// Where it stood before, the oldest first, each with its frame.
    pub trail: Vec<((u16, u16), u32)>,
}

impl EnemyGroup {
    /// How many cells closer to `cell` it came since the oldest place on
    /// its trail.
    pub fn closing_on(&self, cell: (u16, u16)) -> i32 {
        self.trail.first().map_or(0, |&(from, _)| {
            isqrt(distance_sq(from, cell)) - isqrt(distance_sq(self.cell, cell))
        })
    }

    /// How many cells it moved since the oldest place on its trail.
    pub fn moved(&self) -> i32 {
        self.trail
            .first()
            .map_or(0, |&(from, _)| isqrt(distance_sq(from, self.cell)))
    }
}

/// A hunt (`HuntExposed=`): fast units after an enemy miner, refinery or
/// small group caught far from the enemy army and defenses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hunt {
    pub units: Vec<u64>,
    /// The enemy object it goes after, and where it was last seen.
    pub target: u64,
    pub cell: (u16, u16),
    /// When it set out.
    pub frame: u32,
}

/// The current purpose of the army and its factories. A short hold
/// time keeps a scout briefly crossing sight from changing the plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Approach {
    #[default]
    Develop,
    Defend,
    Raid,
    Siege,
    Counter,
    LastStand,
}

/// A scout's progress is independent of the waypoints it is given. A new
/// route alone is no evidence that the unit managed to move.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScoutProgress {
    pub unit: Option<u64>,
    pub anchor: (u16, u16),
    pub since: u32,
    pub stalled: Option<(u64, (u16, u16), u32)>,
}

/// A short search around a scouted production site. The bit mask
/// records which of the 7 by 7 sample points have come into sight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PerimeterSearch {
    pub center: (u16, u16),
    pub checked: u64,
    pub since: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Strategy {
    pub approach: Approach,
    pub since: u32,
    pub collapse_since: Option<u32>,
    /// Cash plus expenditure. A change reveals new receipts even while
    /// the factories spend each deposit immediately.
    pub receipts: i64,
    pub last_receipt: u32,
    pub expecting_refund: bool,
    pub losses: u32,
    pub last_loss: u32,
    /// Recent destruction at the time of the last recorded loss,
    /// in hundredths of a building.
    #[serde(default)]
    pub loss_pressure: u32,
    #[serde(default)]
    pub last_alarm: u32,
    #[serde(default)]
    pub scouting: ScoutProgress,
    #[serde(default)]
    pub perimeter: Option<PerimeterSearch>,
    /// A temporarily blocked factory deserves a chance to finish.
    pub idle_since: Option<u32>,
    pub output: u32,
}

impl std::hash::Hash for Strategy {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // A legacy commander never enters strategic planning.
        if *self != Self::default() {
            self.approach.hash(state);
            self.since.hash(state);
            self.collapse_since.hash(state);
            self.receipts.hash(state);
            self.last_receipt.hash(state);
            self.expecting_refund.hash(state);
            self.losses.hash(state);
            self.last_loss.hash(state);
            self.loss_pressure.hash(state);
            self.last_alarm.hash(state);
            self.scouting.hash(state);
            if let Some(search) = self.perimeter {
                search.hash(state);
            }
            self.idle_since.hash(state);
            self.output.hash(state);
        }
    }
}

/// One independently staged assault, persisted across commander updates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrontOrder {
    pub target: u64,
    pub goal: (u16, u16),
    pub stage: (u16, u16),
    pub units: Vec<u64>,
    pub since: u32,
    pub launch: Option<u32>,
}

/// One engineer shuttle, separate from combat landings and repair crews.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TechRide {
    pub carrier: u64,
    pub engineer: u64,
    pub target: u64,
    pub since: u32,
    pub loaded: bool,
    /// Once the destination is lost, finish returning the passenger before replanning.
    #[serde(default)]
    pub returning: bool,
}

/// Why a unit owns its current orders. The command itself lives in LastOrder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Duty {
    Rally, Assemble, Advance, Engage, Guard, Intercept, Defend,
    Support, Transport, Objective, Service, Evade, Withdraw, Harvest,
    FleetPatrol, FleetAdvance, AirGuard, AirIntercept, Escort, ReturnToPort, BerthAvoidance,
    Crew, PowerAssembly, Reinforce, Recall, Infiltrate,
}

/// Remaining legs of one trip, in reverse order for advancing from the end.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Course {
    pub goal: (u16,u16),
    pub turns: Vec<(u16,u16)>,
    pub duty: Duty,
    pub started: u32,
    pub progress: u32,
    pub remaining: i32,
}

/// A temporary diversion remembers the launch, never a stale movement command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UnitTask {
    pub duty: Duty,
    pub since: u32,
    pub confirmed: u32,
    pub resume_wave: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Assembly {
    pub launch: u32,
    pub target: Option<u64>,
    pub center: (u16, u16),
    pub step: (u16, u16),
    pub started: u32,
    pub released: bool,
}

/// One infiltrator per transport. The building ID stays fixed through capture.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Insertion {
    pub passenger: u64,
    pub carrier: u64,
    pub target: u64,
    pub spy: bool,
    pub since: u32,
    pub boarded: bool,
    pub turning: Option<(u16, u16)>,
    pub released: Option<u32>,
    /// A sale needs a fresh capture by the infantry type sent on this raid.
    pub captor: Option<i32>,
}

impl ArmyState {
    /// Only the actual entrant can complete an assigned raid. A different
    /// engineer of the same type can reach the target in the same frame.
    pub fn note_engineer_capture(
        &mut self,
        building: u64,
        engineer: u64,
        infantry_type: i32,
        frame: u32,
    ) {
        if self.insertions.iter().any(|raid| {
            !raid.spy
                && raid.target == building
                && (raid.passenger != engineer
                    || (raid.released.is_some() && raid.captor != Some(infantry_type)))
        }) {
            return;
        }
        self.pending_sales.insert(building, frame);
    }
}

/// One observed airfield attack on a moving target. A return without
/// expending a round and a confirmed miss are separate outcomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AirPass {
    pub target: u64,
    pub hp: i32,
    pub cell: (u16, u16),
    pub ordered: u32,
    pub released: Option<u32>,
    pub approached: bool,
    pub evaded: bool,
}

/// Skip a failed mobile strike while the same conditions still hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MissedStrike {
    pub hp: i32,
    pub retry: u32,
    pub escaped_from: Option<(u16, u16)>,
}

/// The army's state between thinks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ArmyState {
    pub mode: Mode,
    pub mode_frame: u32,
    /// The enemy building the attack aims at.
    pub target: Option<u64>,
    pub target_cell: (u16, u16),
    /// The cell the army moves to now.
    pub step: (u16, u16),
    pub step_frame: u32,
    pub rally: (u16, u16),
    /// Active pickup specialists and unfilled orders by type and expiry.
    /// A production object keeps its ID when it leaves the factory.
    #[serde(default)]
    pub collectors: BTreeMap<u64, InternedId>,
    #[serde(default)]
    pub collector_orders: BTreeMap<InternedId, u32>,
    pub scout: Option<u64>,
    pub scout_cell: (u16, u16),
    pub scout_frame: u32,
    #[serde(default)]
    pub insertions: Vec<Insertion>,
    /// Hostile engineer captures awaiting a legal sale, by building and frame.
    #[serde(default)]
    pub pending_sales: BTreeMap<u64, u32>,
    #[serde(default)]
    pub spy_goals: BTreeMap<u64, u64>,
    #[serde(default)]
    pub insertion_retry: u32,
    /// Whether its land units reach the enemy base, and when it last looked.
    pub land_reach: Option<bool>,
    pub naval_reach: Option<bool>,
    pub reach_frame: u32,
    pub reach_cell: (u16, u16),
    /// Aircraft ID to its current pass.
    #[serde(default)]
    pub air_passes: BTreeMap<u64, AirPass>,
    #[serde(default)]
    pub missed_strikes: BTreeMap<u64, MissedStrike>,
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
    /// Staging and launched groups that have their own objectives.
    #[serde(default)]
    pub fronts: Vec<FrontOrder>,
    /// First frame to try another pair after a cancelled assault.
    #[serde(default)]
    pub front_retry: u32,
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
    /// broke raised it (`trust_after`). It wears off while the army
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
    /// Centers of active ore fields and the shared survey's frame.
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
    /// Infantry on its way into a carrier it fires from (`fill_carriers`):
    /// the carrier, and when it was sent.
    #[serde(default)]
    pub boarding: BTreeMap<u64, (u64, u32)>,
    /// The frame each carrier began to wait at home for the infantry it
    /// fires with (`fill_carriers`): a carrier waits once.
    #[serde(default)]
    pub crew_wait: BTreeMap<u64, u32>,
    /// Flying transports' drops (`air_drops`).
    #[serde(default)]
    pub drops: Vec<Drop>,
    #[serde(default)]
    pub tech_ride: Option<TechRide>,
    #[serde(default)]
    pub tasks: BTreeMap<u64, UnitTask>,
    #[serde(default)]
    pub assembly: Option<Assembly>,
    #[serde(default)]
    pub courses: BTreeMap<u64, Course>,
    /// Patient -> (facility, arrival frame, waiting cell).
    #[serde(default)]
    pub repair_queue: BTreeMap<u64, (u64, u32, (u16, u16))>,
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
    /// A second independent flank during a sufficiently large advance.
    #[serde(default)]
    pub far_flank: Option<Hunt>,
    /// Where its hunts were called off lately, with when: the place the
    /// hunters met the enemy, and their prey's.
    #[serde(default)]
    pub hunt_fails: Vec<((u16, u16), u32)>,
    #[serde(default)]
    pub strategy: Strategy,
}

/// One enemy object the commander remembers.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Remembered {
    pub owner: InternedId,
    pub type_id: InternedId,
    pub cell: (u16, u16),
    pub hp: i32,
    /// The last frame it was seen.
    pub seen: u32,
    pub building: bool,
    /// A unit whose last cell the house has seen since without it: still
    /// counted, but where it is now is not known.
    #[serde(default)]
    pub lost: bool,
    /// Who fired out of it when last seen, by type: a building occupied
    /// (`RateGarrisons=`).
    #[serde(default)]
    pub cargo: Vec<InternedId>,
}

/// What the commander remembers of the match.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Memory {
    /// Enemy objectives in stable id order. One survey replaces them together.
    pub objects: DenseIdMap<Remembered>,
    /// The exploration blocks it has seen, one bit each, row by row.
    pub explored: Vec<u64>,
    /// Blocks per row of [`Self::explored`].
    pub explored_width: u16,
    /// The start places one of its objects has had in sight.
    #[serde(default)]
    pub seen_starts: Vec<(u16, u16)>,
    /// What the enemy objects it saw destroyed cost.
    #[serde(default)]
    pub destroyed: i64,
    /// What the enemy units (not buildings) it saw destroyed cost.
    #[serde(default)]
    pub destroyed_units: i64,
    /// The last frame one of its objects had each exploration block in
    /// sight, row by row as [`Self::explored`]; 0: never. Looking again does
    /// not clear it.
    #[serde(default)]
    pub seen_at: Vec<u32>,
}

impl Memory {
    fn block_index(&self, cell: (u16, u16)) -> Option<usize> {
        let (bx, by) = (cell.0 / BLOCK, cell.1 / BLOCK);
        (bx < self.explored_width && by < self.explored_width)
            .then(|| usize::from(by) * usize::from(self.explored_width) + usize::from(bx))
    }

    /// Whether one of its objects has had start place `cell` in sight.
    pub fn start_seen(&self, cell: (u16, u16)) -> bool {
        self.seen_starts.contains(&cell)
    }

    pub fn is_explored(&self, cell: (u16, u16)) -> bool {
        self.block_index(cell).is_some_and(|index| {
            self.explored
                .get(index / 64)
                .is_some_and(|word| word & (1 << (index % 64)) != 0)
        })
    }

    pub fn mark_explored(&mut self, cell: (u16, u16), frame: u32) {
        if let Some(index) = self.block_index(cell) {
            if self.explored.len() <= index / 64 {
                self.explored.resize(index / 64 + 1, 0);
            }
            self.explored[index / 64] |= 1 << (index % 64);
            if self.seen_at.len() <= index {
                self.seen_at.resize(index + 1, 0);
            }
            self.seen_at[index] = frame.max(1);
        }
    }

    /// The last frame one of its objects had `cell`'s block in sight; 0:
    /// never.
    pub fn seen_frame(&self, cell: (u16, u16)) -> u32 {
        self.block_index(cell)
            .and_then(|index| self.seen_at.get(index).copied())
            .unwrap_or(0)
    }
}

/// High-level strategic posture shared across 2+ mutually allied VERA AI
/// commanders (`TeamCommand=`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TeamPosture {
    /// Macro and build armies together without throwing away solo pushes.
    #[default]
    Buildup,
    /// Brief staging window so early-ready allies hold until teammates gather.
    Stage,
    /// Synchronized aggressive push onto the alliance's shared front(s).
    Assault,
    /// Coordinated defensive posture: hold outbound pushes and relieve the anchor.
    Defend,
}

/// Tactical role assigned to one member during the current alliance operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TeamRole {
    /// Ordinary buildup or unable to join this operation cleanly.
    #[default]
    Hold,
    /// Primary spearhead pushing the shared focus front (up to 2 per front).
    Spearhead,
    /// Dynamic secondary/flank wing for 3+ allies pushing simultaneously.
    Flank,
    /// Ally under heavy base attack anchoring home defense.
    Anchor,
    /// Nearest able ally sending a coordinated relief force to the anchor.
    Responder,
}

/// Fair-play intent and status report published by one commander from its own
/// view and memory. Carries no enemy entity IDs, unit types, compositions, or
/// fog-of-war maps—only high-level self-status and coarse sector pings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TeamReport {
    /// Frame this member last refreshed its report.
    pub frame: u32,
    /// Member's base center cell (for responder distance and front convergence).
    pub base: (u16, u16),
    /// Member's current rally cell.
    pub rally: (u16, u16),
    /// Field army credit value available to commit.
    pub army_value: i64,
    /// Count of mobile non-infantry combat units available.
    pub mobile_count: u16,
    /// Whether this member's own army is rested and ready to stage/push.
    pub ready_to_push: bool,
    /// Whether this member's land army can currently reach an enemy base.
    pub land_open: bool,
    /// Active live raid/threat credit value inside this member's base (0 when quiet).
    pub distress_value: i64,
    /// Own defending force value (home army + local static defenses).
    pub home_defense_value: i64,
    /// Cell where this member asks for defensive relief.
    pub distress_cell: (u16, u16),
    /// Optional coarse primary front sector ping from this member's own sightings.
    pub front_ping: Option<(u16, u16)>,
    /// Optional coarse secondary front sector ping far from `front_ping`.
    pub alt_front_ping: Option<(u16, u16)>,
    /// Rough defense credit estimate around `front_ping` as this member judges it.
    pub front_defense: i64,
    /// This member's own combat-odds percentage against `front_ping` (0 if none).
    #[serde(default)]
    pub front_raw_odds: i64,
    /// Target valuation score of `front_ping`.
    pub front_score: i64,
    /// Assigned sector and estimated travel frames at assembly, never a route or enemy ID.
    #[serde(default)]
    pub approach_time: Option<((u16, u16), u32)>,
    /// Member's current land army mode.
    pub mode: Mode,
    /// Frame when the current land army mode started (`ArmyState::mode_frame`).
    #[serde(default)]
    pub mode_frame: u32,
    /// Coarse centroid of this member's mobile land force (for recall distance).
    #[serde(default)]
    pub army_centroid: (u16, u16),
    /// Frame when this member last retreated from an assault.
    pub retreat_frame: u32,
    /// True while this member's active advance has a live progressing wave.
    pub advancing: bool,
}

/// Per-member assignment in a [`TeamPlan`]: house id, role, and target sector cell.
pub type TeamAssignment = (InternedId, TeamRole, Option<(u16, u16)>);

/// Alliance-wide strategic directive owned solely by the alliance's canonical
/// leader (lowest house-order living eligible VERA AI member).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TeamPlan {
    pub posture: TeamPosture,
    /// Frame when the current posture began (preserved across `Buildup -> Stage`
    /// so cancelled/timed-out staging never resets buildup timers).
    pub since: u32,
    /// Frame when the current `Stage` hold began (0 outside `Stage`).
    #[serde(default)]
    pub stage_since: u32,
    /// Frame when the coordinator last evaluated this plan.
    pub updated: u32,
    /// Last frame any member of the alliance reported active distress.
    pub last_distress: u32,
    /// Primary focus sector cell for `Stage` / `Assault` (and buildup scouting).
    pub focus_cell: Option<(u16, u16)>,
    /// Secondary/flank sector cell for 3+ allies when a second front exists.
    pub flank_cell: Option<(u16, u16)>,
    /// Ally currently anchored in `Defend` and its relief cell.
    pub defend_ally: Option<InternedId>,
    pub defend_cell: (u16, u16),
    /// Relief need (distress minus partial home defense) for Responder sizing.
    pub defend_need: i64,
    /// Combined army value committed across assigned attackers.
    pub committed_value: i64,
    /// Per-member role and target sector assignments for this operation.
    pub assignments: Vec<TeamAssignment>,
    /// Frame until which a new offensive stage waits after an ended assault.
    pub cooldown_until: u32,
    /// True right after cleanly repelling a `Defend` crisis to invite a counter-push.
    pub counter_window: bool,
    /// True once any assigned attacker has retreated during the current `Assault`.
    #[serde(default)]
    pub had_retreat: bool,
    /// True when the current operation launched via long-buildup relaxation.
    #[serde(default)]
    pub relaxed: bool,
}

/// Per-house team-coordinator state inside [`CommanderState`].
/// Stays empty in 1v1, solo VERA seats, and legacy profiles, hashing zero bytes
/// when empty so 1v1 and historical replay hashes remain bit-for-bit unchanged.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamCoordState {
    #[serde(default)]
    pub report: Option<TeamReport>,
    /// Populated only on the alliance's canonical leader house.
    #[serde(default)]
    pub plan: Option<TeamPlan>,
}

impl std::hash::Hash for TeamCoordState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        if self.report.is_some() || self.plan.is_some() {
            b"vera-team-coord-v1".hash(state);
            self.report.hash(state);
            self.plan.hash(state);
        }
    }
}

/// A refinery ordered for an incoming outpost. Bind the request to the
/// actual factory product as soon as it exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OutpostRefinery {
    pub goal: (u16, u16),
    pub product: Option<u64>,
    pub since: u32,
}

/// The commander's memory and plans, saved with its house.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CommanderState {
    pub next_think: u32,
    pub army: ArmyState,
    pub memory: Memory,
    pub plan: Plan,
    pub last_report: u32,
    /// The building it wants next, a BuildingType index.
    #[serde(default)]
    pub wanted_building: Option<i32>,
    /// The frame its wanted buildings' failed sites are next forgiven.
    #[serde(default)]
    pub site_retry_frame: u32,
    /// Alliance-level team coordination state (`TeamCommand=`).
    #[serde(default)]
    pub team: TeamCoordState,
    #[serde(default)]
    pub outpost_refinery: Option<OutpostRefinery>,
}

impl CommanderState {
    /// A delivery owns the hull from rendezvous through unloading. The
    /// passenger can still enter the target and the escort can still fire.
    fn delivery_carriers(&self) -> impl Iterator<Item = u64> + '_ {
        self.army.insertions.iter()
            .filter(|ride| ride.released.is_none())
            .map(|ride| ride.carrier)
    }

    fn held_by_task(&self, id: u64) -> bool {
        self.army.tasks.get(&id).is_some_and(|task| {
            task.duty == Duty::Service
                || (task.duty == Duty::Engage && self.army.orders.get(&id)
                    .is_some_and(|o| o.kind == CRUSH_MOVE))
                || (task.duty == Duty::Crew && self.army.crew_wait.contains_key(&id))
        })
    }

    pub fn holds_vehicle(&self, id: u64) -> bool {
        self.held_by_task(id) || self.delivery_carriers().any(|carrier| carrier == id)
    }

    pub fn held_vehicles(&self) -> impl Iterator<Item = u64> + '_ {
        // A carrier can be waiting for a passenger without a movement
        // task. Replay the same holds even during that gap.
        let mut ids: Vec<_> = self.army.tasks.keys().copied()
            .filter(|&id| self.held_by_task(id))
            .chain(self.delivery_carriers())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn plan_mut_for_test(&mut self) -> &mut Plan {
        &mut self.plan
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_wanted_building_for_test(&mut self, building: Option<i32>) {
        self.wanted_building = building;
    }

    /// What its factories build next.
    #[inline]
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// The building the commander wants moved ahead in the base plan, if any.
    #[inline]
    pub fn wanted_building(&self) -> Option<i32> {
        self.wanted_building
    }

    /// A commander seated at `frame` in house `array_index` first thinks
    /// that many frames later, wrapping at `think_frames`. A match's houses
    /// then spread their thinks over the frames instead of every commander
    /// thinking on the same one, as `HouseState::team_phase` spreads the
    /// first team checks.
    pub fn delay_first_think(&mut self, frame: i32, array_index: i32, think_frames: i32) {
        let phase = array_index.rem_euclid(think_frames.max(1));
        self.next_think = u32::try_from(frame.saturating_add(phase)).unwrap_or(0);
    }

    /// The frame it thinks next.
    #[cfg(any(test, feature = "test-support"))]
    pub fn next_think_for_test(&self) -> u32 {
        self.next_think
    }
}
