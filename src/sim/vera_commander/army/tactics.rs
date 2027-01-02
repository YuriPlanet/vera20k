//! Multi-tactic army coordination for Brutal VERA AI (`MultiTactics=yes`).
//!
//! Coordinates:
//! - Flanking wings synchronized with large main advances (fast
//!   units hitting an outer secondary target >= 18 cells from the main front).
//! - Siege Chopper (`IsSimpleDeployer=`, `DeployFire=`) standoff deployment
//!   over passable land and undeployment when advancing/retreating.
//! - Floating Disc (`DrainWeapon=`) power-plant blackout and refinery drain
//!   sorties away from heavy anti-air cover.
//! - Allied Spy disguise (`MakeupKit`) + building infiltration (`CaptureBuilding`)
//!   with detector avoidance, and C4 commando building sabotage (`PlantC4`).

use std::collections::BTreeMap;

use super::*;

/// Minimum attacking-wave size and value before splitting a second prong.
const FLANK_MAIN_MIN_UNITS: usize = 8;
const FLANK_MAIN_MIN_VALUE: i64 = 10_000;
/// Fast flank wing bounds: cohesive squad (never 1-by-1 trickling).
const FLANK_WING_MIN_UNITS: usize = 3;

/// Minimum separation between the primary and secondary front, in cells.
const FLANK_MIN_SEPARATION: i32 = 18;
/// Maximum duration of a flank wing before survivors rejoin the main force.
const FLANK_MAX_FRAMES: u32 = 2400;
/// Cooldown after a flank wing finishes before splitting another.
const FLANK_COOLDOWN_FRAMES: u32 = 1800;
/// Maximum retained fail/cooldown entries in `ArmyState::hunt_fails`.
const HUNT_FAILS_MOST: usize = 8;
/// A spy carrier waiting at a waypoint for an entrance to clear.
pub(super) const SPY_WAIT: u8 = 38;
/// Frames a deployed Siege Chopper waits without a ground target before packing up.
const SIEGE_IDLE_UNDEPLOY_FRAMES: u32 = 90;
/// Radius around a Spy/target checked for enemy disguise detectors (dogs/sensors).
const DETECTOR_AVOID_CELLS: i32 = 9;
const DETECTOR_TARGET_CELLS: i32 = 6;
/// Radius checked for anti-air cover around a Floating Disc drain target.
const DRAIN_COVER_RADIUS: u16 = 10;

/// Picks a wide lateral bend waypoint swinging away from the main front when
/// the flank wing is still far from its secondary target.
#[allow(
    clippy::too_many_arguments,
    reason = "stateless lateral bend inputs, kept explicit"
)]
fn flank_lateral_via(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    members: &[&Own],
    from: (u16, u16),
    target_cell: (u16, u16),
    main_target: (u16, u16),
) -> Option<(u16, u16)> {
    let len = isqrt(distance_sq(from, target_cell));
    if len < 18 {
        return None;
    }
    let mid = toward(from, target_cell, len / 2);
    let bend = (len / 3).clamp(10, 28);
    let reach = members
        .iter()
        .find(|u| u.kind == Kind::Vehicle)
        .and_then(|u| reach_of(sim, profiles, u));
    [-1i32, 1i32]
        .into_iter()
        .filter_map(|side| {
            let raw = sideways(mid, from, target_cell, side * bend);
            let wp = match reach {
                Some(r) => reach_cell(sim, r, raw, 5)?,
                None if staging::air_slot_in_play(sim, view, raw) => raw,
                None => return None,
            };
            let def = defenses_on_way(memory, profiles, from, wp, tuning.guard_radius).value
                + defenses_on_way(memory, profiles, wp, target_cell, tuning.guard_radius).value;
            let away_from_main = isqrt(distance_sq(wp, main_target));
            Some((def, std::cmp::Reverse(away_from_main), wp))
        })
        .min_by_key(|&(def, rev_away, wp)| (def, rev_away, wp))
        .map(|(_, _, wp)| wp)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn air_flank_stays_within_the_map_when_the_outer_bend_leaves_it() {
    use super::tests::huts_view;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini("")).unwrap();
    let sim = rival_arena_with_size(&rules, 8, 64);
    let profiles = Profiles::new(sim.interner(), &rules);
    let flier = Own {
        kind: Kind::Air,
        airborne: true,
        ..super::tests::engineer_at(1, (10, 57))
    };
    let mut view = huts_view(0, vec![flier], vec![]);
    view.map_size = (64, 64);
    let via = flank_lateral_via(
        &sim,
        &view,
        &Memory::default(),
        &profiles,
        &BrainTuning::default(),
        &[&view.own[0]],
        (10, 57),
        (50, 57),
        (50, 10),
    );
    assert_eq!(via, Some((30, 44)));
}

/// Manages up to two flanks, or splits them from `main` when a
/// large advance is underway and a softer secondary front exists.
///
/// Returns the IDs committed to either flank (excluded from `main`).
#[allow(
    clippy::too_many_arguments,
    reason = "commander tactical pass inputs, kept explicit"
)]
pub(super) fn manage_flank_wing(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &[&Own],
    enemy_buildings: &[(u64, (u16, u16), InternedId)],
    log: &mut Vec<String>,
) -> Vec<u64> {
    if !tuning.multi_tactics || tuning.turtle || state.mode == Mode::Gather {
        state.far_flank = None;
        return Vec::new();
    }

    let launching = state.hunt.is_none() && state.far_flank.is_none();
    // Count only units that can receive an order. A simultaneous push
    // under the Iron Curtain has already claimed part of the wave.
    if launching && (state.mode != Mode::Advance || state.wave.len() < FLANK_MAIN_MIN_UNITS) {
        return Vec::new();
    }
    let ready: Vec<_> = if launching {
        let wave: BTreeSet<_> = state.wave.iter().copied().collect();
        let guard: BTreeSet<_> = state.guard.iter().copied().collect();
        main.iter()
            .copied()
            .filter(|u| {
                wave.contains(&u.id)
                    && !guard.contains(&u.id)
                    && !orders.held(u.id)
                    && !u.docked
                    && !fronts::committed(state, u.id)
            })
            .collect()
    } else {
        main.iter()
            .copied()
            .filter(|u| !orders.held(u.id) && !u.docked)
            .collect()
    };
    let can_split = launching && tuning.next_gen && ready.len() >= 24;
    // A surviving wing keeps its own lifetime. Never replace its partner.
    let mut ids = if launching || state.hunt.is_some() {
        direct_wing(
            sim,
            rules,
            view,
            memory,
            profiles,
            tuning,
            dangers,
            state,
            orders,
            &ready,
            enemy_buildings,
            log,
        )
    } else {
        Vec::new()
    };
    if state.far_flank.is_some() || (can_split && state.hunt.is_some()) {
        let assigned: BTreeSet<_> = ids.iter().copied().collect();
        let rest: Vec<_> = ready
            .into_iter()
            .filter(|u| !assigned.contains(&u.id))
            .collect();
        // While one wing is steered, the other reserves its sector.
        std::mem::swap(&mut state.hunt, &mut state.far_flank);
        ids.extend(direct_wing(
            sim,
            rules,
            view,
            memory,
            profiles,
            tuning,
            dangers,
            state,
            orders,
            &rest,
            enemy_buildings,
            log,
        ));
        std::mem::swap(&mut state.hunt, &mut state.far_flank);
    }
    for wing in state.hunt.iter_mut().chain(&mut state.far_flank) {
        wing.units.sort_unstable();
    }
    ids
}

fn open_flank_sector(state: &ArmyState, id: u64, cell: (u16, u16)) -> bool {
    let apart = |other, site| id != other && distance_sq(cell, site) >= FLANK_MIN_SEPARATION.pow(2);
    state.target != Some(id)
        && distance_sq(cell, state.target_cell) >= FLANK_MIN_SEPARATION.pow(2)
        && state
            .far_flank
            .as_ref()
            .is_none_or(|wing| apart(wing.target, wing.cell))
        && state
            .fronts
            .iter()
            .all(|front| apart(front.target, front.goal))
}

