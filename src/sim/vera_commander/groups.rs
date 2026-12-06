//! Enemy groups (`ReadGroups=`, docs/en/vera-ai.md): the enemy units VERA AI's
//! commander sees, grouped as they stand together and followed from think
//! to think, so it knows where each group heads and what it is worth.
//!
//! A group on its way to one of its buildings or miners is met before it
//! gets there ([`approaching`]); an attack counts the enemy army it sees far
//! from its target as only partly there (`StrikeAway=`, [`split_army`]); its
//! fast units hunt enemy miners, refineries and small groups caught far from
//! the enemy army and defenses (`HuntExposed=`, [`hunt`]).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::army::{ArmyState, Orders, force_of, unit_reaches};
use super::model::{Force, Kind, Profiles, distance_sq, isqrt, ratio, toward};
use super::route::Dangers;
use super::view::{Memory, Own, Seen, View};
use crate::rules::vera_ai::BrainTuning;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

/// Enemy units at most this many cells apart stand together.
const GROUP_LINK: i32 = 6;
/// Frames between two samples of a group's way, and how many it keeps.
const TRAIL_FRAMES: u32 = 120;
const TRAIL_SAMPLES: usize = 4;
/// Frames it keeps a group it no longer sees where it was last seen.
const GROUP_KEEP: u32 = 900;
/// A group heads for a building or miner of its own within `MEET_CELLS`
/// that it came `CLOSING_CELLS` closer to, having moved `MOVED_CELLS`; its
/// units meet it halfway, at most `MEET_OUT` cells out from what it heads
/// for.
pub(crate) const MEET_CELLS: i32 = 30;
pub(crate) const CLOSING_CELLS: i32 = 3;
const MOVED_CELLS: i32 = 3;
const MEET_OUT: i32 = 8;
/// An enemy group seen now at least `AWAY_CELLS` from an attack's target,
/// and `AWAY_MARGIN` cells farther from it than the attack, comes back too
/// late to defend it in full: it counts `AWAY_PERCENT` of itself.
pub(crate) const AWAY_PERCENT: i64 = 40;
const AWAY_CELLS: i32 = 30;
const AWAY_MARGIN: i32 = 12;

/// An enemy group.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct EnemyGroup {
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
    pub(crate) fn closing_on(&self, cell: (u16, u16)) -> i32 {
        self.trail.first().map_or(0, |&(from, _)| {
            isqrt(distance_sq(from, cell)) - isqrt(distance_sq(self.cell, cell))
        })
    }

    /// How many cells it moved since the oldest place on its trail.
    pub(crate) fn moved(&self) -> i32 {
        self.trail
            .first()
            .map_or(0, |&(from, _)| isqrt(distance_sq(from, self.cell)))
    }
}

