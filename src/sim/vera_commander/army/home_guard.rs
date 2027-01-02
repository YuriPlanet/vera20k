//! The anti-aircraft units VERA AI's commander keeps home while it
//! remembers enemy aircraft that came at its base (`AirGuardPercent=`,
//! docs/en/vera-ai.md, "Guards its base").

use super::{
    ArmyState, GUARD_MOST_PERCENT, Orders, fighting_profile, force_of, out_with_attack,
    reachable_near, unit_reaches,
};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::intern::InternedId;
use crate::sim::vera_commander::model::{Force, Profile, Profiles, distance_sq};
use crate::sim::vera_commander::route::{self, Dangers};
use crate::sim::vera_commander::view::{Memory, Own, View};
use crate::sim::world::Simulation;

/// How far from its post, in cells, an anti-aircraft guard may stand.
const AIR_GUARD_STAND: i32 = 5;
/// How far from its own buildings, in cells, it last saw an enemy aircraft
/// that its air guard counts: one that came at its base.
const AIR_GUARD_REACH: i32 = 20;

/// How far from its own buildings, in cells, it last saw an enemy aircraft
/// that its anti-aircraft ships count (`AirGuardShips=`): one on its way
/// in, a Kirov seen over the water before it arrives.
const AIR_GUARD_SHIPS_REACH: i32 = 40;

/// Its buildings in its base, apart from those on the water: those within
/// `RallyDistance=` and `BaseRadius=` of its middle.
fn base_buildings(
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
) -> Vec<(u64, (u16, u16))> {
    let home = tuning.rally_distance + tuning.base_radius;
    view.own
        .iter()
        .filter(|object| {
            object.kind.building()
                && profiles.get(object.type_id).is_some_and(|p| !p.naval)
                && distance_sq(object.cell, view.base_center) <= home * home
        })
        .map(|object| (object.id, object.cell))
        .collect()
}

/// The enemy aircraft it remembers last seeing within `reach` of
/// `base_buildings`: their worth, their profiles and those cells. A jet
/// that struck and flew off counts too (its sighting is `lost` once its
/// own objects see the cell empty), until `MemoryFrames=` pass.
fn remembered_fliers<'a>(
    view: &View,
    memory: &Memory,
    profiles: &'a Profiles,
    base_buildings: &[(u64, (u16, u16))],
    reach: i32,
) -> (Force, Vec<&'a Profile>, Vec<(u16, u16)>) {
    let mut force = Force::default();
    let mut kinds: Vec<&Profile> = Vec::new();
    let mut cells = Vec::new();
    for object in memory.objects.values() {
        if object.building || !view.enemies.contains(&object.owner) {
            continue;
        }
        if !base_buildings
            .iter()
            .any(|&(_, cell)| distance_sq(cell, object.cell) <= reach * reach)
        {
            continue;
        }
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        if !profile.flies || !profile.kind.fights() {
            continue;
        }
        force.add(object.type_id, profile, object.hp);
        if !kinds.iter().any(|kind| std::ptr::eq(*kind, profile)) {
            kinds.push(profile);
        }
        cells.push(object.cell);
    }
    (force, kinds, cells)
}

/// Whether `id` is already committed to a flank wing, a raid behind enemy
/// lines, or a transport/air-drop trip.
pub(super) fn busy_with_task(state: &ArmyState, id: u64) -> bool {
    out_with_attack(state, id)
        || state.hunt.as_ref().is_some_and(|hunt| hunt.units.contains(&id))
        || state.raiders.contains_key(&id)
        || state
            .trips
            .iter()
            .any(|trip| trip.passengers.contains(&id))
        || state
            .drops
            .iter()
            .any(|drop| drop.passengers.contains(&id))
}

