//! Enemy groups (`ReadGroups=`, docs/en/vera-ai.md): the enemy units VERA AI's
//! commander sees, grouped as they stand together and followed from think
//! to think, so it knows where each group heads and what it is worth.
//!
//! A group on its way to one of its buildings or miners is met before it
//! gets there ([`approaching`]); an attack counts the enemy army it sees far
//! from its target as only partly there (`StrikeAway=`, [`split_army`]); its
//! fast units hunt enemy miners, refineries and small groups caught far from
//! the enemy army and defenses (`HuntExposed=`, [`hunt`]).

use std::collections::BTreeSet;
use vera20k_util::util::lookup_hash::LookupMap;

use super::army::{ArmyState, Orders, force_of, unit_reaches};
use super::model::{Force, Kind, Profiles, distance_sq, isqrt, ratio, toward};
use super::route::Dangers;
use super::view::{Memory, Own, View};
use crate::rules::vera_ai::BrainTuning;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

/// Enemy units at most this many cells apart stand together.
const GROUP_LINK: i32 = 6;
/// Frames between two samples of a group's way, and how many it keeps.
const TRAIL_FRAMES: u32 = 120;
const TRAIL_SAMPLES: usize = 4;
/// Frames it keeps a group it no longer sees where it was last seen.
pub(super) const GROUP_KEEP: u32 = 900;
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

pub(crate) use crate::sim::commander_state::{EnemyGroup, Hunt};