/// The groups the enemy units it sees form now, each followed on from the
/// group of `old` most of its units were in. A group it no longer sees
/// stays a while where it was last seen, unless its units are seen in
/// another.
pub(crate) fn track(view: &View, profiles: &Profiles, old: &[EnemyGroup]) -> Vec<EnemyGroup> {
    let frame = view.frame;
    // An aircraft that reloads at an airfield strikes and flies home: it
    // goes with no group.
    let units: Vec<&Seen> = view
        .seen
        .iter()
        .filter(|enemy| enemy.kind.fights())
        .filter(|enemy| {
            profiles
                .get(enemy.type_id)
                .is_some_and(|p| !p.airport_bound)
        })
        .collect();
    let mut root: Vec<usize> = (0..units.len()).collect();
    fn top(root: &mut [usize], mut index: usize) -> usize {
        while root[index] != index {
            root[index] = root[root[index]];
            index = root[index];
        }
        index
    }
    // One representative per occupied cell suffices. Any other unit on
    // that cell has exactly the same neighbours. The ordered cell index
    // limits each search to the six-cell circle, even on a large map.
    let mut occupied = BTreeMap::<(u16, u16), usize>::new();
    let reach = GROUP_LINK as u16;
    for (index, unit) in units.iter().enumerate() {
        let cell = unit.cell;
        if let Some(&first) = occupied.get(&cell) {
            root[index] = top(&mut root, first);
            continue;
        }
        let (low, high) = (cell.1.saturating_sub(reach), cell.1.saturating_add(reach));
        for x in cell.0.saturating_sub(reach)..=cell.0.saturating_add(reach) {
            for (&neighbour, &other) in occupied.range((x, low)..=(x, high)) {
                if distance_sq(cell, neighbour) <= GROUP_LINK * GROUP_LINK {
                    let (a, b) = (top(&mut root, index), top(&mut root, other));
                    root[a.max(b)] = a.min(b);
                }
            }
        }
        occupied.insert(cell, index);
    }
    let mut clusters: BTreeMap<usize, Vec<&Seen>> = BTreeMap::new();
    for (index, unit) in units.iter().enumerate() {
        let first = top(&mut root, index);
        clusters.entry(first).or_default().push(unit);
    }
    let seen_now: BTreeSet<u64> = units.iter().map(|unit| unit.id).collect();
    let mut followed = vec![false; old.len()];
    let mut groups = Vec::new();
    for members in clusters.values() {
        let mut ids: Vec<u64> = members.iter().map(|enemy| enemy.id).collect();
        ids.sort_unstable();
        let n = members.len() as i64;
        let cell = (
            (members
                .iter()
                .map(|enemy| i64::from(enemy.cell.0))
                .sum::<i64>()
                / n) as u16,
            (members
                .iter()
                .map(|enemy| i64::from(enemy.cell.1))
                .sum::<i64>()
                / n) as u16,
        );
        let mut force = Force::default();
        for enemy in members {
            if let Some(profile) = profiles.get(enemy.type_id) {
                force.add(enemy.type_id, profile, enemy.hp);
            }
        }
        // The old group most of its units were in, the first on a tie.
        let before = old
            .iter()
            .enumerate()
            .map(|(index, group)| {
                let shared = ids
                    .iter()
                    .filter(|id| group.members.binary_search(id).is_ok())
                    .count();
                (shared, std::cmp::Reverse(index))
            })
            .filter(|&(shared, _)| shared > 0)
            .max()
            .map(|(_, std::cmp::Reverse(index))| index);
        let mut trail = match before {
            Some(index) => {
                followed[index] = true;
                old[index].trail.clone()
            }
            None => Vec::new(),
        };
        if trail
            .last()
            .is_none_or(|&(_, at)| frame.saturating_sub(at) >= TRAIL_FRAMES)
        {
            trail.push((cell, frame));
            if trail.len() > TRAIL_SAMPLES {
                trail.remove(0);
            }
        }
        groups.push(EnemyGroup {
            members: ids,
            cell,
            value: force.value,
            seen: frame,
            trail,
        });
    }
    for (index, group) in old.iter().enumerate() {
        if !followed[index]
            && group.seen != frame
            && frame.saturating_sub(group.seen) <= GROUP_KEEP
            && !group.members.iter().any(|id| seen_now.contains(id))
        {
            groups.push(group.clone());
        }
    }
    groups
}

/// A group seen now on its way to one of its buildings or miners.
pub(crate) struct Approach {
    /// The group, by index.
    pub group: usize,
    /// What it heads for: its type and cell.
    pub asset: (InternedId, (u16, u16)),
    /// Where its units meet it.
    pub meet: (u16, u16),
}