/// With `AirGuardPercent=`, while it remembers enemy aircraft that came at
/// its base, it keeps anti-aircraft units there worth that share of them,
/// at most `GUARD_MOST_PERCENT` of its army: those nearest the building
/// nearest where it last saw one, not out with an attack, which keep to
/// it. A Harrier that strikes and flies home before anyone sent after it
/// arrives meets them there next time. Returns them; the army goes on
/// without them.
#[allow(
    clippy::too_many_arguments,
    reason = "the commander's inputs, kept explicit"
)]
pub(super) fn post_air_guard(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    land: &[&Own],
    defenders: &[&Own],
    log: &mut Vec<String>,
) -> Vec<u64> {
    if tuning.air_guard_percent <= 0 || tuning.turtle {
        return Vec::new();
    }
    let base_buildings = base_buildings(view, profiles, tuning);
    if base_buildings.is_empty() {
        return Vec::new();
    }
    let (fliers, kinds, cells) =
        remembered_fliers(view, memory, profiles, &base_buildings, AIR_GUARD_REACH);
    if fliers.is_empty() {
        return Vec::new();
    }
    let Some(post) = nearest_building(&base_buildings, &cells) else {
        return Vec::new();
    };
    let most = force_of(land, profiles).value * GUARD_MOST_PERCENT / 100;
    let want = (fliers.value.saturating_mul(i64::from(tuning.air_guard_percent)) / 100).min(most);
    let mut candidates: Vec<&Own> = land
        .iter()
        .copied()
        .filter(|unit| !defenders.iter().any(|defender| defender.id == unit.id))
        .filter(|unit| Some(unit.id) != state.scout)
        // Attacks, flank wings, raiders and boarding passengers keep their AA.
        .filter(|unit| !busy_with_task(state, unit.id))
        .filter(|unit| {
            fighting_profile(profiles, unit)
                .is_some_and(|p| kinds.iter().any(|kind| p.rate_vs(kind) > 0))
        })
        .filter(|unit| unit_reaches(sim, profiles, unit, post, 4))
        .collect();
    candidates.sort_by_key(|unit| (distance_sq(unit.cell, post), unit.id));
    let mut kept: Vec<&Own> = Vec::new();
    let mut value = 0;
    for unit in candidates {
        if value >= want {
            break;
        }
        // Never past `GUARD_MOST_PERCENT` of the army.
        let worth = crate::sim::vera_commander::model::unit_value(
            profiles,
            unit.type_id,
            unit.hp,
            &unit.cargo,
        );
        if value + worth > most {
            continue;
        }
        value += worth;
        kept.push(unit);
    }
    let away: Vec<&Own> = kept
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, post) > AIR_GUARD_STAND * AIR_GUARD_STAND)
        // A remembered flier alone cannot pull a guard off a live post.
        .filter(|unit| !tuning.next_gen
            || !super::tasks::current(state, unit).keep_post(unit, view, tuning.guard_radius))
        .collect();
    if tuning.next_gen && state.mode != super::Mode::Retreat {
        // Remember the reason for moving. If the aircraft disappears
        // before arrival, this is still a defensive post, not a rally.
        let available: Vec<_> = away.into_iter()
            .filter(|unit| !orders.in_transit(state, unit, post))
            .collect();
        orders.intercept(state, &available, post);
    } else {
        orders.during(super::Duty::AirGuard, |orders| orders.march(state, &away, post, tuning.next_gen));
    }
    if !kept.is_empty() && view.frame % 900 < tuning.think_frames.max(1) as u32 {
        log.push(format!(
            "{} anti-aircraft units worth {} guard its base at {:?} against {} remembered enemy aircraft worth {}",
            kept.len(),
            value,
            post,
            cells.len(),
            fliers.value
        ));
    }
    kept.into_iter().map(|unit| unit.id).collect()
}

/// Of `base_buildings`, the one nearest one of `cells`.
fn nearest_building(
    base_buildings: &[(u64, (u16, u16))],
    cells: &[(u16, u16)],
) -> Option<(u16, u16)> {
    base_buildings
        .iter()
        .min_by_key(|&&(id, bcell)| {
            let near = cells
                .iter()
                .map(|&cell| distance_sq(cell, bcell))
                .min()
                .unwrap_or(i32::MAX);
            (near, id)
        })
        .map(|&(_, cell)| cell)
}

/// The enemy aircraft it remembers near its base (`AirDefense=`): last
/// seen within `AIR_GUARD_REACH` of its buildings there, as its air guard
/// counts them. Their worth; nothing without them.
pub(crate) fn air_raid(
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
) -> Force {
    let base_buildings = base_buildings(view, profiles, tuning);
    remembered_fliers(view, memory, profiles, &base_buildings, AIR_GUARD_REACH).0
}

/// Where the threat to its base comes from (`AirGuardShips=`): the enemy
/// aircraft it remembers within `AIR_GUARD_SHIPS_REACH` of its buildings,
/// the nearest to its middle; else the enemy building nearest its middle.
pub(super) fn threat_from(
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    enemy_buildings: &[(u64, (u16, u16), InternedId)],
) -> Option<(u16, u16)> {
    let base_buildings = base_buildings(view, profiles, tuning);
    let (_, _, cells) = remembered_fliers(
        view,
        memory,
        profiles,
        &base_buildings,
        AIR_GUARD_SHIPS_REACH,
    );
    cells
        .into_iter()
        .min_by_key(|&cell| (distance_sq(cell, view.base_center), cell))
        .or_else(|| {
            enemy_buildings
                .iter()
                .map(|&(_, cell, _)| cell)
                .min_by_key(|&cell| (distance_sq(cell, view.base_center), cell))
        })
}

