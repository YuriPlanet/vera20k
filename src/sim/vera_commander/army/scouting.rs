//! Scouting and ore-field tracking for Brutal VERA AI's commander.

use super::{
    ArmyState, ORE_APART, ORE_CELLS, ORE_FRAMES, Orders, ROUTE_NEAR, SCOUT_BASE_MARGIN,
    SCOUT_BASE_MARGIN_SAFE, SCOUT_FRESH, SCOUT_LOSS, SCOUT_STALE_MOST, SCOUT_TRIES, WATCH_ARMY,
    WATCH_CHEAP_COST, WATCH_COST, reach_of, unit_reaches,
};
use crate::rules::vera_ai::BrainTuning;
use crate::sim::intern::InternedId;
use crate::sim::vera_commander::model::{Profiles, distance_sq, isqrt, toward};
use crate::sim::vera_commander::route::{self, Dangers, Way};
use crate::sim::vera_commander::view::{Memory, Own, View};
use crate::sim::world::Simulation;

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
    let frame = view.frame;
    let finding = buildings.is_empty() && !unexplored.is_empty();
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
                // early opening search (< 4500 frames) before the enemy base is
                // found, fall back to a fast reachable unit so large 6-player
                // maps aren't searched at infantry walking speed.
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
                cheap_fast.or_else(aerial).or_else(|| {
                    if state.scout_frame == 0 || frame < 4500 {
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
    let fire = match (dangers, profiles.get(scout.type_id)) {
        (Some(dangers), Some(own)) => dangers.fire_at(profiles, own),
        _ => Vec::new(),
    };
    let (cell, way) = if finding {
        if tuning.cheap_scout {
            let mut starts: Vec<(u16, u16)> = unexplored
                .iter()
                .copied()
                .filter(|&cell| unit_reaches(sim, profiles, scout, cell, 5))
                .collect();
            // Investigate a teammate's announced front. The scout must
            // still reach it safely and confirm the enemy for itself.
            let front = tuning
                .next_gen
                .then(|| super::cooperation::offensive(sim, view))
                .flatten();
            let assigned = if tuning.next_gen && starts.len() > 1 {
                super::cooperation::scout_routes(sim, view)
            } else {
                Default::default()
            };
            let nearest = starts.iter().copied().min_by_key(|&cell| (distance_sq(cell, scout.cell),cell));
            starts.sort_by_key(|&cell| {
                let join = front.is_some_and(|(_, site)| distance_sq(cell, site) <= 16 * 16);
                // Keep a route already accepted. Split up at the next
                // assignment, without turning a scout around mid-trip.
                let claimed = assigned.contains(&cell) && state.scout_cell != cell;
                (!join, claimed, distance_sq(cell, scout.cell), cell)
            });
            let chosen = starts.into_iter().find_map(|cell| {
                Some((cell, scout_way(sim, profiles, dangers, &fire, scout, cell)?))
            });
            let Some((cell, way)) = chosen else {
                // Every unexplored start is blocked by known fire: wait at rally.
                orders.move_to(state, &[scout], state.rally);
                return;
            };
            if let Some((ally, site)) = front
                && cell != state.scout_cell
                && distance_sq(cell, site) <= 16 * 16
            {
                log.push(format!(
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
                log.push(format!(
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
        let mut scored: Vec<(i64, (u16, u16))> = watch_places(
            view,
            memory,
            state,
            buildings,
            enemy_home,
            tuning.cheap_scout,
        )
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
    if tuning.next_gen
        && !view.sight.sees(state.scout_cell)
        && super::keep_heading(state, scout, to, frame)
        && !dangers.is_some_and(|grid| grid.defended(state.scout_cell))
    {
        return;
    }
    state.scout_cell = cell;
    orders.move_to(state, &[scout], to);
}