/// The groups seen now, other than those of `skip`, that head for one of
/// its buildings or miners within `MEET_CELLS`: each with the nearest such
/// it came closer to, and where to meet it, halfway there.
pub(crate) fn approaching(view: &View, groups: &[EnemyGroup], skip: &[usize]) -> Vec<Approach> {
    let assets: Vec<&Own> = view
        .own
        .iter()
        .filter(|object| object.kind.building() || object.kind == Kind::Harvester)
        .collect();
    let mut found = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        if skip.contains(&index) || group.seen != view.frame || group.moved() < MOVED_CELLS {
            continue;
        }
        let Some(asset) = assets
            .iter()
            .filter(|asset| distance_sq(asset.cell, group.cell) <= MEET_CELLS * MEET_CELLS)
            .filter(|asset| group.closing_on(asset.cell) >= CLOSING_CELLS)
            .min_by_key(|asset| (distance_sq(asset.cell, group.cell), asset.id))
        else {
            continue;
        };
        let distance = isqrt(distance_sq(asset.cell, group.cell));
        found.push(Approach {
            group: index,
            asset: (asset.type_id, asset.cell),
            meet: toward(asset.cell, group.cell, (distance / 2).min(MEET_OUT)),
        });
    }
    found
}

/// The enemy units it knows of, split into those that would defend
/// `target` against an army coming from `from`, and those of the groups it
/// sees far from the target, which would get back too late
/// (`StrikeAway=`).
pub(crate) fn split_army(
    memory: &Memory,
    profiles: &Profiles,
    groups: &[EnemyGroup],
    frame: u32,
    target: (u16, u16),
    from: (u16, u16),
) -> (Force, Force) {
    let ours = isqrt(distance_sq(from, target));
    let away: BTreeSet<u64> = groups
        .iter()
        .filter(|group| group.seen == frame)
        .filter(|group| {
            let theirs = isqrt(distance_sq(group.cell, target));
            theirs >= AWAY_CELLS && theirs >= ours + AWAY_MARGIN
        })
        .flat_map(|group| group.members.iter().copied())
        .collect();
    let mut there = Force::default();
    let mut gone = Force::default();
    for (id, object) in &memory.objects {
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        if !profile.kind.fights() {
            continue;
        }
        if away.contains(id) {
            gone.add(object.type_id, profile, object.hp);
        } else {
            there.add(object.type_id, profile, object.hp);
        }
    }
    (there, gone)
}

/// A hunt (`HuntExposed=`): fast units after an enemy miner, refinery or
/// small group caught far from the enemy army and defenses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Hunt {
    pub units: Vec<u64>,
    /// The enemy object it goes after, and where it was last seen.
    pub target: u64,
    pub cell: (u16, u16),
    /// When it set out.
    pub frame: u32,
}

/// The slowest unit that hunts (`Speed=`): faster than any miner.
const HUNT_SPEED: i32 = 6;
/// The fewest and most units of a hunt, and the most of the worth of the
/// free units at home it takes, in percent.
const HUNT_LEAST: usize = 2;
const HUNT_MOST: usize = 6;
const HUNT_SHARE: i64 = 40;
/// Enemy units seen within `HUNT_FRESH` frames and `HUNT_GUARD` cells of
/// the prey guard it; no enemy group worth more than the hunters stands
/// within `HUNT_ARMY` cells of it, and it is at most `HUNT_RANGE` cells from
/// the base.
const HUNT_FRESH: u32 = 300;
const HUNT_GUARD: i32 = 10;
const HUNT_ARMY: i32 = 20;
const HUNT_RANGE: i32 = 80;
const HUNT_RANGE_MULTI: i32 = 95;
/// A hunt lasts at most `HUNT_FRAMES`; after its prey it takes the next
/// within `HUNT_NEAR` cells of the hunters; it looks for prey every
/// `HUNT_LOOK_FRAMES`.
const HUNT_FRAMES: u32 = 2400;
const HUNT_NEAR: i32 = 16;
const HUNT_LOOK_FRAMES: u32 = 150;
/// A group is prey only once it stood still, within `HUNT_STILL` cells,
/// for `HUNT_STILL_FRAMES`: one on the move gets away.
const HUNT_STILL: i32 = 4;
const HUNT_STILL_FRAMES: u32 = 240;
/// No enemy group worth half the hunters stands within `HUNT_WAY` cells of
/// the straight way to the prey.
const HUNT_WAY: i32 = 8;
/// A hunt called off marks where its hunters met the enemy and where its
/// prey stood for `HUNT_SHUN_FRAMES`: no hunt goes within `HUNT_ARMY` cells
/// of either, nor passes within `HUNT_WAY` cells of it on its way. It keeps
/// the latest `HUNT_FAILS_MOST` of them.
const HUNT_SHUN_FRAMES: u32 = 3000;
const HUNT_FAILS_MOST: usize = 8;
/// A hunt sets out only after prey worth a `HUNT_WORTH_PART`th of its
/// hunters or more: it risks them.
const HUNT_WORTH_PART: i64 = 3;

