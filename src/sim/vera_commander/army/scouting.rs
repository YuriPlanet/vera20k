//! Scouting and ore-field tracking for Brutal VERA AI's commander.

use super::groups::GROUP_KEEP;
use super::{
    ArmyState, ORE_APART, ORE_CELLS, ORE_FRAMES, Orders, ROUTE_NEAR, SCOUT_BASE_MARGIN,
    SCOUT_BASE_MARGIN_SAFE, SCOUT_FRESH, SCOUT_LOSS, SCOUT_STALE_MOST, SCOUT_TRIES, WATCH_ARMY,
    WATCH_CHEAP_COST, WATCH_COST, reach_of, unit_reaches,
};
use crate::rules::vera_ai::BrainTuning;
use crate::sim::commander_state::{ScoutProgress, TeamPosture};
use crate::sim::intern::InternedId;
use crate::sim::vera_commander::model::{Profiles, distance_sq, isqrt, toward};
use crate::sim::vera_commander::route::{self, Dangers, Way};
use crate::sim::vera_commander::team::TeamBrief;
use crate::sim::vera_commander::view::{Memory, Own, View};
use crate::sim::world::Simulation;

/// After contact is lost, check the surroundings of the last known
/// base, including its shore. Touching a corner of an exploration block
/// does not mean every building in the block has actually been seen.
pub(super) fn check_perimeter(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fliers: &[&Own],
    known_buildings: bool,
) {
    use crate::rules::object_type::FactoryType;
    use crate::sim::commander_state::PerimeterSearch;

    if known_buildings {
        let site = view
            .seen
            .iter()
            .filter_map(|s| {
                let p = profiles.get(s.type_id)?;
                let factory = p.factory?;
                (s.kind.building() && !p.naval_factory).then_some((
                    factory == FactoryType::BuildingType,
                    std::cmp::Reverse(s.id),
                    s.cell,
                ))
            })
            .max();
        if let Some((yard, _, center)) = site
            && (yard || state.strategy.perimeter.is_none_or(|s| s.since.is_some()))
        {
            state.strategy.perimeter = Some(PerimeterSearch {
                center,
                ..Default::default()
            });
        }
        return;
    }
    let Some(mut sweep) = state.strategy.perimeter else {
        return;
    };
    if fliers.is_empty()
        || state.mode == super::Mode::Retreat
        || state.strategy.approach == super::Approach::Defend
    {
        return;
    }
    let start = *sweep.since.get_or_insert(view.frame);
    if view.frame.saturating_sub(start) >= 4500 {
        state.strategy.perimeter = None;
        return;
    }
    let bounds = sim.playfield_bounds();
    let mut pending = Vec::new();
    for index in 0..49_i32 {
        let mask = 1u64 << index;
        if sweep.checked & mask != 0 {
            continue;
        }
        let x = i32::from(sweep.center.0) + (index % 7 - 3) * 7;
        let y = i32::from(sweep.center.1) + (index / 7 - 3) * 7;
        if x < 0
            || y < 0
            || x > i32::from(u16::MAX)
            || y > i32::from(u16::MAX)
            || bounds.is_some_and(|b| !b.contains_geometry_packed(x, y))
        {
            continue;
        }
        let cell = (x as u16, y as u16);
        if view.sight.sees(cell) {
            sweep.checked |= mask;
        } else {
            pending.push(cell);
        }
    }
    if pending.is_empty() {
        state.strategy.perimeter = None;
        return;
    }
    state.strategy.perimeter = Some(sweep);

    // Keep existing assignments before selecting the nearest free points.
    // Other fliers continue the wider search. These are movement orders
    // only, and move through the normal visibility and engagement rules.
    let mut free = Vec::new();
    for &unit in fliers
        .iter()
        .filter(|u| !orders.held(u.id) && !u.deployed && !u.deploy_transitioning)
        .take(4)
    {
        let prior = state
            .orders
            .get(&unit.id)
            .filter(|last| last.kind == super::ATTACK_MOVE && last.frame >= start);
        if let Some(slot) = pending
            .iter()
            .position(|&cell| prior.is_some_and(|last| last.target == super::cell_key(cell)))
        {
            free.push((unit, Some(pending.swap_remove(slot))));
        } else {
            free.push((unit, None));
        }
    }
    for (unit, prior) in free {
        let destination = prior.or_else(|| {
            let (slot, _) = pending
                .iter()
                .enumerate()
                .min_by_key(|&(_, &cell)| (distance_sq(unit.cell, cell), cell))?;
            Some(pending.swap_remove(slot))
        });
        if let Some(cell) = destination {
            orders.attack_move(state, &[unit], cell);
            orders.hold(unit.id);
        }
    }
}