#[allow(
    clippy::too_many_arguments,
    reason = "commander tactical pass inputs, kept explicit"
)]
fn direct_wing(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &[&Own],
    enemy_buildings: &[(u64, (u16, u16), InternedId)],
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    if let Some(mut wing) = state.hunt.take() {
        let assigned: BTreeSet<_> = wing.units.iter().copied().collect();
        let members: Vec<&Own> = main
            .iter()
            .copied()
            .filter(|unit| assigned.contains(&unit.id))
            .collect();
        let release_to_rally = |state: &mut ArmyState,
                                orders: &mut Orders<'_>,
                                members: &[&Own],
                                cell: (u16, u16),
                                record_fail: bool|
         -> Vec<u64> {
            if !members.is_empty() {
                orders.move_to(state, members, state.rally);
                for &u in members {
                    orders.hold(u.id);
                }
            }
            if record_fail {
                state.hunt_fails.push((cell, frame));
                let over = state.hunt_fails.len().saturating_sub(HUNT_FAILS_MOST);
                state.hunt_fails.drain(..over);
            }
            members.iter().map(|u| u.id).collect()
        };
        if members.len() < 2 {
            log.push("flank wing ended: too few units left, survivors regroup".to_owned());
            return release_to_rally(state, orders, &members, wing.cell, true);
        }
        let Some(center) = centroid(&members) else {
            state.hunt_fails.push((wing.cell, frame));
            let over = state.hunt_fails.len().saturating_sub(HUNT_FAILS_MOST);
            state.hunt_fails.drain(..over);
            return Vec::new();
        };
        if frame.saturating_sub(wing.frame) > FLANK_MAX_FRAMES {
            log.push(format!(
                "flank wing ended after {} frames: {} units return",
                FLANK_MAX_FRAMES,
                members.len()
            ));
            return release_to_rally(state, orders, &members, wing.cell, false);
        }
        if state.mode == Mode::Retreat && distance_sq(center, wing.cell) > 14 * 14 {
            log.push(format!(
                "flank wing recalled with retreating main army ({} units)",
                members.len()
            ));
            return release_to_rally(state, orders, &members, wing.cell, false);
        }

        // Check local enemy combat threat; pull back cleanly if outnumbered.
        let force = force_of(&members, profiles);
        let mut local = Force::default();
        for enemy in view.nearby(std::iter::once((center, 14)), |_| true) {
            if (enemy.kind.fights() || enemy.kind == Kind::Defense || !enemy.cargo.is_empty())
                && !profiles.get(enemy.type_id).is_some_and(|p| p.airport_bound)
            {
                local.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
            }
        }
        let odds = ratio(&force, &local, profiles);
        if !local.is_empty() && odds * i64::from(tuning.retreat_percent) < 10_000 {
            log.push(format!(
                "flank wing retreats: {} units worth {} vs local {} at {:?} (odds {}%)",
                members.len(),
                force.value,
                local.value,
                center,
                odds
            ));
            return release_to_rally(state, orders, &members, center, true);
        }

        // A moving miner is only a target while it stays in this sector.
        // Keep the old building as the center so the chase cannot drift away.
        if !memory.objects.get(&wing.target).is_some_and(|site| {
            site.building
                && !site.lost
                && site.cell == wing.cell
                && open_flank_sector(state, wing.target, site.cell)
        }) {
            let next_building = enemy_buildings
                .iter()
                .filter(|&&(id, cell, type_id)| {
                    open_flank_sector(state, id, cell)
                        && !state.avoid.iter().any(|(a, _)| *a == id)
                        && !state.unreachable.contains(&id)
                        && distance_sq(cell, wing.cell) <= 14 * 14
                        && building_worth(profiles, type_id) > 0
                })
                .min_by_key(|&&(id, cell, _)| (distance_sq(cell, center), id))
                .map(|&(id, cell, _)| (id, cell));
            if let Some((next_id, next_cell)) = next_building {
                wing.target = next_id;
                wing.cell = next_cell;
            } else if let Some(harv) = view
                .contacts()
                .filter(|e| {
                    e.kind == Kind::Harvester
                        && distance_sq(e.cell, wing.cell) <= 14 * 14
                        && open_flank_sector(state, e.id, e.cell)
                })
                .min_by_key(|e| (distance_sq(e.cell, center), e.id))
            {
                orders.attack(state, &members, harv);
                wing.target = harv.id;
                wing.units = members.iter().map(|u| u.id).collect();
                let ids = wing.units.clone();
                state.hunt = Some(wing);
                return ids;
            } else {
                log.push(format!(
                    "flank wing cleared sector {:?}: {} units rejoin",
                    wing.cell,
                    members.len()
                ));
                return release_to_rally(state, orders, &members, wing.cell, false);
            }
        }

        if distance_sq(center, wing.cell) <= 12 * 12 {
            if let Some(contact) = view.contact(wing.target) {
                orders.attack(state, &members, contact);
            } else {
                orders.attack_move(state, &members, wing.cell);
            }
        } else {
            let via = flank_lateral_via(
                sim,
                view,
                memory,
                profiles,
                tuning,
                &members,
                center,
                wing.cell,
                state.target_cell,
            );
            let goal = via.unwrap_or(wing.cell);
            let step = dangers
                .and_then(|grid| army_way(sim, profiles, grid, &members, center, goal))
                .and_then(|way| way.next_from(center, tuning.leash))
                .unwrap_or(goal);
            orders.attack_move(state, &members, step);
        }
        wing.units = members.iter().map(|u| u.id).collect();
        let ids = wing.units.clone();
        state.hunt = Some(wing);
        return ids;
    }

    // Try launching a new synchronized flank wing during a large main advance.
    state
        .hunt_fails
        .retain(|&(_, at)| frame.saturating_sub(at) <= 3000);
    if state.mode != Mode::Advance
        || state.hunt_fails.iter().any(|&(_, at)| {
            at >= state.mode_frame && frame.saturating_sub(at) < FLANK_COOLDOWN_FRAMES
        })
        || enemy_buildings.len() < 2
    {
        return Vec::new();
    }
    let wave_units = main;
    if wave_units.len() < FLANK_MAIN_MIN_UNITS {
        return Vec::new();
    }
    let wave_value = force_of(wave_units, profiles).value;
    if wave_value < FLANK_MAIN_MIN_VALUE {
        return Vec::new();
    }
    let wave_center = centroid(wave_units).unwrap_or(state.rally);
    // The map remembers defenses, but individual mobile guards also matter
    // at both the main objective and the candidate flank destinations.
    let mobiles = super::super::view::ContactGrid::new(view.contacts().filter(|enemy| {
        !enemy.kind.building()
            && enemy.kind.fights()
            && !profiles.get(enemy.type_id).is_some_and(|p| p.airport_bound)
    }));
    let radius = tuning.guard_radius.clamp(0, i32::from(i16::MAX));
    let defenders_at = |cell| {
        let mut defenders = enemy_near(memory, profiles, cell, radius, false);
        for enemy in mobiles.within(cell, radius) {
            defenders.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
        }
        defenders
    };
    let mut front_enemy = defenders_at(state.target_cell);
    for enemy in mobiles.within(wave_center, 16) {
        if distance_sq(enemy.cell, state.target_cell) > radius.saturating_mul(radius) {
            front_enemy.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
        }
    }

    // Fast undeployed vehicles or mobile non-airport fliers (speed >= 6) not
    // already committed at the primary front, excluding slow siege artillery.
    let mut fast: Vec<&Own> = wave_units
        .iter()
        .copied()
        .filter(|unit| {
            !unit.deployed
                && !unit.deploy_transitioning
                && distance_sq(unit.cell, state.target_cell) > 14 * 14
        })
        .filter(|unit| {
            profiles.get(unit.type_id).is_some_and(|p| {
                !p.airport_bound
                    && !p.parasite
                    && !(p.siege_range >= 8 && p.speed < 6)
                    && matches!(unit.kind, Kind::Vehicle | Kind::Air)
                    && p.speed >= 6
            })
        })
        .collect();
    if fast.len() < FLANK_WING_MIN_UNITS {
        return Vec::new();
    }
    fast.sort_by_key(|unit| {
        (
            std::cmp::Reverse(profiles.get(unit.type_id).map_or(0, |p| p.speed)),
            unit.id,
        )
    });

    let limit = if tuning.next_gen {
        wave_units.len().div_ceil(4).max(5)
    } else {
        6
    };
    let max_budget = (wave_value * 28 / 100)
        .min(wave_value - i64::from(tuning.min_attack_value))
        .max(0);
    let min_budget = wave_value * 20 / 100;
    if max_budget < min_budget.max(1500) {
        return Vec::new();
    }

    // Find the best soft outer secondary target >= 18 cells from primary target.
    let mut best_target: Option<(i64, u64, (u16, u16), Vec<&Own>)> = None;
    for &(id, cell, type_id) in enemy_buildings {
        if !open_flank_sector(state, id, cell)
            || state.avoid.iter().any(|(a, _)| *a == id)
            || state.unreachable.contains(&id)
            || state
                .hunt_fails
                .iter()
                .any(|&(place, _)| distance_sq(place, cell) <= 20 * 20)
        {
            continue;
        }
        let Some(ty) = sim.interner().object_type(type_id, rules) else {
            continue;
        };
        let priority = if super::super::model::is_refinery(rules, ty) {
            300
        } else if ty.power > 0 {
            260
        } else if ty.construction_yard || ty.super_weapon.is_some() {
            280
        } else if ty.factory_type().is_some() {
            220
        } else if ty.is_base_defense || ty.wall {
            0
        } else {
            140
        };
        if priority == 0 {
            continue;
        }

        // Keep enough of the original wave to press the main attack.
        let mut chosen: Vec<&Own> = Vec::new();
        let mut chosen_value: i64 = 0;
        for &unit in &fast {
            if chosen.len() >= limit {
                break;
            }
            if !unit_reaches(sim, profiles, unit, cell, 5) {
                continue;
            }
            let unit_val = crate::sim::vera_commander::model::unit_value(
                profiles,
                unit.type_id,
                unit.hp,
                &unit.cargo,
            );
            if chosen_value + unit_val > max_budget {
                continue;
            }
            chosen_value += unit_val;
            chosen.push(unit);
            if !tuning.next_gen && chosen.len() >= 5 && chosen_value >= min_budget {
                break;
            }
        }
        if chosen.len() < FLANK_WING_MIN_UNITS || chosen_value < 1500 {
            continue;
        }
        let selected: BTreeSet<_> = chosen.iter().map(|u| u.id).collect();
        let remaining: Vec<&Own> = wave_units
            .iter()
            .copied()
            .filter(|u| !selected.contains(&u.id))
            .collect();
        let rem_force = force_of(&remaining, profiles);
        if remaining.len() < 5
            || rem_force.value < i64::from(tuning.min_attack_value)
            || (!front_enemy.is_empty()
                && ratio(&rem_force, &front_enemy, profiles) * i64::from(tuning.retreat_percent)
                    < 12_000)
        {
            continue;
        }
        let local_def = defenders_at(cell);
        if local_def.value * 120 > chosen_value * 100 {
            continue;
        }
        let score = priority * 1000 / (500 + local_def.value);
        if best_target
            .as_ref()
            .is_none_or(|(top, top_id, _, _)| score > *top || (score == *top && id < *top_id))
        {
            best_target = Some((score, id, cell, chosen));
        }
    }

    let Some((_, target_id, target_cell, chosen)) = best_target else {
        return Vec::new();
    };
    let Some(from) = centroid(&chosen) else {
        return Vec::new();
    };
    // Pick a wide lateral waypoint swinging away from the main front.
    let via = flank_lateral_via(
        sim,
        view,
        memory,
        profiles,
        tuning,
        &chosen,
        from,
        target_cell,
        state.target_cell,
    );

    let goal = via.unwrap_or(target_cell);
    let step = dangers
        .and_then(|grid| army_way(sim, profiles, grid, &chosen, from, goal))
        .and_then(|way| way.next_from(from, tuning.leash))
        .unwrap_or(goal);
    orders.attack_move(state, &chosen, step);
    let ids: Vec<u64> = chosen.iter().map(|u| u.id).collect();
    let assigned: BTreeSet<_> = ids.iter().copied().collect();
    state.wave.retain(|id| !assigned.contains(id));
    log.push(format!(
        "flank wing: {} fast units worth {} split to hit {} at {:?} (via {:?}) while main pushes {:?}",
        chosen.len(),
        force_of(&chosen, profiles).value,
        memory
            .objects
            .get(&target_id)
            .map_or("?", |o| sim.interner().resolve(o.type_id)),
        target_cell,
        via,
        state.target_cell
    ));
    state.hunt = Some(Hunt {
        units: ids.clone(),
        target: target_id,
        cell: target_cell,
        frame,
    });
    ids
}