/// One enemy a hunt may go after.
struct Prey {
    id: u64,
    type_id: InternedId,
    cell: (u16, u16),
    worth: i64,
    /// What guards it, itself too if it fights.
    guard: Force,
}

/// The enemy miners, refineries and small groups it knows of, each with
/// what guards it, that stand out of the reach of the defenses it knows and
/// far from every enemy group worth `most` or more.
fn exposed_prey(
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    dangers: Option<&Dangers>,
    groups: &[EnemyGroup],
    most: i64,
) -> Vec<Prey> {
    let frame = view.frame;
    let fresh = |seen: u32| frame.saturating_sub(seen) <= HUNT_FRESH;
    let defended = |cell: (u16, u16)| match dangers {
        Some(dangers) => dangers.defended(cell),
        None => memory.objects.values().any(|object| {
            distance_sq(object.cell, cell) <= HUNT_GUARD * HUNT_GUARD
                && profiles
                    .get(object.type_id)
                    .is_some_and(|p| p.kind == Kind::Defense || object.garrisoned(p))
        }),
    };
    let guard_of = |cell: (u16, u16)| {
        let mut guard = Force::default();
        for object in memory.objects.values() {
            if object.lost
                || !fresh(object.seen)
                || distance_sq(object.cell, cell) > HUNT_GUARD * HUNT_GUARD
            {
                continue;
            }
            if let Some(profile) = profiles.get(object.type_id)
                && (profile.kind.fights()
                    || (profile.kind == Kind::Harvester && profile.hits_ground()))
            {
                guard.add(object.type_id, profile, object.hp);
            }
        }
        guard
    };
    let army_near = |cell: (u16, u16)| {
        groups.iter().any(|group| {
            fresh(group.seen)
                && group.value >= most
                && distance_sq(group.cell, cell) <= HUNT_ARMY * HUNT_ARMY
        })
    };
    let mut prey = Vec::new();
    for (&id, object) in &memory.objects {
        if object.lost || !fresh(object.seen) && !object.building {
            continue;
        }
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        let worth = match profile.kind {
            Kind::Harvester => i64::from(profile.cost) * 3,
            Kind::Building if profile.refinery => i64::from(profile.cost) * 2,
            _ => continue,
        };
        if defended(object.cell) || army_near(object.cell) {
            continue;
        }
        prey.push(Prey {
            id,
            type_id: object.type_id,
            cell: object.cell,
            worth,
            guard: guard_of(object.cell),
        });
    }
    // A small group that stands still: its unit nearest its middle stands
    // for it.
    for group in groups {
        let still = group.moved() <= HUNT_STILL
            && group
                .trail
                .first()
                .is_some_and(|&(_, at)| frame.saturating_sub(at) >= HUNT_STILL_FRAMES);
        if group.seen != frame || group.value >= most || !still || defended(group.cell) {
            continue;
        }
        let Some((&id, object)) = group
            .members
            .iter()
            .filter_map(|id| memory.objects.get_key_value(id))
            .min_by_key(|(id, object)| (distance_sq(object.cell, group.cell), **id))
        else {
            continue;
        };
        prey.push(Prey {
            id,
            type_id: object.type_id,
            cell: group.cell,
            worth: group.value,
            guard: guard_of(group.cell),
        });
    }
    prey
}