/// A recent interception near a public start can justify checking it
/// before searching every other corner. This is a movement destination,
/// never a sighting. Ignore isolated scouts, raids near our own base and
/// ambiguous evidence between two possible starts.
pub(super) fn likely_start(
    base: (u16, u16),
    frame: u32,
    groups: &[super::EnemyGroup],
    starts: &[(u16, u16)],
) -> Option<(u16, u16)> {
    let mut best = None;
    let mut runner_up = 0;
    for &cell in starts {
        let score = groups
            .iter()
            .filter(|group| group.members.len() >= 2)
            .map(|group| {
                let age = frame.saturating_sub(group.seen);
                let d = distance_sq(group.cell, cell);
                if age >= GROUP_KEEP || d > 24 * 24 || d >= distance_sq(group.cell, base) {
                    return 0;
                }
                // Halve the weight at twelve cells and decay to zero
                // with the commander's existing group memory.
                group.value.clamp(0, 8000) * i64::from(GROUP_KEEP - age) * 144
                    / (i64::from(GROUP_KEEP) * i64::from(144 + d))
            })
            .sum::<i64>();
        if best.is_none_or(|(top, _)| score > top) {
            runner_up = best.map_or(0, |(top, _)| top);
            best = Some((score, cell));
        } else {
            runner_up = runner_up.max(score);
        }
    }
    best.filter(|&(score, _)| score >= 900 && score * 2 > runner_up * 3)
        .map(|(_, site)| site)
}

/// Nearby help is worth a detour. A distant ally's attack should not
/// pull a scout across the map away from a promising local lead.
fn search_cost(distance: i32, ally: bool, clue: bool, continuing: bool, claimed: bool) -> i64 {
    let weight = 100 + 60 * i64::from(ally) + 100 * i64::from(clue) + 35 * i64::from(continuing);
    (i64::from(distance) + 8) * if claimed { 2000 } else { 1000 } / weight
}

/// Detect a scout circling a local obstacle despite receiving fresh
/// waypoints. Reaching the destination or advancing resets the watch.
fn stalled(
    progress: &mut ScoutProgress,
    unit: u64,
    at: (u16, u16),
    destination: (u16, u16),
    frame: u32,
) -> bool {
    if progress.unit != Some(unit)
        || distance_sq(progress.anchor, at) >= 10 * 10
        || distance_sq(at, destination) <= 5 * 5
    {
        progress.unit = Some(unit);
        progress.anchor = at;
        progress.since = frame;
    }
    if frame.saturating_sub(progress.since) < 900 {
        return false;
    }
    progress.unit = None;
    progress.stalled = Some((unit, destination, frame.saturating_add(1800)));
    true
}

/// `ScoutTurnBack=`: what of the scout's progress a think without stall
/// detection keeps: the wait of a scout that turned back
/// ([`turn_back`]) until it is over, with `turn_back` frames set.
fn kept_progress(progress: ScoutProgress, turn_back: u32, frame: u32) -> ScoutProgress {
    ScoutProgress {
        stalled: progress
            .stalled
            .filter(|&(_, _, until)| turn_back > 0 && frame < until),
        ..ScoutProgress::default()
    }
}