/// Tests a wide bent flanking route for the main army when `Routes=yes` is
/// active (`MultiTactics=yes`), reviving main-army flanking variety.
#[allow(
    clippy::too_many_arguments,
    reason = "route evaluation inputs, kept explicit"
)]
pub(super) fn maybe_flank_way_with_fire(
    sim: &Simulation,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: &Dangers,
    fire: &[i64],
    hp: i64,
    reach: Option<Reach>,
    lean: u32,
    group: &[&Own],
    center: (u16, u16),
    target: (u16, u16),
    direct: Way,
) -> Way {
    if !tuning.multi_tactics || lean_pick(lean, 5, 3) == 0 {
        return direct;
    }
    let Some(bend) = flank(sim, memory, profiles, tuning, lean, group, center, target) else {
        return direct;
    };
    let direct_len = isqrt(distance_sq(center, target)).max(1);
    let bent_len = isqrt(distance_sq(center, bend)) + isqrt(distance_sq(bend, target));
    if bent_len * 100 > direct_len * 145 {
        return direct;
    }
    let max_loss = direct.lost.saturating_add(150);
    let Some(leg1) = army_way_with_fire(sim, dangers, fire, hp, reach, center, bend) else {
        return direct;
    };
    if leg1.lost > max_loss {
        return direct;
    }
    let Some(leg2) = army_way_with_fire(sim, dangers, fire, hp, reach, bend, target) else {
        return direct;
    };
    let combined_loss = leg1.lost.saturating_add(leg2.lost);
    if combined_loss <= max_loss {
        let mut turns = leg1.turns;
        if turns.last().copied() != Some(bend) {
            turns.push(bend);
        }
        for turn in leg2.turns {
            if turns.last().copied() != Some(turn) {
                turns.push(turn);
            }
        }
        let mut passes = leg1.passes;
        passes.extend(leg2.passes);
        passes.sort_unstable();
        passes.dedup();
        let mut path = leg1.path;
        for cell in leg2.path {
            if path.last().copied() != Some(cell) {
                path.push(cell);
            }
        }
        Way {
            turns,
            lost: combined_loss,
            passes,
            path,
        }
    } else {
        direct
    }
}

/// Deploys Siege Choppers (`IsSimpleDeployer=`, `DeployFire=`) into standoff
/// artillery mode over clear land when enemy buildings/defenses/vehicles are in
/// deployed range, and undeploys them on retreat or once targets clear.
pub(super) fn manage_siege_choppers(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    log: &mut Vec<String>,
) {
    if !tuning.multi_tactics
        || module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
        )
    {
        return;
    }
    let frame = view.frame;

    for unit in view.army() {
        if unit.docked {
            continue;
        }
        let Some(profile) = profiles.get(unit.type_id) else {
            continue;
        };
        if !profile.simple_deployer || profile.deployed_range <= 0 {
            continue;
        }
        if unit.deploy_transitioning {
            // Wait for landing/deploy or undeploy animation to finish; issuing
            // Attack or Move lifts the jumpjet and aborts the transition.
            orders.hold(unit.id);
            continue;
        }
        // Mobile gunships stay available to the flier group and its
        // flank wing. A loaded game may still have one in artillery mode.
        if profile.stays_mobile(tuning) {
            if unit.deployed {
                orders.toggle_simple_deploy(state, unit);
                orders.hold(unit.id);
            }
            continue;
        }
        let range = profile.deployed_range;
        let targets = || {
            view.seen.iter().filter(|enemy| {
                (!tuning.next_gen || orders.needs_fire(enemy))
                    && matches!(
                        enemy.kind,
                        Kind::Defense | Kind::Building | Kind::Vehicle | Kind::Harvester
                    )
                    && !profiles.get(enemy.type_id).is_some_and(|p| p.flies)
            })
        };
        let has_target_in_range =
            targets().any(|enemy| distance_sq(enemy.cell, unit.cell) <= range * range);
        let has_target_nearby =
            targets().any(|enemy| distance_sq(enemy.cell, unit.cell) <= (range + 2) * (range + 2));
        let enemy_underneath = view.seen.iter().any(|enemy| {
            enemy.kind.fights() && distance_sq(enemy.cell, unit.cell) <= 3 * 3
        });

        if unit.deployed {
            if state.mode == Mode::Retreat {
                orders.toggle_simple_deploy(state, unit);
                continue;
            }
            if has_target_nearby {
                if state
                    .orders
                    .get(&unit.id)
                    .is_some_and(|last| last.kind == SIEGE_IDLE)
                {
                    state.orders.remove(&unit.id);
                }
                // Focus nearest defense or building in artillery range before
                // holding the chopper so advance() does not move it away.
                if let Some(target) = targets()
                    .filter(|e| {
                        matches!(e.kind, Kind::Defense | Kind::Building)
                            && distance_sq(e.cell, unit.cell) <= range * range
                    })
                    .min_by_key(|e| (e.kind != Kind::Defense, distance_sq(e.cell, unit.cell), e.id))
                {
                    orders.attack(state, &[unit], target);
                    if tuning.next_gen {
                        record_siege_damage(sim, profiles, orders, unit, profile, target);
                    }
                }
                orders.hold(unit.id);
            } else {
                let since = match state.orders.get(&unit.id) {
                    Some(last) if last.kind == SIEGE_IDLE => last.frame,
                    _ => {
                        state.orders.insert(
                            unit.id,
                            LastOrder {
                                kind: SIEGE_IDLE,
                                target: unit.id,
                                frame,
                            },
                        );
                        frame
                    }
                };
                if frame.saturating_sub(since) >= SIEGE_IDLE_UNDEPLOY_FRAMES {
                    orders.toggle_simple_deploy(state, unit);
                } else {
                    orders.hold(unit.id);
                }
            }
        } else if state.mode != Mode::Retreat
            && has_target_in_range
            && !enemy_underneath
            && reach_at(sim, MovementZone::Normal, unit.cell).is_some()
            && sim
                .occupancy()
                .get(unit.cell.0, unit.cell.1)
                .is_none_or(|occ| {
                    occ.iter_layer(MovementLayer::Ground)
                        .all(|o| o.entity_id == unit.id)
                })
        {
            if orders.toggle_simple_deploy(state, unit) {
                log.push(format!(
                    "siege deploy: {} {} sets up artillery at {:?}",
                    sim.interner().resolve(unit.type_id),
                    unit.id,
                    unit.cell
                ));
            }
        }
    }
}