/// Whether an enemy group seen lately worth `least` or more stands within
/// `HUNT_WAY` cells of the straight way from `from` to `to`.
fn groups_on_way(
    view: &View,
    groups: &[EnemyGroup],
    from: (u16, u16),
    to: (u16, u16),
    least: i64,
) -> bool {
    groups.iter().any(|group| {
        view.frame.saturating_sub(group.seen) <= HUNT_FRESH
            && group.value >= least
            && super::army::distance_to_way_sq(group.cell, from, to) <= HUNT_WAY * HUNT_WAY
    })
}

/// Whether a hunt from `from` to prey at `cell` comes near a place where a
/// hunt was called off within `HUNT_SHUN_FRAMES` of `frame`.
fn shunned(fails: &[((u16, u16), u32)], frame: u32, from: (u16, u16), cell: (u16, u16)) -> bool {
    fails.iter().any(|&(place, at)| {
        frame.saturating_sub(at) <= HUNT_SHUN_FRAMES
            && (distance_sq(place, cell) <= HUNT_ARMY * HUNT_ARMY
                || super::army::distance_to_way_sq(place, from, cell) <= HUNT_WAY * HUNT_WAY)
    })
}

/// Whether `unit` may hunt: a fast ground vehicle, free of other work. A
/// carrier with passengers keeps to its work (an IFV that mends, one whose
/// gunner the army needs), as does one waiting for its crew or taking in
/// infantry, a unit out with an attack and one firing on a bridge.
fn hunter(profiles: &Profiles, state: &ArmyState, orders: &Orders, unit: &Own, frame: u32) -> bool {
    unit.kind == Kind::Vehicle
        && !unit.docked
        && !unit.deployed
        && unit.passengers == 0
        && unit.cargo.is_empty()
        && !state
            .crew_wait
            .get(&unit.id)
            .is_some_and(|&since| frame.saturating_sub(since) < super::army::CREW_WAIT_FRAMES)
        && !state
            .boarding
            .values()
            .any(|&(carrier, _)| carrier == unit.id)
        && !super::army::out_with_attack(state, unit.id)
        && !orders.held(unit.id)
        && profiles
            .get(unit.type_id)
            .is_some_and(|p| p.speed >= HUNT_SPEED && p.hits_ground() && !p.flies)
}