/// With `AirGuardShips=` and `AirGuardPercent=`, while it remembers enemy
/// aircraft within `AIR_GUARD_SHIPS_REACH` of its base, it keeps ships that
/// hit them on the water by the building nearest where it last saw one,
/// worth that share of them, at most `GUARD_MOST_PERCENT` of its navy, the
/// nearest first. A Kirov that comes the way the navy left meets them
/// there. Returns them; the navy goes on without them.
#[allow(
    clippy::too_many_arguments,
    reason = "the commander's inputs, kept explicit"
)]
pub(super) fn post_air_guard_ships(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    naval: &[&Own],
    log: &mut Vec<String>,
) -> Vec<u64> {
    if !tuning.air_guard_ships || tuning.air_guard_percent <= 0 || tuning.turtle {
        return Vec::new();
    }
    let base_buildings = base_buildings(view, profiles, tuning);
    let (fliers, kinds, cells) = remembered_fliers(
        view,
        memory,
        profiles,
        &base_buildings,
        AIR_GUARD_SHIPS_REACH,
    );
    if fliers.is_empty() {
        return Vec::new();
    }
    let Some(post) = nearest_building(&base_buildings, &cells) else {
        return Vec::new();
    };
    let most = force_of(naval, profiles).value * GUARD_MOST_PERCENT / 100;
    let want = (fliers
        .value
        .saturating_mul(i64::from(tuning.air_guard_percent))
        / 100)
        .min(most);
    // The water by the post, where each ship reaches it.
    let mut candidates: Vec<(&Own, (u16, u16))> = naval
        .iter()
        .copied()
        .filter(|ship| {
            fighting_profile(profiles, ship)
                .is_some_and(|p| kinds.iter().any(|kind| p.rate_vs(kind) > 0))
        })
        .filter_map(|ship| {
            let water = reachable_near(
                sim,
                MovementZone::Water,
                ship.cell,
                post,
                AIR_GUARD_SHIPS_WATER,
            )?;
            Some((ship, water))
        })
        .collect();
    candidates.sort_by_key(|&(ship, water)| (distance_sq(ship.cell, water), ship.id));
    let mut kept: Vec<(&Own, (u16, u16))> = Vec::new();
    let mut value = 0;
    for (ship, water) in candidates {
        if value >= want {
            break;
        }
        let worth = crate::sim::vera_commander::model::unit_value(
            profiles,
            ship.type_id,
            ship.hp,
            &ship.cargo,
        );
        if value + worth > most {
            continue;
        }
        value += worth;
        kept.push((ship, water));
    }
    for &(ship, water) in &kept {
        if distance_sq(ship.cell, water) > AIR_GUARD_STAND * AIR_GUARD_STAND {
            // Keep this ship assigned, but do not send it back through
            // the same firing arc that just forced it away from its post.
            let Some(leg) = (if tuning.next_gen {
                post_leg(sim, view, memory, profiles, ship, water)
            } else {
                Some(water)
            }) else {
                continue;
            };
            orders.during(super::Duty::AirGuard, |orders| orders.march(state, &[ship], leg, tuning.next_gen));
        }
    }
    if !kept.is_empty() && view.frame % 900 < tuning.think_frames.max(1) as u32 {
        log.push(format!(
            "{} anti-aircraft ships worth {} guard its base by {:?} against {} remembered enemy aircraft worth {}",
            kept.len(),
            value,
            post,
            cells.len(),
            fliers.value
        ));
    }
    kept.into_iter().map(|(ship, _)| ship.id).collect()
}

/// Where a ship sails next on its way to its post at `water`: the post, or
/// the next turn around the guns that cover the way there. None while every
/// way passes one. A straight line over land says nothing about the channel
/// the ship has to follow.
fn post_leg(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    ship: &Own,
    water: (u16, u16),
) -> Option<(u16, u16)> {
    let Some(hull) = profiles.get(ship.type_id) else { return Some(water) };
    let guns: Vec<((u16, u16), i32)> = view
        .contacts()
        .filter_map(|e| {
            let gun = profiles.get(e.type_id)?;
            (!gun.flies && gun.hits_ships && gun.ground_range > 0 && gun.rate_vs(hull) > 0)
                .then(|| (e.cell, (gun.ground_range.min(64) + 2).pow(2)))
        })
        .collect();
    if guns.is_empty() {
        return Some(water);
    }
    let dangers = Dangers::new(view, memory, profiles, &[]);
    let fire = dangers.fire_at(profiles, hull);
    let sea = super::reach_at(sim, MovementZone::Water, ship.cell);
    let hp = i64::from(ship.hp);
    let way = route::find(sim, &dangers, &fire, hp, Some(sea?), ship.cell, water, &[])?;
    // The tile it starts on is behind it once it moves.
    let crossed = way.path.iter().skip(1).chain([&water]).any(|&at| {
        guns.iter().any(|&(gun, reach)| distance_sq(gun, at) < reach)
    });
    if crossed { None } else { way.next_from(ship.cell, 4) }
}