fn record_siege_damage(
    sim: &Simulation,
    profiles: &Profiles,
    orders: &mut Orders<'_>,
    unit: &Own,
    profile: &Profile,
    enemy: &Seen,
) {
    if let Some(target) = profiles.get(enemy.type_id) {
        let d = distance_sq(unit.cell, enemy.cell);
        let damage = objective::damage_in_reach(sim, unit, profile, enemy, target, d);
        orders.assign_damage(enemy, damage);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Siege {
    Firing,
    ClearingGarrison,
    // Even if the gun fires elsewhere, its escorts need to be free to
    // fight a nearby garrison that the gun cannot reach.
    Unscreened,
}

pub(super) fn can_fire_now(sim: &Simulation, rules: &RuleSet, gun: u64, target: u64) -> bool {
    use crate::sim::combat::{
        self, TargetKind,
        line_of_fire::{CellBuildings, LineOfFireInputs},
    };
    let Some(terrain) = sim.resolved_terrain() else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
    let target = TargetKind::Entity(target);
    let los = LineOfFireInputs {
        overlay_grid: sim.overlay_grid(),
        overlay_registry: Some(rules.overlay_registry()),
        alliances: Some(sim.house_alliances()),
        buildings: Some(CellBuildings::of(sim.occupancy(), sim.entities())),
    };
    combat::can_fire_at_target_in_query(
        sim.entities(),
        sim.terrain_objects(),
        los.overlay_grid,
        sim.session().binary_frame(),
        rules,
        sim.interner(),
        gun,
        &target,
        &cells,
        los.alliances,
        &los,
        Some(&target),
    )
}

/// Focus defenses and power plants at standoff range. An occupied post
/// can stop the whole local column, so use the selected weapon's actual
/// firing range before asking the escorts to wait.
#[allow(
    clippy::too_many_arguments,
    reason = "the current group, its observations and orders"
)]
pub(super) fn focus_siege_standoff(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
) -> BTreeMap<u64, Siege> {
    let mut assignments = BTreeMap::new();
    if !tuning.multi_tactics {
        return assignments;
    }
    for &unit in group {
        let Some(profile) = profiles.get(unit.type_id) else {
            continue;
        };
        if profile.siege_range < 8
            || unit.deploy_transitioning
            || (profile.flies && !unit.deployed)
            || (tuning.next_gen && (unit.docked || orders.held(unit.id)))
        {
            continue;
        }
        let reach = profile.siege_range.saturating_add(2).saturating_pow(2);
        let mut blocked = false;
        let target = view
            .seen
            .iter()
            .filter_map(|enemy| {
                let distance = distance_sq(enemy.cell, unit.cell);
                if distance > reach || (tuning.next_gen && !orders.needs_fire(enemy)) {
                    return None;
                }
                let their = profiles.get(enemy.type_id)?;
                let occupied = tuning.next_gen && their.occupy_fire && !enemy.cargo.is_empty();
                let defense = enemy.kind == Kind::Defense || occupied;
                if !defense && their.power <= 0 {
                    return None;
                }
                let effective = profile.rate_vs(their) > 0;
                let task = if occupied {
                    if !effective || !can_fire_now(sim, rules, unit.id, enemy.id) {
                        // Outside maximum range the battery is still approaching.
                        blocked |= distance <= profile.siege_range.saturating_pow(2);
                        return None;
                    }
                    Siege::ClearingGarrison
                } else if effective {
                    Siege::Firing
                } else {
                    return None;
                };
                Some(((!defense, distance, enemy.id), enemy, task))
            })
            .min_by_key(|&(key, _, _)| key);
        if let Some((_, target, task)) = target {
            orders.attack(state, &[unit], target);
            if tuning.next_gen {
                record_siege_damage(sim, profiles, orders, unit, profile, target);
            }
            orders.hold(unit.id);
            assignments.insert(unit.id, task);
        }
        if blocked {
            assignments.insert(unit.id, Siege::Unscreened);
        }
    }
    assignments
}

/// Sends up to 2 Floating Discs (`DrainWeapon=yes`) to drain enemy Power Plants
/// (blacking out enemy powered defenses during an attack) or Refineries when
/// local anti-air cover is safe.
///
/// Returns IDs committed to drain ops (excluded from `main`).
#[allow(
    clippy::too_many_arguments,
    reason = "commander tactical pass inputs, kept explicit"
)]
pub(super) fn manage_drain_fliers(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fliers: &[&Own],
    enemy_buildings: &[(u64, (u16, u16), InternedId)],
    raided: bool,
    log: &mut Vec<String>,
) -> Vec<u64> {
    if !tuning.multi_tactics || tuning.turtle || state.mode == Mode::Retreat || raided {
        return Vec::new();
    }
    let drainers: Vec<&Own> = fliers
        .iter()
        .copied()
        .filter(|unit| {
            profiles
                .get(unit.type_id)
                .is_some_and(|p| p.drains_buildings)
        })
        .collect();
    let min_drainers = if state.mode == Mode::Advance { 1 } else { 2 };
    if drainers.len() < min_drainers {
        return Vec::new();
    }

    let enemy_has_powered_defenses = enemy_buildings.iter().any(|&(_, _, type_id)| {
        profiles
            .get(type_id)
            .is_some_and(|p| p.kind == Kind::Defense && p.powered)
    });

    // Build AA index for safe drain checks (mirrors strikes::strike_air).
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

    let squad: Vec<&Own> = drainers.into_iter().take(2).collect();
    let squad_force = force_of(&squad, profiles);
    let mut best: Option<(i64, u64, (u16, u16), InternedId)> = None;
    for &(id, cell, type_id) in enemy_buildings {
        let Some(profile) = profiles.get(type_id) else {
            continue;
        };
        if !profile.drainable {
            continue;
        }
        let base_score = if profile.power > 0 {
            if state.mode == Mode::Advance || enemy_has_powered_defenses {
                400
            } else {
                220
            }
        } else if profile.refinery {
            280
        } else {
            continue;
        };
        let mut cover = Force::default();
        let (x, y) = cell;
        let (top, bottom) = (
            y.saturating_sub(DRAIN_COVER_RADIUS),
            y.saturating_add(DRAIN_COVER_RADIUS),
        );
        for column in x.saturating_sub(DRAIN_COVER_RADIUS)..=x.saturating_add(DRAIN_COVER_RADIUS) {
            for (&aa_cell, defenders) in anti_air_by_cell.range((column, top)..=(column, bottom)) {
                if distance_sq(aa_cell, cell) <= i32::from(DRAIN_COVER_RADIUS).pow(2) {
                    for &(other, p) in defenders {
                        cover.add(other.type_id, p, other.hp);
                    }
                }
            }
        }
        let anti_air = cover.anti_air_vs(&squad_force, profiles);
        let odds = ratio(&squad_force, &cover, profiles);
        if anti_air > 0 && odds * i64::from(tuning.air_percent) < 10_000 {
            continue;
        }
        let dist = i64::from(isqrt(distance_sq(cell, view.base_center)));
        let score = base_score * 100 / (40 + dist);
        if best.is_none_or(|(s, other_id, _, _)| score > s || (score == s && id < other_id)) {
            best = Some((score, id, cell, type_id));
        }
    }

    let Some((_, target_id, target_cell, target_type)) = best else {
        return Vec::new();
    };
    let contact = view.contact(target_id);
    for &disc in &squad {
        if let Some(contact) = contact
            && distance_sq(disc.cell, target_cell) <= 18 * 18
        {
            orders.attack(state, &[disc], contact);
        } else {
            let disc_force = force_of(&[disc], profiles);
            let step = dangers
                .and_then(|grid| {
                    let fire = grid.defense_fire_at(profiles, &disc_force);
                    route::find(sim, grid, &fire, disc_force.hp, None, disc.cell, target_cell, &[])
                })
                .and_then(|way| way.next_from(disc.cell, tuning.leash))
                .unwrap_or(target_cell);
            orders.move_to(state, &[disc], step);
        }
    }
    if view.frame % 600 < tuning.think_frames.max(1) as u32 {
        log.push(format!(
            "drain op: {} {} heading to drain {} at {:?}",
            squad.len(),
            sim.interner().resolve(squad[0].type_id),
            sim.interner().resolve(target_type),
            target_cell
        ));
    }
    squad.iter().map(|u| u.id).collect()
}

pub(super) fn patrol_range(sim: &Simulation, rules: &RuleSet, guard: &Seen) -> i32 {
    use crate::sim::combat::threat_range_leptons;
    let Some(unit) = sim.interner().object_type(guard.type_id, rules) else {
        return DETECTOR_AVOID_CELLS;
    };
    let reach = unit
        .weapon_list
        .iter()
        .flatten()
        .filter_map(|name| rules.weapon(name))
        .map(|w| w.range_leptons)
        .max()
        .unwrap_or(0);
    (threat_range_leptons(unit, 1, reach, Some(MissionType::AreaGuard)) / 256)
        .clamp(DETECTOR_AVOID_CELLS, 64)
}

/// Only plan a breach if all detectors on this approach can be removed.
/// A fixed sensor, an invulnerable guard or a crushing vehicle vetoes it.
fn patrol<'a>(
    sim: &Simulation, rules: &RuleSet, view: &'a View, profiles: &Profiles,
    spy: &Own, goal: (u16, u16),
) -> Option<Vec<&'a Seen>> {
    let distance = isqrt(distance_sq(spy.cell, goal));
    if distance > 512
        || (0..=distance).any(|step| {
            let (x, y) = toward(spy.cell, goal, step);
            view.enemies
                .iter()
                .any(|&owner| sim.fog().detects_disguise_for_house(owner, x, y))
        })
    {
        return None;
    }
    let mut blockers = Vec::new();
    for guard in view.contacts().filter(|e| profiles.get(e.type_id).is_some_and(|p|
        p.detect_disguise) && distance_to_way_sq(e.cell, spy.cell, goal)
            <= patrol_range(sim, rules, e).pow(2))
    {
        if guard.kind != Kind::Infantry || profiles.get(guard.type_id)?.flies
            || guard.invulnerable || guard.hp <= 0
            || distance_sq(guard.cell, spy.cell) <= patrol_range(sim, rules, guard).pow(2) {
            return None;
        }
        blockers.push(guard);
    }
    blockers.sort_by_key(|e| (distance_sq(e.cell, spy.cell), e.id));
    if view.contacts().any(|e| {
        profiles.get(e.type_id).is_some_and(|t| {
            t.crusher && !t.naval && !t.flies && distance_to_way_sq(e.cell, spy.cell, goal) <= 9
        })
    }) {
        return None;
    }
    (!blockers.is_empty()).then_some(blockers)
}