/// Its fast units hunt enemy miners, refineries and small groups caught far
/// from the enemy army and defenses (`HuntExposed=`): enough of them to
/// beat what guards the prey by `AttackPercent=`, never more than
/// [`HUNT_SHARE`] of the free units at home. They call the hunt off when the
/// enemy around them outweighs them, and come home when nothing is left to
/// hunt near them, and no hunt goes near where one was called off lately.
/// Returns the hunters, which leave the army meanwhile.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(crate) fn hunt(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders,
    free: &[&Own],
    home_radius: i32,
    quiet: bool,
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    state
        .hunt_fails
        .retain(|&(_, at)| frame.saturating_sub(at) <= HUNT_SHUN_FRAMES);
    if let Some(hunt) = state.hunt.take() {
        let hunters: Vec<&Own> = free
            .iter()
            .copied()
            .filter(|unit| hunt.units.contains(&unit.id))
            .collect();
        let force = force_of(&hunters, profiles);
        let Some(center) = super::army::centroid(&hunters) else {
            log.push(format!(
                "hunt over: its {} hunters are gone",
                hunt.units.len()
            ));
            return Vec::new();
        };
        if frame.saturating_sub(hunt.frame) > HUNT_FRAMES {
            log.push(format!(
                "hunt over after {} frames: {} hunters come home",
                HUNT_FRAMES,
                hunters.len()
            ));
            return Vec::new();
        }
        // The enemy around them.
        let mut local = Force::default();
        for enemy in &view.seen {
            if distance_sq(enemy.cell, center) <= HUNT_GUARD * HUNT_GUARD
                && (enemy.kind.fights() || enemy.kind == Kind::Defense || !enemy.cargo.is_empty())
            {
                local.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
            }
        }
        let odds = ratio(&force, &local, profiles);
        if (!local.is_empty() && odds * i64::from(tuning.retreat_percent) < 10000)
            || dangers.is_some_and(|dangers| dangers.defended(center))
        {
            log.push(format!(
                "hunt called off: {} hunters worth {} meet enemy worth {} at {:?} (odds {}%); no hunt goes near there or {:?} a while",
                hunters.len(),
                force.value,
                local.value,
                center,
                odds,
                hunt.cell
            ));
            state.hunt_fails.push((center, frame));
            state.hunt_fails.push((hunt.cell, frame));
            let over = state.hunt_fails.len().saturating_sub(HUNT_FAILS_MOST);
            state.hunt_fails.drain(..over);
            return Vec::new();
        }
        // The prey, else the next near the hunters.
        let mut hunt = hunt;
        let alive = memory
            .objects
            .get(&hunt.target)
            .filter(|object| !object.lost);
        match alive {
            Some(object) => hunt.cell = object.cell,
            None => {
                let next =
                    exposed_prey(view, memory, profiles, dangers, &state.groups, force.value)
                        .into_iter()
                        .filter(|prey| distance_sq(prey.cell, center) <= HUNT_NEAR * HUNT_NEAR)
                        .filter(|prey| !shunned(&state.hunt_fails, frame, center, prey.cell))
                        .filter(|prey| {
                            ratio(&force, &prey.guard, profiles) >= i64::from(tuning.attack_percent)
                        })
                        .max_by_key(|prey| {
                            (
                                prey.worth * 100
                                    / (10 + i64::from(isqrt(distance_sq(prey.cell, center)))),
                                std::cmp::Reverse(prey.id),
                            )
                        });
                match next {
                    Some(prey) => {
                        log.push(format!(
                            "hunt goes on: {} hunters after {} at {:?}",
                            hunters.len(),
                            sim.interner.resolve(prey.type_id),
                            prey.cell
                        ));
                        hunt.target = prey.id;
                        hunt.cell = prey.cell;
                    }
                    None => {
                        log.push(format!(
                            "hunt over: nothing left to hunt near {:?}; {} hunters come home",
                            center,
                            hunters.len()
                        ));
                        return Vec::new();
                    }
                }
            }
        }
        if let Some(prey) = view.contact(hunt.target) {
            orders.attack(state, &hunters, prey);
        } else if tuning.multi_tactics
            && distance_sq(center, hunt.cell) > 12 * 12
            && let Some(dangers) = dangers
            && let Some(step) = super::route::find(
                sim,
                dangers,
                &dangers.defense_fire_at(profiles, &force),
                force.hp,
                super::army::reach_of(sim, profiles, hunters[0]),
                center,
                hunt.cell,
                &[],
            )
            .and_then(|way| way.next_from(center, tuning.leash))
        {
            orders.attack_move(state, &hunters, step);
        } else {
            orders.attack_move(state, &hunters, hunt.cell);
        }
        hunt.units
            .retain(|id| hunters.iter().any(|unit| unit.id == *id));
        let ids = hunt.units.clone();
        state.hunt = Some(hunt);
        return ids;
    }
    if !quiet || frame % HUNT_LOOK_FRAMES >= tuning.think_frames.max(1) as u32 {
        return Vec::new();
    }
    // Who may hunt: the fast vehicles at home, with no enemy at hand.
    let home: Vec<&Own> = free
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, view.base_center) <= home_radius * home_radius)
        .collect();
    let budget = force_of(&home, profiles).value * HUNT_SHARE / 100;
    let mut able: Vec<&Own> = home
        .iter()
        .copied()
        .filter(|unit| hunter(profiles, state, orders, unit, frame))
        .filter(|unit| {
            !view.seen.iter().any(|enemy| {
                enemy.kind.fights() && distance_sq(enemy.cell, unit.cell) <= HUNT_GUARD * HUNT_GUARD
            })
        })
        .collect();
    if able.len() < HUNT_LEAST {
        return Vec::new();
    }
    able.sort_by_key(|unit| {
        (
            std::cmp::Reverse(profiles.get(unit.type_id).map_or(0, |p| p.speed)),
            unit.id,
        )
    });
    let most = force_of(&able, profiles).value.min(budget.max(1));
    let mut best: Option<(i64, Prey, Vec<&Own>, Force)> = None;
    let hunt_range = if tuning.multi_tactics {
        HUNT_RANGE_MULTI
    } else {
        HUNT_RANGE
    };
    for prey in exposed_prey(view, memory, profiles, dangers, &state.groups, most) {
        let distance = isqrt(distance_sq(prey.cell, view.base_center));
        if distance > hunt_range {
            continue;
        }
        let Some(their) = profiles.get(prey.type_id) else {
            continue;
        };
        // The fastest that hit the prey and get there, till they beat its
        // guard.
        let mut chosen: Vec<&Own> = Vec::new();
        let mut force = Force::default();
        for unit in &able {
            if chosen.len() >= HUNT_MOST {
                break;
            }
            if chosen.len() >= HUNT_LEAST
                && ratio(&force, &prey.guard, profiles) >= i64::from(tuning.attack_percent)
            {
                break;
            }
            let Some(own) = profiles.get(unit.type_id) else {
                continue;
            };
            if own.rate_vs(their) <= 0 || !unit_reaches(sim, profiles, unit, prey.cell, 3) {
                continue;
            }
            let mut with = force.clone();
            with.add(unit.type_id, own, unit.hp);
            if with.value > budget {
                break;
            }
            force = with;
            chosen.push(unit);
        }
        if chosen.len() < HUNT_LEAST
            || ratio(&force, &prey.guard, profiles) < i64::from(tuning.attack_percent)
            || prey.worth * HUNT_WORTH_PART < force.value
        {
            continue;
        }
        // No enemy group to pass on the way, nor a place a hunt was called
        // off lately.
        let from = super::army::centroid(&chosen).unwrap_or(view.base_center);
        if groups_on_way(view, &state.groups, from, prey.cell, force.value / 2)
            || shunned(&state.hunt_fails, frame, from, prey.cell)
        {
            continue;
        }
        let score = prey.worth * 100 / (30 + i64::from(distance));
        if best.as_ref().is_none_or(|(top, ..)| score > *top) {
            best = Some((score, prey, chosen, force));
        }
    }
    let Some((_, prey, chosen, force)) = best else {
        return Vec::new();
    };
    log.push(format!(
        "hunt: {} fast units worth {} go after {} at {:?} (worth {}), guarded by {}, out of the defenses' reach and far from the enemy army",
        chosen.len(),
        force.value,
        sim.interner.resolve(prey.type_id),
        prey.cell,
        prey.worth,
        prey.guard.value
    ));
    let launch_goal = if tuning.multi_tactics
        && let Some(dangers) = dangers
        && let Some(from) = super::army::centroid(&chosen)
        && distance_sq(from, prey.cell) > 12 * 12
        && let Some(step) = super::route::find(
            sim,
            dangers,
            &dangers.defense_fire_at(profiles, &force),
            force.hp,
            super::army::reach_of(sim, profiles, chosen[0]),
            from,
            prey.cell,
            &[],
        )
        .and_then(|way| way.next_from(from, tuning.leash))
    {
        step
    } else {
        prey.cell
    };
    orders.attack_move(state, &chosen, launch_goal);
    let ids: Vec<u64> = chosen.iter().map(|unit| unit.id).collect();
    state.hunt = Some(Hunt {
        units: ids.clone(),
        target: prey.id,
        cell: prey.cell,
        frame,
    });
    ids
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "groups_tests.rs"]
mod tests;