/// How far from the building it guards, in cells, its anti-aircraft ships
/// look for water.
const AIR_GUARD_SHIPS_WATER: i32 = 14;

#[cfg(all(test, tests_sim_commander))]
#[path = "home_guard_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_commander))]
#[path = "air_guard_ships_tests.rs"]
mod ship_tests;
fn separate(a: (u16, u16), b: (u16, u16)) -> bool {
    a.0.abs_diff(b.0) > 2 || a.1.abs_diff(b.1) > 2
}

/// Leave a mixed reserve near the base while an enemy can teleport a raid.
/// Keep the existing posts if possible, even as new units leave the factory.
pub(super) fn screen<'a>(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    available: impl Iterator<Item = &'a Own>,
) -> Vec<&'a Own> {
    use super::{Duty, Kind};
    let mut pool: Vec<_> = available
        .filter(|u| {
            matches!(u.kind, Kind::Vehicle | Kind::Infantry)
                && !u.in_team
                && !u.docked
                && !u.deployed
                && !u.airborne
                && !busy_with_task(state, u.id)
                && !orders.held(u.id)
                && orders.available_for(u.id, Duty::Guard)
                && profiles
                    .get(u.type_id)
                    .is_some_and(|p| p.speed > 0 && !p.flies && p.hits_ground())
        })
        .collect();
    let budget = (pool.len() / 5).clamp(1, 6);
    let home = view.base_center;
    pool.retain(|u| {
        distance_sq(u.cell, home) <= 18 * 18 && sim.entities().attack_target_of(u.id).is_none()
    });
    pool.sort_by_key(|u| (orders.duty_of(state, u.id) != Some(Duty::Guard), u.id));
    let mut posts = Vec::new();
    let mut guards = Vec::new();
    let ring = [
        (6, 0),
        (-6, 0),
        (0, 6),
        (0, -6),
        (5, 5),
        (-5, -5),
        (-5, 5),
        (5, -5),
    ];
    for slot in 0..budget {
        let kind = if slot % 2 == 0 {
            Kind::Vehicle
        } else {
            Kind::Infantry
        };
        while !pool.is_empty() {
            let index = pool.iter().position(|u| u.kind == kind).unwrap_or(0);
            let u = pool.remove(index);
            let free = |cell| posts.iter().all(|&p| separate(cell, p));
            let post = state.orders.get(&u.id)
                .filter(|o| o.kind == super::MOVE && orders.duty_of(state, u.id) == Some(Duty::Guard))
                .map(|o| super::decode_cell_key(o.target))
                .filter(|&cell| distance_sq(cell, home) <= 10 * 10 && free(cell)
                    && !orders.blocks_ground_cell(cell, u.kind == Kind::Infantry)
                    && unit_reaches(sim, profiles, u, cell, 0));
            let at = if let Some(post) = post {
                post
            } else if distance_sq(u.cell, home) <= 10 * 10 && free(u.cell) {
                u.cell
            } else {
                let Some(cell) = ring
                    .iter()
                    .filter_map(|&(x, y)| {
                        Some((home.0.checked_add_signed(x)?, home.1.checked_add_signed(y)?))
                    })
                    .filter(|&cell| {
                        free(cell)
                            && !orders.blocks_ground_cell(cell, u.kind == Kind::Infantry)
                            && unit_reaches(sim, profiles, u, cell, 0)
                    })
                    .min_by_key(|&cell| (distance_sq(u.cell, cell), cell))
                else {
                    continue;
                };
                cell
            };
            if !orders.reserve(u.id, Duty::Guard) {
                continue;
            }
            if u.cell != at {
                orders.during(Duty::Guard, |o| o.move_to_exact(state, u, at));
            } else if matches!(u.mission, Some(super::MissionType::Move | super::MissionType::AttackMove)) {
                orders.during(Duty::Guard, |o| o.park(state, u, at));
            }
            orders.hold(u.id);
            guards.push(u);
            posts.push(at);
            break;
        }
    }
    guards
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn guard_posts_must_not_share_a_three_by_three_footprint() {
    assert!(!separate((10, 10), (12, 12)));
    assert!(separate((10, 10), (13, 12)));
    assert!(separate((10, 10), (9, 7)));
}