fn cover_jet(
    view: &View,
    profiles: &Profiles,
    orders: &Orders<'_>,
    dangers: &Dangers,
    state: &ArmyState,
    guard: &Seen,
    assigned: &BTreeMap<u64, u64>,
) -> Option<u64> {
    let victim = profiles.get(guard.type_id)?;
    view.army()
        .filter(|jet| {
            jet.ammo_full
                && !orders.held(jet.id)
                && !assigned.values().any(|&id| id == jet.id)
        })
        .filter_map(|jet| {
            let j = profiles.get(jet.type_id)?;
            let underway = state
                .orders
                .get(&jet.id)
                .is_some_and(|o| matches!(o.kind, ATTACK | STRIKE_ATTACK) && o.target == guard.id);
            if !j.airport_bound
                || jet.hp < j.hp
                || !jet.airborne && jet.mission == Some(MissionType::Enter)
                || (jet.airborne && !underway)
                || j.sortie_vs(victim) <= 0
                || j.direct_load[victim.armor] < guard.hp
                || view.own.iter().any(|o| {
                    o.id != jet.id
                        && distance_sq(guard.cell, o.cell) <= (j.splash.clamp(0, 64) + 2).pow(2)
                })
                || view.contacts().any(|e| {
                    profiles.get(e.type_id).is_some_and(|q| {
                        q.rate_vs(j) > 0
                            && distance_sq(guard.cell, e.cell)
                                <= (q.air_range.clamp(0, 512) + 1).pow(2)
                    })
                })
            {
                return None;
            }
            let fire = dangers.fire_at(profiles, j);
            for (start, end) in [(jet.cell, guard.cell), (guard.cell, jet.cell)] {
                if dangers.lost_along(
                    &fire,
                    i64::from(jet.hp.max(1)),
                    sorties::JET_TILE_FRAMES,
                    start,
                    end,
                )? != 0
                {
                    return None;
                }
            }
            Some((!underway, distance_sq(guard.cell, jet.cell), jet.id))
        })
        .min()
        .map(|(_, _, id)| id)
}

// A bridge is part of the approach. Keep it clear when an agent needs
// to wait for a ride, gunfire or a gap in a patrol. Do not interrupt
// an actual crossing to a safe bank.
fn clear_crossing(
    sim: &Simulation, view: &View, profiles: &Profiles, spy: &Own,
    detectors: &[((u16, u16), i32)], state: &mut ArmyState, orders: &mut Orders<'_>,
) -> bool {
    if !bridges::transit(sim, spy.cell) { return false; }
    let Some(reach) = reach_of(sim, profiles, spy) else { return false; };
    let vehicles: Vec<_> = view.contacts().filter_map(|e| {
        let p = profiles.get(e.type_id)?;
        (p.crusher && !p.naval && !p.flies).then_some(e.cell)
    }).collect();
    let safe = |at| {
        !bridges::transit(sim, at) && !orders.blocks_ground_cell(at, true)
            && reaches(sim, reach, at, 0)
            && detectors.iter().all(|&(d, r)| distance_sq(d, at) > r.pow(2)
                && distance_to_way_sq(d, spy.cell, at) >= distance_sq(d, spy.cell).min((r + 1).pow(2)))
            && vehicles.iter().all(|&c| distance_sq(c, at) > 9
                && distance_to_way_sq(c, spy.cell, at) >= distance_sq(c, spy.cell).min(9))
    };
    if spy.mission == Some(MissionType::Move)
        && let Some(o) = state.orders.get(&spy.id)
        && o.kind == MOVE && view.frame.saturating_sub(o.frame) < 180
        && safe(decode_cell_key(o.target))
    {
        orders.hold(spy.id);
        return true;
    }
    // Follow each span to its first bank. Never choose a distant cell
    // across open water just because a long land detour reaches it.
    let mut banks = Vec::new();
    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let mut at = spy.cell;
        for _ in 0..32 {
            let (Some(x), Some(y)) = (at.0.checked_add_signed(dx), at.1.checked_add_signed(dy)) else { break };
            at = (x, y);
            if bridges::transit(sim, at) { continue; }
            if safe(at) {
                banks.push((distance_sq(spy.cell, at), distance_sq(view.base_center, at), at));
            }
            break;
        }
    }
    let Some((_, _, at)) = banks.into_iter().min() else { return false; };
    orders.move_to_exact(state, spy, at);
    orders.hold(spy.id);
    true
}

fn wait_for_pickup(spy: &Own, state: &mut ArmyState, orders: &mut Orders<'_>) {
    if matches!(spy.mission, Some(MissionType::Capture | MissionType::Move))
        && state.orders.remove(&spy.id).is_some()
    {
        orders.push([Command::Stop { entity_id: spy.id }]);
    }
    orders.hold(spy.id);
}

// While the entrance is covered, stay within reach of the pickup pool.
// A detector closing on the spy takes precedence even inside that pool.
fn meet_ride(
    sim: &Simulation, v: &View, profiles: &Profiles, spy: &Own, post: (u16,u16),
    guards: &[((u16,u16),i32)], state: &mut ArmyState, orders: &mut Orders<'_>,
) {
    if clear_crossing(sim, v, profiles, spy, guards, state, orders) { return; }
    let safe = |at| {
        !bridges::transit(sim,at) && !orders.blocks_ground_cell(at,true)
            && guards.iter().all(|&(g,r)| {
                let now = distance_sq(spy.cell,g);
                distance_sq(at,g) > now.min((r+1).pow(2))
                    && distance_to_way_sq(g,spy.cell,at) >= now.min(r.pow(2))
            })
            && v.contacts().all(|e| !profiles.get(e.type_id).is_some_and(|p|
                p.crusher && !p.naval && !p.flies
                && distance_to_way_sq(e.cell,spy.cell,at) < distance_sq(e.cell,spy.cell).min(9)))
            && unit_reaches(sim,profiles,spy,at,0)
    };
    let threat = guards.iter().filter(|&&(g,r)| distance_sq(spy.cell,g)<=(r+1).pow(2))
        .min_by_key(|&&(g,_)| distance_sq(g,spy.cell));
    if distance_sq(spy.cell,post) <= 5*5 && threat.is_none() {
        wait_for_pickup(spy,state,orders);
        return;
    }
    if let Some(last) = state.orders.get(&spy.id).filter(|o| o.kind==MOVE)
        && spy.mission==Some(MissionType::Move)
        && let at = decode_cell_key(last.target)
        && distance_sq(at,post)<distance_sq(spy.cell,post) && safe(at)
    {
        orders.hold(spy.id);
        return;
    }
    let next = [20,12,7,4].into_iter().flat_map(|step| {
        let center=toward(spy.cell,post,step.min(isqrt(distance_sq(spy.cell,post))));
        [0,-4,4,-8,8].into_iter().map(move |side| sideways(center,spy.cell,post,side))
    }).filter(|&at| distance_sq(at,post)<distance_sq(spy.cell,post))
      .find(|&at| safe(at))
      .or_else(|| threat.and_then(|&(g,_)| {
          let away = toward(spy.cell,g,-7);
          [0,4,-4].into_iter().map(|side|sideways(away,spy.cell,g,side)).find(|&at|safe(at))
      }));
    if let Some(at) = next {
        orders.move_to_exact(state,spy,at);
        orders.hold(spy.id);
    } else {
        wait_for_pickup(spy,state,orders);
    }
}

/// Advance only along a clear leg, leaving a margin for a moving patrol.
/// Keep a safe destination while the same approach is covered.
fn stage_spy(sim: &Simulation, v: &View, p: &Profiles, spy: &Own, door: (u16, u16),
    detectors: &[((u16, u16), i32)], state: &mut ArmyState, orders: &mut Orders<'_>) {
    let safe = |cell| {
        !bridges::transit(sim, cell) && !orders.blocks_ground_cell(cell, true)
            && detectors.iter().all(|&(d, r)| distance_to_way_sq(d, spy.cell, cell) > r.pow(2))
            && !v.contacts().any(|e| p.get(e.type_id).is_some_and(|t|
                t.crusher && !t.naval && !t.flies && distance_to_way_sq(e.cell, spy.cell, cell) <= 9))
            && unit_reaches(sim, p, spy, cell, 0)
    };
    if let Some(last) = state.orders.get(&spy.id).filter(|o| o.kind == MOVE)
        && (spy.mission == Some(MissionType::Move) || v.frame.saturating_sub(last.frame) < 90)
        && let at = decode_cell_key(last.target)
        && distance_sq(at, door) < distance_sq(spy.cell, door) && safe(at)
    {
        return;
    }
    let distance = isqrt(distance_sq(spy.cell, door));
    // Advance by at most one short, rechecked leg at a time.
    let leg = (4..=distance.min(24)).rev().step_by(2).map(|n| toward(spy.cell, door, n))
        .find(|&at| detectors.iter().all(|&(d,r)| distance_sq(at,d) > (r+2).pow(2)) && safe(at));
    if let Some(at) = leg {
        orders.move_to_exact(state, spy, at);
    } else if !clear_crossing(sim, v, p, spy, detectors, state, orders)
        && matches!(spy.mission, Some(MissionType::Capture | MissionType::Move))
        && state.orders.remove(&spy.id).is_some()
    {
        orders.push([Command::Stop { entity_id: spy.id }]);
    }
}