/// The groups the enemy units it sees form now, each followed on from the
/// group of `old` most of its units were in. A group it no longer sees
/// stays a while where it was last seen, unless its units are seen in
/// another.
pub(crate) fn track(view: &View, profiles: &Profiles, old: &[EnemyGroup]) -> Vec<EnemyGroup> {
    let frame = view.frame;
    // An aircraft that reloads at an airfield strikes and flies home: it
    // goes with no group.
    let units: Vec<_> = view
        .seen
        .iter()
        .filter(|enemy| enemy.kind.fights())
        .filter_map(|unit| {
            let profile = profiles.get(unit.type_id)?;
            (!profile.airport_bound).then(|| (unit, profile.value(unit.hp)))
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
    // Sweep from left to right. Only the current band and its two
    // neighbours can contain a unit within reach. Stop each chain
    // once the x gap exceeds the link distance.
    let width = GROUP_LINK as usize + 1;
    let mut points: Vec<_> = units
        .iter()
        .enumerate()
        .map(|(i, (u, _))| (u.cell, i))
        .collect();
    points.sort_unstable();
    let mut heads: Vec<Option<usize>> = Vec::new();
    let mut next = vec![None; units.len()];
    let mut previous = None;
    for (cell, index) in points {
        if let Some((at, first)) = previous
            && at == cell
        {
            root[index] = first;
            continue;
        }
        previous = Some((cell, index));
        let band = usize::from(cell.1) / width;
        if heads.len() <= band + 2 {
            heads.resize(band + 3, None);
        }
        for &head in &heads[band..band + 3] {
            let mut neighbour = head;
            while let Some(other) = neighbour {
                let at = units[other].0.cell;
                if i32::from(cell.0 - at.0) > GROUP_LINK {
                    break;
                }
                if distance_sq(cell, at) <= GROUP_LINK * GROUP_LINK {
                    let (a, b) = (top(&mut root, index), top(&mut root, other));
                    root[a.max(b)] = a.min(b);
                }
                neighbour = next[other];
            }
        }
        next[index] = heads[band + 1].replace(index);
    }

    #[derive(Default)]
    struct Cluster<'a> {
        group: EnemyGroup,
        x: u64,
        y: u64,
        last: usize,
        count: usize,
        best: usize,
        previous: Option<&'a EnemyGroup>,
    }
    // Roots are the first sightings in each group. Accumulate in
    // that order, independently of the sweep order and hash layout.
    let mut clusters = Vec::new();
    let mut row = vec![0; units.len()];
    let mut membership = LookupMap::default();
    membership.reserve(units.len());
    for (i, (unit, value)) in units.into_iter().enumerate() {
        let first = top(&mut root, i);
        if first == i {
            row[first] = clusters.len();
            clusters.push(Cluster::default());
        }
        let at = row[first];
        let cluster = &mut clusters[at];
        cluster.group.members.push(unit.id);
        cluster.group.value += value;
        cluster.x += u64::from(unit.cell.0);
        cluster.y += u64::from(unit.cell.1);
        membership.insert(unit.id, at);
    }

    // Match the most overlapping prior group, first on ties.
    // Reuse each row's counter for one old group at a time.
    let mut unseen = Vec::new();
    for (index, group) in old.iter().enumerate() {
        let mut matched = false;
        for id in &group.members {
            if let Some(&at) = membership.get(id) {
                matched = true;
                let here = &mut clusters[at];
                if here.last != index {
                    here.last = index;
                    here.count = 0;
                }
                here.count += 1;
                if here.count > here.best {
                    here.best = here.count;
                    here.previous = Some(group);
                }
            }
        }
        if !matched && group.seen != frame && frame.saturating_sub(group.seen) <= GROUP_KEEP {
            unseen.push(group);
        }
    }
    let mut groups = Vec::with_capacity(clusters.len() + unseen.len());
    for cluster in clusters {
        let mut group = cluster.group;
        let n = group.members.len() as u64;
        group.cell = ((cluster.x / n) as u16, (cluster.y / n) as u16);
        group.seen = frame;
        group.members.sort_unstable();
        if let Some(old) = cluster.previous {
            group.trail.clone_from(&old.trail);
        }
        if group
            .trail
            .last()
            .is_none_or(|&(_, at)| frame.saturating_sub(at) >= TRAIL_FRAMES)
        {
            group.trail.push((group.cell, frame));
            if group.trail.len() > TRAIL_SAMPLES {
                group.trail.remove(0);
            }
        }
        groups.push(group);
    }
    groups.extend(unseen.into_iter().cloned());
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

use crate::sim::ai_tower_caps::{SIEGE_RANGE, siege_threatens};

fn siege_column(view: &View, profiles: &Profiles, group: &EnemyGroup) -> bool {
    group.members.iter().any(|&id| view.contact(id).is_some_and(|e| {
        e.kind == Kind::Vehicle && profiles.get(e.type_id)
            .is_some_and(|p| p.ground_range >= SIEGE_RANGE && !p.flies && !p.naval)
    }))
}

pub(crate) fn siege_inbound(view: &View, profiles: &Profiles, groups: &[EnemyGroup]) -> bool {
    groups.iter().any(|g| siege_column(view, profiles, g)
        && view.own.iter().filter(|u| u.kind.building() || u.kind == Kind::Harvester)
            .any(|u| siege_threatens(g, view.frame, u.cell)))
}

/// The groups seen now, other than those of `skip`, that head for one of
/// its buildings or miners within `MEET_CELLS`: each with the nearest such
/// it came closer to, and where to meet it, halfway there.
pub(crate) fn approaching(view: &View, groups: &[EnemyGroup], skip: &[usize], profiles: Option<&Profiles>) -> Vec<Approach> {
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
        let siege = profiles.is_some_and(|p| siege_column(view, p, group));
        let Some(asset) = assets
            .iter()
            .filter(|asset| {
                group.closing_on(asset.cell) >= CLOSING_CELLS && if siege {
                    siege_threatens(group, view.frame, asset.cell)
                } else {
                    distance_sq(asset.cell, group.cell) <= MEET_CELLS * MEET_CELLS
                }
            })
            .min_by_key(|asset| (distance_sq(asset.cell, group.cell), asset.id))
        else {
            continue;
        };
        let distance = isqrt(distance_sq(asset.cell, group.cell));
        found.push(Approach {
            group: index,
            asset: (asset.type_id, asset.cell),
            meet: toward(asset.cell, group.cell, (distance / 2).min(if siege { 16 } else {MEET_OUT})),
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
    for (id, object) in memory.objects.iter() {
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
                && profiles.get(object.type_id).is_some_and(|p| {
                    p.kind == Kind::Defense || super::view::is_garrisoned(object, p)
                })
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
    for (&id, object) in memory.objects.iter() {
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
            .filter_map(|id| memory.objects.get(id).map(|object| (id, object)))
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
fn hunter(profiles: &Profiles, state: &ArmyState, orders: &Orders<'_>, unit: &Own, frame: u32) -> bool {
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
    orders: &mut Orders<'_>,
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
        for enemy in view.nearby(std::iter::once((center, HUNT_GUARD)), |enemy| {
            enemy.kind.fights() || enemy.kind == Kind::Defense || !enemy.cargo.is_empty()
        }) {
            local.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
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
            .filter(|object| {
                // A miner disappearing on a return trip is no reason to
                // turn a column around twice. Check the last known field
                // for a short time, without tracking a hidden miner.
                !object.lost
                    || (tuning.next_gen
                        && frame.saturating_sub(object.seen) <= HUNT_FRESH
                        && profiles.get(object.type_id).is_some_and(|p| p.kind == Kind::Harvester)
                        && distance_sq(center, hunt.cell) > HUNT_GUARD * HUNT_GUARD
                        && !dangers.is_some_and(|map| map.defended(hunt.cell)))
            });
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
                            sim.interner().resolve(prey.type_id),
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
    let share = match state.strategy.approach {
        crate::sim::commander_state::Approach::Raid => 50,
        crate::sim::commander_state::Approach::Defend => 20,
        _ => HUNT_SHARE,
    };
    let budget = force_of(&home, profiles).value * share / 100;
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
        sim.interner().resolve(prey.type_id),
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

#[cfg(all(test, tests_sim_commander))]
#[path = "groups_tests.rs"]
mod tests;