/// `ScoutTurnBack=`: whether `scout` turned back, finding no way it lives
/// through, and still waits at the rally point.
fn waits(progress: &ScoutProgress, scout: u64, frame: u32) -> bool {
    progress
        .stalled
        .is_some_and(|(unit, _, until)| unit == scout && frame < until)
}

/// `ScoutTurnBack=`: `scout`, out and heading for `place`, found no way it
/// lives through to any place it would look at; it waits at the rally point
/// for `turn_back` frames.
fn turn_back(
    progress: &mut ScoutProgress,
    scout: u64,
    place: (u16, u16),
    turn_back: u32,
    frame: u32,
) {
    if turn_back > 0 {
        progress.unit = None;
        progress.stalled = Some((scout, place, frame.saturating_add(turn_back)));
    }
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
    memory: &Memory,
    state: &ArmyState,
    buildings: &[(u64, (u16, u16), InternedId)],
    enemy_home: Option<(u16, u16)>,
    cheap_scout: bool,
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
    let recently_seen_base = cheap_scout
        && buildings.iter().any(|(id, _, _)| {
            memory
                .objects
                .get(id)
                .is_some_and(|object| view.frame.saturating_sub(object.seen) < SCOUT_FRESH * 2)
        });
    if !buildings.is_empty() && !recently_seen_base {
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
        let margin = if cheap_scout {
            SCOUT_BASE_MARGIN_SAFE
        } else {
            SCOUT_BASE_MARGIN
        };
        let extent = buildings
            .iter()
            .map(|(_, cell, _)| isqrt(distance_sq(*cell, middle)))
            .max()
            .unwrap_or(0)
            .min(30)
            + margin;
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
pub(super) fn ore_fields(
    view: &View,
    previous: &[(u16, u16)],
    is_ore: impl Fn((u16, u16)) -> bool,
) -> Vec<(u16, u16)> {
    let block = crate::sim::vera_commander::view::BLOCK;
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
#[cfg(all(test, tests_sim_commander))]
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn scout(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    land: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    unexplored: &[(u16, u16)],
    enemy_home: Option<(u16, u16)>,
    dangers: Option<&Dangers>,
    log: &mut Vec<String>,
) {
    scout_with_team(
        sim,
        view,
        memory,
        profiles,
        tuning,
        state,
        orders,
        land,
        buildings,
        unexplored,
        enemy_home,
        dangers,
        None,
        log,
    );
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn scout_with_team(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    land: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    unexplored: &[(u16, u16)],
    enemy_home: Option<(u16, u16)>,
    dangers: Option<&Dangers>,
    team_brief: Option<TeamBrief>,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    let finding = buildings.is_empty() && !unexplored.is_empty();
    let reroute = tuning.next_gen && tuning.cheap_scout && finding;
    let wait_frames = tuning.scout_turn_back.max(0) as u32;
    let progress = &mut state.strategy.scouting;
    if !reroute {
        *progress = kept_progress(*progress, wait_frames, frame);
    } else {
        if progress.stalled.is_some_and(|(_, _, until)| frame >= until) {
            progress.stalled = None;
        }
        if let Some(unit) = land.iter().find(|u| Some(u.id) == state.scout)
            && !(wait_frames > 0 && waits(progress, unit.id, frame))
            && stalled(progress, unit.id, unit.cell, state.scout_cell, frame)
        {
            log.push(format!(
                "scout {} stalled near {:?}, trying a different route",
                unit.id, unit.cell
            ));
            state.scout = None;
        }
    }
    let blocked = progress.stalled;
    let alive = state.scout.is_some_and(|id| {
        land.iter().any(|unit| {
            unit.id == id
                && (!tuning.cheap_scout
                    || finding
                    || profiles
                        .get(unit.type_id)
                        .is_some_and(|p| p.cost <= WATCH_CHEAP_COST && !p.parasite))
        })
    });
    if tuning.cheap_scout && !alive && !finding && state.scout.is_some() {
        // Release an expensive opening search scout back to the main army once
        // the enemy base is found, without triggering a death cooldown.
        state.scout = None;
    }
    if tuning.cheap_scout && alive {
        state.scout_frame = frame.max(1);
    }
    if !finding && (!tuning.keep_scouting || land.len() < WATCH_ARMY) {
        state.scout = None;
        return;
    }
    if tuning.keep_scouting
        && (state.ore_frame == 0 || frame.saturating_sub(state.ore_frame) >= ORE_FRAMES)
    {
        if let Some(terrain) = sim.resolved_terrain() {
            let ore = crate::rules::terrain_rules::LandType::Tiberium.as_index();
            state.ore = ore_fields(view, &state.ore, |(x, y)| {
                terrain.cell(x, y).is_some_and(|cell| cell.land_type == ore)
            });
        }
        state.ore_frame = frame.max(1);
    }
    if !alive {
        if tuning.cheap_scout {
            state.scout = None;
            // A replacement search should never take another defender
            // away in the middle of a raid. Resume when the alarm clears.
            if tuning.next_gen
                && (state.strategy.approach == super::Approach::Defend
                    || (state.raid >= 1000 && frame.saturating_sub(state.raid_frame) < 450))
            {
                return;
            }
            let cooldown = if finding {
                tuning.scout_frames as u32
            } else {
                (tuning.scout_frames as u32).saturating_mul(2)
            };
            if state.scout_frame != 0 && frame.saturating_sub(state.scout_frame) < cooldown {
                return;
            }
            let eligible = |unit: &&Own| {
                !unit.deployed
                    && !blocked.is_some_and(|(id, _, _)| unit.id == id)
                    && !state.wave.contains(&unit.id)
                    && !state.relief.contains(&unit.id)
                    && unit.cargo.is_empty()
            };
            let cheap_key = |unit: &&Own| {
                let profile = profiles.get(unit.type_id);
                let speed = profile.map_or(0, |p| p.speed);
                let cost = profile.map_or(1000, |p| p.cost);
                (
                    i32::from(speed >= 6),
                    std::cmp::Reverse(cost),
                    speed,
                    std::cmp::Reverse(unit.id),
                )
            };
            let pick = if finding {
                let reaches_unexplored = |unit: &&Own| {
                    unexplored
                        .iter()
                        .any(|&cell| unit_reaches(sim, profiles, unit, cell, 5))
                };
                // Prefer a cheap fast scout (e.g. attack dog) first; during
                // the opening search a fast vehicle can cover a large map
                // when no inexpensive alternative is available.
                let cheap_fast = land
                    .iter()
                    .filter(|unit| eligible(unit) && reaches_unexplored(unit))
                    .filter(|unit| {
                        profiles.get(unit.type_id).is_some_and(|p| {
                            p.cost <= WATCH_CHEAP_COST && p.speed >= 6 && !p.parasite
                        })
                    })
                    .max_by_key(|unit| cheap_key(unit));
                // When the land patrols repeatedly fail to locate a base,
                // use a free, fast flier that can cross the gap. It still
                // needs a survivable route and returns on first contact.
                let aerial = || {
                    if !tuning.next_gen || frame < 5400 {
                        return None;
                    }
                    land.iter()
                        .filter(|unit| eligible(unit) && reaches_unexplored(unit))
                        .filter(|unit| {
                            profiles.get(unit.type_id).is_some_and(|p| {
                                p.flies && !p.airport_bound && p.speed >= 6 && p.cost <= 1400
                            })
                        })
                        .max_by_key(|unit| cheap_key(unit))
                };
                let first = if blocked.is_some() {
                    aerial().or(cheap_fast)
                } else {
                    cheap_fast.or_else(aerial)
                };
                first.or_else(|| {
                    // An opening vehicle can establish contact quickly.
                    // Losing it is a reason to try a cheap scout instead
                    // of sending the rest of the starting tanks in turn.
                    if state.scout_frame == 0 || (!tuning.next_gen && frame < 4500) {
                        land.iter()
                            .filter(|unit| eligible(unit) && reaches_unexplored(unit))
                            .filter(|unit| {
                                profiles
                                    .get(unit.type_id)
                                    .is_some_and(|p| p.cost <= 1000 && !p.parasite)
                            })
                            .max_by_key(|unit| {
                                let profile = profiles.get(unit.type_id);
                                let speed = profile.map_or(0, |p| p.speed);
                                let cost = profile.map_or(1000, |p| p.cost);
                                (speed * 100 - cost / 10, std::cmp::Reverse(unit.id))
                            })
                    } else {
                        land.iter()
                            .filter(|unit| eligible(unit) && reaches_unexplored(unit))
                            .filter(|unit| {
                                profiles
                                    .get(unit.type_id)
                                    .is_some_and(|p| p.cost <= WATCH_CHEAP_COST && !p.parasite)
                            })
                            .max_by_key(|unit| cheap_key(unit))
                    }
                })
            } else {
                land.iter()
                    .filter(|unit| eligible(unit))
                    .filter(|unit| {
                        profiles
                            .get(unit.type_id)
                            .is_some_and(|p| p.cost <= WATCH_CHEAP_COST && !p.parasite)
                    })
                    .max_by_key(|unit| cheap_key(unit))
            };
            state.scout = pick.map(|unit| unit.id);
            if let Some(unit) = pick {
                state.scout_frame = frame.max(1);
                log.push(format!(
                    "scout {} sent to {}",
                    sim.interner().resolve(unit.type_id),
                    if finding {
                        "find the enemy"
                    } else {
                        "watch the map"
                    }
                ));
            }
        } else {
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
                    sim.interner().resolve(unit.type_id),
                    if finding {
                        "find the enemy"
                    } else {
                        "watch the map"
                    }
                ));
            }
        }
    }
    let Some(scout) = state
        .scout
        .and_then(|id| land.iter().find(|unit| unit.id == id))
    else {
        return;
    };
    // A scout that turned back waits at the rally point before it heads out
    // again (`ScoutTurnBack=`): the enemy it saw is still about when it is
    // out of sight.
    if wait_frames > 0 && waits(&state.strategy.scouting, scout.id, frame) {
        orders.move_to(state, &[scout], state.rally);
        return;
    }
    let fire = match (dangers, profiles.get(scout.type_id)) {
        (Some(dangers), Some(own)) => dangers.fire_at(profiles, own),
        _ => Vec::new(),
    };
    let mut assignment = None;
    let (cell, way) = if finding {
        if tuning.cheap_scout {
            let mut starts: Vec<(u16, u16)> = unexplored
                .iter()
                .copied()
                .filter(|&cell| unit_reaches(sim, profiles, scout, cell, 5))
                .collect();
            // Investigate a teammate's announced front or the alliance's shared
            // offensive sector ping (never a Defend allied-base cell). The scout
            // still reaches it safely and confirms the enemy with its own vision.
            let team_sector = team_brief
                .filter(|b| b.posture != TeamPosture::Defend)
                .and_then(|b| b.sector);
            let front = tuning
                .next_gen
                .then(|| super::cooperation::offensive(sim, view))
                .flatten();
            let assigned = if tuning.next_gen && starts.len() > 1 {
                super::cooperation::scout_routes(sim, view)
            } else {
                Default::default()
            };
            let nearest = starts
                .iter()
                .copied()
                .min_by_key(|&cell| (distance_sq(cell, scout.cell), cell));
            let clue = if tuning.next_gen && starts.len() > 1 {
                likely_start(view.base_center, frame, &state.groups, &starts)
            } else {
                None
            };
            starts.sort_by_key(|&cell| {
                let distance = distance_sq(cell, scout.cell);
                if !tuning.next_gen {
                    return (0, distance, cell);
                }
                let join = front.is_some_and(|(_, site)| distance_sq(cell, site) <= 16 * 16)
                    || team_sector.is_some_and(|site| distance_sq(cell, site) <= 24 * 24);
                let continuing = alive && state.scout_cell == cell;
                let claimed = !continuing
                    && (assigned.contains(&cell)
                        || blocked.is_some_and(|(_, site, _)| site == cell));
                let cost = search_cost(
                    isqrt(distance),
                    join,
                    clue == Some(cell),
                    continuing,
                    claimed,
                );
                (cost, distance, cell)
            });
            let any_start = !starts.is_empty();
            let chosen = starts.into_iter().find_map(|cell| {
                Some((cell, scout_way(sim, profiles, dangers, &fire, scout, cell)?))
            });
            let Some((cell, way)) = chosen else {
                // Every unexplored start is blocked by known fire: wait at rally.
                if alive && any_start {
                    let place = state.scout_cell;
                    turn_back(
                        &mut state.strategy.scouting,
                        scout.id,
                        place,
                        wait_frames,
                        frame,
                    );
                }
                orders.move_to(state, &[scout], state.rally);
                return;
            };
            if let Some((ally, site)) = front
                && cell != state.scout_cell
                && distance_sq(cell, site) <= 16 * 16
            {
                assignment = Some(format!(
                    "team scout: checking {:?} near {}'s advance",
                    cell,
                    sim.interner().resolve(ally)
                ));
            } else if let Some(other) = nearest
                && other != cell
                && cell != state.scout_cell
                && assigned.contains(&other)
                && !assigned.contains(&cell)
            {
                assignment = Some(format!(
                    "team scout: checks {:?} while an ally covers {:?}",
                    cell, other
                ));
            }
            (cell, way)
        } else {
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
        }
    } else {
        let mut watch_list = watch_places(
            view,
            memory,
            state,
            buildings,
            enemy_home,
            tuning.cheap_scout,
        );
        // When the alliance coordinator announces a shared offensive front
        // sector we have not yet personally scouted, prioritize checking it safely.
        if let Some(sector) = team_brief
            .filter(|b| b.posture != TeamPosture::Defend)
            .and_then(|b| b.sector)
            && !buildings
                .iter()
                .any(|&(_, site, _)| distance_sq(site, sector) <= 28 * 28)
        {
            watch_list.push((sector, 4));
        }
        let mut scored: Vec<(i64, (u16, u16))> = watch_list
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
            if alive && !scored.is_empty() {
                let place = state.scout_cell;
                turn_back(
                    &mut state.strategy.scouting,
                    scout.id,
                    place,
                    wait_frames,
                    frame,
                );
            }
            orders.move_to(state, &[scout], state.rally);
            return;
        };
        if cell != state.scout_cell {
            log.push(format!(
                "scout {} watches {:?}, not seen for {} frames",
                sim.interner().resolve(scout.type_id),
                cell,
                frame.saturating_sub(memory.seen_frame(cell))
            ));
        }
        (cell, way)
    };
    let to = way
        .and_then(|way| way.next_from(scout.cell, ROUTE_NEAR))
        .unwrap_or(cell);
    // The route grid can move an intermediate waypoint by a tile on
    // every think. Let the pathfinder finish a safe leg instead of
    // continually resetting it on the same side of an obstacle.
    if reroute
        && alive
        && cell == state.scout_cell
        && let Some(last) = state.orders.get(&scout.id)
        && last.kind == super::MOVE
        && frame.saturating_sub(last.frame) < 300
        && scout.mission == Some(super::MissionType::Move)
    {
        let prior = ((last.target >> 16) as u16, last.target as u16);
        if distance_sq(prior, to) <= 6 * 6
            && distance_sq(prior, scout.cell) > ROUTE_NEAR * ROUTE_NEAR
            && !dangers.is_some_and(|grid| grid.defended(prior))
        {
            return;
        }
    }
    if tuning.next_gen
        && !view.sight.sees(state.scout_cell)
        && super::keep_heading(state, scout, to, frame)
        && !dangers.is_some_and(|grid| grid.defended(state.scout_cell))
    {
        return;
    }
    state.scout_cell = cell;
    let before = orders.groups.len();
    orders.move_to(state, &[scout], to);
    if orders.groups.len() != before
        && let Some(message) = assignment
    {
        log.push(message);
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::EnemyGroup;
    use super::*;

    #[test]
    fn next_gen_a_new_waypoint_does_not_hide_a_stalled_scout() {
        let mut p = ScoutProgress::default();
        let goal = (285, 196);
        assert!(!stalled(&mut p, 8820, (116, 171), goal, 2));
        assert!(!stalled(&mut p, 8820, (137, 173), goal, 1082));
        assert!(!stalled(&mut p, 8820, (134, 173), (356, 205), 1592));
        assert!(stalled(&mut p, 8820, (136, 173), goal, 2162));
        assert_eq!(p.stalled, Some((8820, goal, 3962)));
        assert!(!stalled(&mut p, 9, (136, 173), goal, 2192));
        assert!(!stalled(&mut p, 9, (151, 173), goal, 3092));
        assert!(!stalled(&mut p, 9, (285, 196), goal, 3992));
    }

    /// `ScoutTurnBack=`: the scout that turned back waits until its wait is
    /// over, no other scout does, and a think without stall detection keeps
    /// only that wait, and only with the key set.
    #[test]
    fn a_turned_back_scout_waits_out_its_turn_back() {
        let mut p = ScoutProgress::default();
        turn_back(&mut p, 7, (40, 40), 0, 100);
        assert_eq!(p, ScoutProgress::default());
        turn_back(&mut p, 7, (40, 40), 1500, 100);
        assert!(waits(&p, 7, 1599));
        assert!(!waits(&p, 8, 1599));
        assert!(!waits(&p, 7, 1600));
        let watching = ScoutProgress {
            unit: Some(7),
            anchor: (30, 30),
            since: 90,
            ..p
        };
        assert_eq!(
            kept_progress(watching, 1500, 1599),
            ScoutProgress {
                stalled: Some((7, (40, 40), 1600)),
                ..ScoutProgress::default()
            }
        );
        assert_eq!(
            kept_progress(watching, 1500, 1600),
            ScoutProgress::default()
        );
        assert_eq!(kept_progress(watching, 0, 1599), ScoutProgress::default());
    }

    #[test]
    fn next_gen_prefers_nearby_intelligence_and_limits_allied_detours() {
        let nearest = search_cost(40, false, false, false, false);
        assert!(search_cost(54, true, false, false, false) < nearest);
        assert!(search_cost(155, true, false, false, false) > nearest);
        assert!(search_cost(50, false, true, false, false) < nearest);
        assert!(search_cost(40, false, false, false, true) > nearest);
        assert!(search_cost(45, false, false, true, false) < nearest);
    }

    #[test]
    fn next_gen_weighs_only_recent_unambiguous_groups_away_from_home() {
        let patrol = EnemyGroup {
            members: (1..=9).collect(),
            cell: (169, 62),
            value: 3274,
            seen: 8102,
            ..Default::default()
        };
        assert_eq!(
            likely_start(
                (126, 21),
                8102,
                &[patrol],
                &[(23, 126), (77, 179), (180, 77)]
            ),
            Some((180, 77))
        );
        let base = (77, 179);
        let mut frame = 903;
        let starts = [
            (23, 126),
            (126, 21),
            (79, 76),
            (130, 73),
            (129, 128),
            (71, 132),
        ];
        let mut group = EnemyGroup {
            members: (1..=8).collect(),
            cell: (66, 142),
            value: 2997,
            seen: 903,
            ..Default::default()
        };
        assert_eq!(
            likely_start(base, frame, &[group.clone()], &starts),
            Some((71, 132))
        );
        assert_eq!(
            likely_start(base, frame, &[group.clone()], &[(61, 132), (71, 132)]),
            None
        );
        frame += 901;
        assert_eq!(likely_start(base, frame, &[group.clone()], &starts), None);
        group.seen = frame;
        group.members.truncate(1);
        assert_eq!(likely_start(base, frame, &[group], &starts), None);
    }
}