/// Leads owned Allied Spies (`Agent=`, `Infiltrate=`, `CanDisguise=`):
/// 1. Copy enemy infantry and update the disguise for the guns along the route.
/// 2. Route around visible disguise detectors (`DetectDisguise=`: dogs/sensors).
/// 3. Infiltrate highest-value reachable `Spyable=` enemy building.
#[allow(
    clippy::too_many_arguments,
    reason = "commander tactical pass inputs, kept explicit"
)]
pub(super) fn manage_spies(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    enemy_buildings: &[(u64, (u16, u16), InternedId)],
    log: &mut Vec<String>,
) {
    if !tuning.multi_tactics
        || tuning.turtle
        || module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
        )
    {
        return;
    }
    let mut spies: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| {
            !unit.in_team
                && !unit.docked
                && !orders.held(unit.id)
                && profiles.get(unit.type_id).is_some_and(|p| p.spy)
        })
        .collect();
    let frame = view.frame;
    // Rides have already consumed the previous choices. Rebuild the
    // remaining goals in unit order, without stale reservations.
    let previous = std::mem::take(&mut state.spy_goals);
    if tuning.next_gen {
        insertion::remember_walks(sim, rules, view, profiles, state, &previous);
    }
    if spies.is_empty() {
        return;
    }
    let detectors: Vec<_> = view
        .seen
        .iter()
        .chain(view.formation_members().filter(|_| tuning.next_gen))
        .filter(|enemy| {
            profiles
                .get(enemy.type_id)
                .is_some_and(|p| p.detect_disguise)
        })
        .map(|enemy| (enemy.cell, if tuning.next_gen {patrol_range(sim,rules,enemy)} else {DETECTOR_TARGET_CELLS}))
        .collect();
    let enemy_has_powered_defenses = enemy_buildings.iter().any(|&(_, _, type_id)| {
        profiles
            .get(type_id)
            .is_some_and(|p| p.kind == Kind::Defense && p.powered)
    });

    let mut claims = rewards::Claims::default();
    if tuning.next_gen {
        for trip in state.insertions.iter().filter(|r| r.spy && r.target != 0) {
            if let Some(e) = view.contact(trip.target)
                && let Some(ty) = sim.interner().object_type(e.type_id, rules)
                && let Some((kind, _)) = rewards::offer(sim, rules, view.owner, e.owner, ty, 0)
            {
                claims.reserve(e.id, kind);
            }
        }
        // A new recruit should not take the objective of a spy already at the door.
        spies.sort_by_key(|u| {
            let old = previous.get(&u.id).and_then(|&id| view.contact(id));
            // Distance to different goals can reverse the order every
            // think. Only a spy already entering gets to go first.
            let finishing = u.mission == Some(MissionType::Capture)
                && old.is_some_and(|b| distance_sq(b.cell, u.cell) <= 8 * 8);
            (!finishing, old.is_none(), u.id)
        });
    }
    let mut routes = None;
    for spy in spies {
        let mut detectors = detectors.clone();
        if tuning.next_gen && !spy.invulnerable && let Some(body) = profiles.get(spy.type_id) {
            detectors.extend(view.contacts().filter_map(|e| {
                let r = insertion::capture_radius(profiles, e, body);
                (r > 0).then_some((e.cell, r + 1))
            }));
        }
        state.spy_goals.remove(&spy.id);
        // Step 1: Must wear an enemy uniform before walking into enemy turrets.
        if !spy.disguised_as_enemy {
            let model = if tuning.next_gen {
                uniform::change(sim, rules, view, profiles, spy, spy.cell, None)
            } else {
                view.seen.iter().filter(|enemy| enemy.kind == Kind::Infantry
                    && !profiles.get(enemy.type_id).is_some_and(|p| p.detect_disguise || p.spy))
                    .min_by_key(|enemy| (distance_sq(enemy.cell, spy.cell), enemy.id))
            };
            if let Some(enemy_inf) = model {
                orders.attack(state, &[spy], enemy_inf);
                log.push(format!(
                    "spy {}: disguising as {} ({})",
                    spy.id,
                    sim.interner().resolve(enemy_inf.type_id),
                    enemy_inf.id
                ));
            } else if distance_sq(spy.cell, state.rally) > 6 * 6 {
                orders.move_to(state, &[spy], state.rally);
            }
            continue;
        }

        // Step 2: Pick best reachable, unguarded spyable enemy building.
        let mut best: Option<(i64, u64, (u16, u16), InternedId)> = None;
        let mut guarded = None;
        let mut stage = None;
        let mut offers = BTreeMap::new();
        let mut entrances = BTreeMap::new();
        let old = previous.get(&spy.id).copied();
        for &(id, cell, type_id) in enemy_buildings {
            let Some(profile) = profiles.get(type_id) else {
                continue;
            };
            if tuning.next_gen
                && (state.insertions.iter().any(|ride| !ride.spy && ride.target == id)
                    || view.contact(id).is_some_and(|e| e.invulnerable || e.hp <= 0))
            {
                continue;
            }
            if !profile.spyable || (!unit_reaches(sim, profiles, spy, cell, 4)
                && !(tuning.next_gen
                    && insertion::can_fly(sim, rules, view, profiles, state, spy, id)))
            {
                continue;
            }
            let blocked = detectors.iter().any(|&(dog, target_clearance)| {
                distance_sq(dog,cell) <= target_clearance * target_clearance
            });
            if tuning.next_gen && view.enemies.iter().any(|&owner|
                sim.fog().detects_disguise_for_house(owner, cell.0, cell.1)) {continue;}
            if blocked && (!tuning.next_gen
                || state.mode == Mode::Retreat
                || !unit_reaches(sim,profiles,spy,cell,4))
            {
                continue;
            }
            let Some(ty) = sim.interner().object_type(type_id, rules) else {
                continue;
            };
            if tuning.next_gen {
                let victim = view.contact(id).map(|e|e.owner)
                    .or_else(||memory.objects.get(&id).map(|e|e.owner));
                let Some(victim) = victim else { continue };
                if !view.enemies.contains(&victim) { continue; }
                let distance = isqrt(distance_sq(cell, spy.cell));
                let Some((kind, value)) = rewards::offer(sim, rules, view.owner, victim, ty, distance)
                    else { continue };
                let finishing = old == Some(id) && distance <= 8
                    && spy.mission == Some(MissionType::Capture);
                let contested = blocked || insertion::retry_by_car(view, state, id) || detectors.iter().any(|&(d,r)|
                    distance_to_way_sq(d, spy.cell, cell) <= r.pow(2));
                let Some(score) = claims.bid(kind, id, value, contested, finishing) else { continue };
                offers.insert(id, kind);
                if blocked && !insertion::clear_dash(sim, view, profiles, spy.type_id, spy.cell, cell) {
                    let entry = (!insertion::retry_by_car(view, state, id)).then(|| {
                        insertion::foot_entry(
                            sim, view, profiles, spy, view.contact(id)?, &detectors,
                            |at| bridges::transit(sim, at) || orders.blocks_ground_cell(at, true),
                        )
                    }).flatten();
                    if entry.is_some() || insertion::can_drive(sim, rules, view, profiles, state, spy, id) {
                        if let Some(at) = entry { entrances.insert(id, at); }
                        if best.is_none_or(|(s, other, _, _)| rewards::prefer(score, id, s, other, old)) {
                            best = Some((score, id, entry.unwrap_or(cell), type_id));
                        }
                        continue;
                    }
                    if kind != rewards::Reward::Cash
                        && stage.is_none_or(|(s, other, _)| rewards::prefer(score, id, s, other, old))
                    {
                        stage = Some((score, id, cell));
                    }
                    if let Some(guards) = patrol(sim,rules,view,profiles,spy,cell)
                        && guarded.as_ref().is_none_or(|(last,_,other)| rewards::prefer(score,id,*last,*other,old))
                    {
                        guarded = Some((score,guards,id));
                    }
                    continue;
                }
                if best.is_none_or(|(s,other,_,_)| rewards::prefer(score, id, s, other, previous.get(&spy.id).copied())) {
                    best=Some((score,id,cell,type_id));
                }
                continue;
            }
            if blocked {continue;}
            let priority = if profile.power > 0
                && (state.mode == Mode::Advance || enemy_has_powered_defenses)
            {
                500
            } else if rules
                .build_tech_types
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&ty.id))
            {
                440
            } else if rules
                .build_weapons_types
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&ty.id))
            {
                400
            } else if profile.refinery {
                360
            } else if ty.factory_type().is_some() {
                320
            } else if profile.power > 0 {
                280
            } else {
                180
            };
            let dist = i64::from(isqrt(distance_sq(cell, spy.cell)));
            let score = priority * 100 / (30 + dist);
            if best.is_none_or(|(s, other_id, _, _)| score > s || (score == s && id < other_id)) {
                best = Some((score, id, cell, type_id));
            }
        }
        let mut reserve = |s: &mut ArmyState, orders: &mut Orders<'_>, target: u64| {
            s.spy_goals.insert(spy.id, target);
            if let Some(&kind) = offers.get(&target) {
                claims.reserve(target, kind);
            }
            // A fresh disguise uses a normal attack order. Reserve the
            // infiltration and resume it next think. Never stop a final dash.
            if let Some(goal) = view.contact(target)
                && distance_sq(spy.cell, goal.cell) > 3 * 3
            {
                let next = s.orders.get(&spy.id)
                    .filter(|o| old == Some(target) && o.kind == MOVE
                        && spy.mission == Some(MissionType::Move)
                        && frame.saturating_sub(o.frame) < 180)
                    .map_or(goal.cell, |o| decode_cell_key(o.target));
                if let Some(model) = uniform::change(sim, rules, view, profiles, spy, next, Some(goal)) {
                    orders.attack(s, &[spy], model);
                    orders.hold(spy.id);
                    return true;
                }
            }
            false
        };
        let leave_span = |s: &mut ArmyState, o: &mut Orders<'_>| {
            tuning.next_gen && clear_crossing(sim, view, profiles, spy, &detectors, s, o)
        };
        // Finish meeting an available car before reconsidering an
        // approach on foot. A moving detector or an overflying jet can
        // otherwise reverse this spy's order on every survey.
        if tuning.next_gen && let Some(site) = old
            && offers.get(&site).is_some_and(|kind| *kind != rewards::Reward::Cash)
            && let Some(goal) = view.contact(site)
            && distance_sq(spy.cell, goal.cell) > 8*8
            && (insertion::retry_by_car(view,state,site)
                || detectors.iter().any(|&(at,r)| distance_to_way_sq(at,spy.cell,goal.cell) <= r*r))
            && let Some(post) = insertion::pickup_post(sim,rules,view,profiles,state,spy)
            && insertion::can_drive(sim,rules,view,profiles,state,spy,site)
        {
            if !reserve(state,orders,site) {
                meet_ride(sim,view,profiles,spy,post,&detectors,state,orders);
            }
            continue;
        }
        // A loaded gunner vehicle already covering the entrance can
        // clear a detector even when the air route is unsafe. Wait for
        // confirmed clearance before asking the passenger to enter.
        if let Some((score, guards, site)) = &guarded
            && let [guard] = guards.as_slice()
            && best.is_none_or(|(open, _, _, _)| *score > open)
            && let Some(victim) = profiles.get(guard.type_id)
            && let Some(car) = view.army().filter(|u| {
                !orders.held(u.id) && !u.in_team && !u.docked
                    && u.cargo.first().is_some_and(|&rider| {
                        profiles.combat_gunner(u.type_id, rider) && profiles.part(Part::Gunner(u.type_id, rider)).is_some_and(|gun| {
                            gun.rate_vs(victim).saturating_mul(60) >= i64::from(guard.hp.max(1)) * 1000
                        })
                    })
                    && can_fire_now(sim, rules, u.id, guard.id)
            }).min_by_key(|u| (distance_sq(u.cell, guard.cell), u.id))
        {
            if reserve(state, orders, *site) { continue; }
            orders.attack(state, &[car], guard);
            orders.hold(car.id);
            if leave_span(state, orders) { continue; }
            if matches!(spy.mission, Some(MissionType::Move | MissionType::Capture)) {
                orders.push([Command::Stop { entity_id: spy.id }]);
                state.orders.remove(&spy.id);
            }
            orders.hold(spy.id);
            continue;
        }
        // Do not give up a clear walk for a speculative sortie. Stop short
        // of detection, then wait for the actual opening. The next think
        // checks the reward, the route and any replacement patrol again.
        if let Some((score, guards, site)) = guarded
            && best.is_none_or(|(open,_,_,_)|score > open)
            && tuning.air_routes && tuning.routes
            && !(distance_sq(spy.cell, view.base_center) <= 18 * 18
                && insertion::car_on_order(sim, rules, view, profiles, spy))
            && (!tuning.air_lessons || strikes::air_marks(state,view.frame).next().is_none())
            && let Some(guard) = guards.first()
            && let Some(flight) = guards.iter().try_fold(orders.spy_cover.clone(), |mut flight, g| {
                if !flight.contains_key(&g.id) {
                    let pilot = cover_jet(view, profiles, orders,
                        routes.get_or_insert_with(|| Dangers::new(view,memory,profiles,&state.repulses)),
                        state, g, &flight)?;
                    flight.insert(g.id, pilot);
                }
                Some(flight)
            })
        {
            let distance = isqrt(distance_sq(guard.cell, spy.cell));
            let scan=patrol_range(sim,rules,guard);
            if distance > scan + 4 {
                let stage = toward(spy.cell, guard.cell, distance - scan - 3);
                if !bridges::transit(sim, stage) && !orders.blocks_ground_cell(stage, true)
                    && unit_reaches(sim, profiles, spy, stage, 0)
                    && !view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|t|
                        t.crusher && !t.naval && !t.flies && distance_to_way_sq(e.cell, spy.cell, stage) <= 9))
                    && detectors.iter().all(|&(d,r)|
                        distance_to_way_sq(d, spy.cell, stage) > r.pow(2))
                {
                    // Reserve the flight only once the spy is close.
                    if distance <= scan + 12 {
                        for (target, &pilot) in &flight {
                            if !orders.spy_cover.contains_key(target) { orders.hold(pilot); }
                        }
                    }
                    if reserve(state, orders, site) { continue; }
                    orders.move_to_exact(state, spy, stage);
                    continue;
                }
            } else {
                if reserve(state, orders, site) { continue; }
                orders.spy_cover = flight;
                if leave_span(state, orders) { continue; }
                if matches!(spy.mission, Some(MissionType::Move | MissionType::Capture)) {
                    orders.push([Command::Stop { entity_id: spy.id }]);
                    state.orders.remove(&spy.id);
                }
                orders.hold(spy.id);
                continue;
            }
        }
        // Stay just outside a guarded base while a lift or supporting
        // fire becomes available. Do not abandon a clear upgrade for a wait.
        if let Some((_, site, door)) = stage
            && best.is_none_or(|(_, id, _, _)| offers.get(&id) == Some(&rewards::Reward::Cash))
        {
            if reserve(state, orders, site) { continue; }
            if let Some(post) = insertion::pickup_post(sim, rules, view, profiles, state, spy) {
                meet_ride(sim,view,profiles,spy,post,&detectors,state,orders);
            } else if insertion::retry_by_car(view, state, site)
                || state.spy_goals.iter().any(|(&other, &goal)|
                    other != spy.id && goal == site && view.unit(other).is_some())
            {
                // A second spy can board another vehicle, but following
                // a failed walk into the same patrol wastes the reserve.
                meet_ride(sim, view, profiles, spy, view.base_center, &detectors, state, orders);
            } else {
                stage_spy(sim, view, profiles, spy, door, &detectors, state, orders);
            }
            continue;
        }
        let Some((_, target_id, target_cell, target_type)) = best else {
            if leave_span(state, orders) { continue; }
            if distance_sq(spy.cell, state.rally) > 6 * 6 {
                orders.move_to(state, &[spy], state.rally);
            }
            continue;
        };

        if tuning.next_gen {
            // Let a single replacement meet its ride before it walks
            // out of pickup range. Never interrupt a dash at the door.
            let wait = insertion::retry_by_car(view, state, target_id)
                && distance_sq(spy.cell, view.base_center) <= 18 * 18
                && distance_sq(spy.cell, target_cell) > 8 * 8
                && !state.insertions.iter().any(|r| r.spy && r.target == target_id)
                && !state.spy_goals.iter().any(|(&id, &site)| {
                    site == target_id && view.unit(id).is_some()
                })
                && insertion::car_on_order(sim, rules, view, profiles, spy);
            if reserve(state, orders, target_id) { continue; }
            if wait {
                if !leave_span(state, orders) { wait_for_pickup(spy, state, orders); }
                continue;
            }
            if detectors.iter().any(|&(dog, r)| distance_sq(dog, target_cell) <= r * r) {
                if insertion::clear_dash(sim, view, profiles, spy.type_id, spy.cell, target_cell) {
                    orders.capture(state, spy, target_id);
                } else if let Some(post) = insertion::pickup_post(sim, rules, view, profiles, state, spy) {
                    meet_ride(sim,view,profiles,spy,post,&detectors,state,orders);
                } else if !leave_span(state, orders)
                    && matches!(spy.mission, Some(MissionType::Move | MissionType::Capture)) {
                    orders.push([Command::Stop { entity_id: spy.id }]);
                    state.orders.remove(&spy.id);
                }
                continue;
            }
            if !unit_reaches(sim, profiles, spy, target_cell, 4) {
                continue;
            }
        }

        // Step 3: Route around visible detectors (dogs / psychic sensors) en route.
        if !tuning.next_gen && let Some(&(dog,_)) = detectors.iter().find(|&&(dog,_)| {
            distance_sq(dog, spy.cell) <= DETECTOR_AVOID_CELLS * DETECTOR_AVOID_CELLS
                || distance_to_way_sq(dog, spy.cell, target_cell)
                    <= DETECTOR_AVOID_CELLS * DETECTOR_AVOID_CELLS
        }) {
            let dodge = sideways(spy.cell, dog, target_cell, 10);
            let safe = reach_of(sim, profiles, spy)
                .and_then(|r| reach_cell(sim, r, dodge, 4))
                .unwrap_or(state.rally);
            orders.move_to(state, &[spy], safe);
            continue;
        }

        if tuning.next_gen {
            let vehicles:Vec<_>=view.contacts().filter(|e|profiles.get(e.type_id)
                .is_some_and(|p|p.crusher && !p.naval && !p.flies))
                .map(|e|e.cell).collect();
            // Reissuing Capture after a single sidestep sends the
            // pathfinder back through the same gap. Finish a safe detour.
            if old == Some(target_id) && spy.mission == Some(MissionType::Move)
                && let Some(last) = state.orders.get(&spy.id).filter(|o| o.kind == MOVE)
                && frame.saturating_sub(last.frame) < 180
                && let at = decode_cell_key(last.target)
                && distance_sq(at, spy.cell) > 1 && !bridges::transit(sim, at)
                && vehicles.iter().all(|&c| distance_to_way_sq(c, spy.cell, at) >= distance_sq(c, spy.cell).min(9))
                && detectors.iter().all(|&(d,r)| distance_to_way_sq(d, spy.cell, at) > r.pow(2))
            {
                continue;
            }
            if let Some(cell)=bypass_traffic(spy.cell,target_cell,&vehicles,&detectors,
                |cell| !bridges::transit(sim, cell) && !orders.blocks_ground_cell(cell, true)
                    && unit_reaches(sim,profiles,spy,cell,0)){
                if cell==spy.cell {
                    if leave_span(state, orders) { continue; }
                    if matches!(spy.mission,Some(MissionType::Move|MissionType::Capture)) {
                        orders.push([Command::Stop{entity_id:spy.id}]);
                        state.orders.remove(&spy.id);
                    }
                } else {
                    orders.move_to_exact(state,spy,cell);
                }
                continue;
            }
        }
        if let Some(&entry) = entrances.get(&target_id)
            && distance_sq(spy.cell, entry) > 1
        {
            orders.move_to_exact(state, spy, entry);
            continue;
        }
        orders.capture(state, spy, target_id);
        if frame % 600 < tuning.think_frames.max(1) as u32 {
            let _ = memory;
            log.push(format!(
                "spy {}: infiltrating {} at {:?}",
                spy.id,
                sim.interner().resolve(target_type),
                target_cell
            ));
        }
    }
}

/// Orders `C4=yes` commandos (Tanya, Navy SEAL) to plant C4 on adjacent
/// high-value `CanC4=yes` enemy buildings during an attack or flank.
pub(super) fn manage_c4(
    sim: &Simulation,
    _rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&Own],
    log: &mut Vec<String>,
) {
    if !tuning.multi_tactics
        || tuning.turtle
        || state.mode != Mode::Advance
        || module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
        )
    {
        return;
    }
    for &unit in units {
        if unit.docked {
            continue;
        }
        let Some(profile) = profiles.get(unit.type_id) else {
            continue;
        };
        if !profile.c4 {
            continue;
        }
        let immediate_threat = view.seen.iter().any(|enemy| {
            enemy.kind.fights()
                && distance_sq(enemy.cell, unit.cell) <= 4 * 4
                && profiles
                    .get(enemy.type_id)
                    .is_some_and(|their| their.rate_vs(profile) > 0)
        });
        if immediate_threat {
            continue;
        }
        if let Some(target) = c4_target(sim, view, profiles, unit)
            && orders.plant_c4(state, unit, target.id)
        {
            log.push(format!(
                "c4 op: {} {} plants charge on {} at {:?}",
                sim.interner().resolve(unit.type_id),
                unit.id,
                sim.interner().resolve(target.type_id),
                target.cell
            ));
        }
    }
}

/// The building in reach that the C4 commando `unit` plants its charge on
/// ([`manage_c4`]): the worthiest for its distance.
pub(super) fn c4_target<'a>(
    sim: &Simulation,
    view: &'a View,
    profiles: &Profiles,
    unit: &Own,
) -> Option<&'a Seen> {
    view.seen
        .iter()
        .filter(|enemy| {
            enemy.kind.building()
                && distance_sq(enemy.cell, unit.cell) <= 9 * 9
                && profiles.get(enemy.type_id).is_some_and(|p| p.can_c4)
                && unit_reaches(sim, profiles, unit, enemy.cell, 4)
        })
        .max_by_key(|enemy| {
            (
                building_worth(profiles, enemy.type_id) * 100
                    / (10 + i64::from(isqrt(distance_sq(enemy.cell, unit.cell)))),
                std::cmp::Reverse(enemy.id),
            )
        })
}

/// Checks whether a candidate 3x3 cell box contains any own or allied infantry
/// or organic non-building unit that Iron Curtain or Chronosphere would kill.
pub(super) fn friendly_infantry_in_3x3(
    view: &View,
    profiles: &Profiles,
    center: (u16, u16),
) -> bool {
    let cx = i32::from(center.0);
    let cy = i32::from(center.1);
    let own_hit = view.own.iter().any(|unit| {
        (unit.category.is_infantry()
            || matches!(unit.kind, Kind::Infantry | Kind::Engineer)
            || (!unit.kind.building()
                && profiles.get(unit.type_id).is_some_and(|p| p.organic)))
            && (i32::from(unit.cell.0) - cx).abs() <= 1
            && (i32::from(unit.cell.1) - cy).abs() <= 1
    });
    if own_hit {
        return true;
    }
    view.allies.iter().any(|ally| {
        (ally.category.is_infantry()
            || (!ally.category.is_structure()
                && profiles.get(ally.type_id).is_some_and(|p| p.organic)))
            && (i32::from(ally.cell.0) - cx).abs() <= 1
            && (i32::from(ally.cell.1) - cy).abs() <= 1
    })
}

// Recheck the next leg each think. A disguised spy is still crushable.
fn bypass_traffic(from:(u16,u16),goal:(u16,u16),cars:&[(u16,u16)],dogs:&[((u16,u16),i32)],reachable:impl Fn((u16,u16))->bool)->Option<(u16,u16)>{
    let next=toward(from,goal,14);
    if !dogs.iter().any(|&(d,r)|distance_to_way_sq(d,from,next)<=r.pow(2)) && !cars.iter().any(|&c|distance_to_way_sq(c,from,next)<=9 && distance_sq(c,goal)<distance_sq(from,goal)+10){
        return None;
    }
    let mut best=None;
    for advance in [8,4,0,-3] {
        for offset in [-5,5,-8,8] {
            let cell=sideways(toward(from,goal,advance),from,goal,offset);
            if cars.iter().any(|&c|distance_sq(c,cell)<=9 || distance_to_way_sq(c,from,cell)<distance_sq(c,from).min(9))
                || dogs.iter().any(|&(d,r)|distance_to_way_sq(d,from,cell)<distance_sq(d,from).min((r+1).pow(2)) || distance_sq(d,cell)<=r.pow(2))
                || !reachable(cell){continue;}
            let key=(distance_sq(cell,goal),cell);
            if best.is_none_or(|prior|key<prior){best=Some(key);}
        }
    }
    Some(best.map_or(from,|(_,c)|c))
}

#[cfg(all(test,tests_sim_commander))]
#[test]
fn spy_skirts_traffic_without_approaching_a_dog(){
    let from=(10,20);
    let goal=(42,20);
    let cars=[(17,20)];
    let side=bypass_traffic(from,goal,&cars,&[((17,12),9)],|_|true).unwrap();
    assert!(side.1>20);
    assert!(distance_to_way_sq(cars[0],from,side)>=9);
    assert_eq!(bypass_traffic(from,goal,&[],&[],|_|true),None);
    assert_eq!(bypass_traffic(from,goal,&cars,&[],|_|false),Some(from));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_waiting_agent_leaves_the_span_without_cancelling_a_safe_crossing() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=COURIER\n\
         [COURIER]\nStrength=80\nSpeed=5\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let grid = sim.overlay_grid_mut_for_test()
        .get_or_insert_with(|| crate::sim::overlay_grid::OverlayGrid::new(64, 64));
    for y in 26..=34 {
        for x in 28..=32 {
            grid.cell_mut_for_test(x, y).overlay_id = Some(75);
        }
    }
    let mut spy = engineer_at(7, (30, 30));
    spy.type_id = sim.interner().get("COURIER").unwrap();
    let v = huts_view(600, vec![spy.clone()], vec![]);
    let mut state = ArmyState::default();
    let mut orders = Orders::new(v.owner, 1, v.frame);
    assert!(clear_crossing(&sim, &v, &profiles, &spy, &[((26,30), 2)], &mut state, &mut orders));
    assert_eq!(decode_cell_key(state.orders[&7].target), (33, 30));
    spy.mission = Some(MissionType::Move);
    let mut later = Orders::new(v.owner, 2, v.frame + 30);
    assert!(clear_crossing(&sim, &v, &profiles, &spy, &[], &mut state, &mut later));
    assert!(later.groups().is_empty());
    spy.cell = (33, 30);
    assert!(!clear_crossing(&sim, &v, &profiles, &spy, &[], &mut state, &mut later));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_stranded_spy_moves_back_to_a_pickup_outside_the_patrol() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 8, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let id = sim.spawn_object("SPY", "Americans", 40, 20, 0, rules).unwrap();
    let p = Profiles::new(sim.interner(), rules);
    let spy = Own {
        type_id: sim.interner().get("SPY").unwrap(), kind: Kind::Infantry,
        ..engineer_at(id, (40, 20))
    };
    let mut v = huts_view(3000, vec![spy.clone()], vec![]);
    v.owner = sim.interner().get("Americans").unwrap();
    v.map_size = (64, 64);
    let mut orders = Orders::new(v.owner, 1, v.frame);
    let mut state = ArmyState::default();
    let post = (10, 20);
    meet_ride(&sim, &v, &p, &spy, post, &[((45, 20), 6)], &mut state, &mut orders);
    let last = &state.orders[&id];
    assert_eq!(last.kind, MOVE);
    assert!(distance_sq(decode_cell_key(last.target), post) < distance_sq(spy.cell, post));
    // Ten cells is outside boarding distance. Close the gap even
    // when the detector no longer forces a retreat.
    let mut next = Orders::new(v.owner, 2, v.frame+30);
    let mut pickup = ArmyState::default();
    meet_ride(&sim,&v,&p,&spy,(30,20),&[],&mut pickup,&mut next);
    assert_eq!(pickup.orders[&id].kind,MOVE);
    let mut close = ArmyState::default();
    let mut final_leg = Orders::new(v.owner,3,v.frame+60);
    meet_ride(&sim,&v,&p,&spy,(36,20),&[],&mut close,&mut final_leg);
    assert!(final_leg.held(id) && !close.orders.contains_key(&id));
    assert!(orders.held(id));
}
