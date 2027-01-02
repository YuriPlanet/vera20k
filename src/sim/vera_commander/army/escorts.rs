//! Keep the screen close to mobile batteries, including during approach.
use super::*;

pub(in super::super) fn battery(p: &Profile) -> bool {
    !p.flies
        && p.hits_land
        && !p.only_submerged
        && matches!(p.kind, Kind::Vehicle | Kind::Naval)
        && p.ground_range
            >= if p.naval {
                crate::sim::ai_tower_caps::SIEGE_RANGE
            } else {
                8
            }
        && p.rate_vs_buildings() > 0
}

#[allow(
    clippy::too_many_arguments,
    reason = "the advancing group, its siege assignments and destination"
)]
pub(super) fn advance(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    firing: &BTreeMap<u64, tactics::Siege>,
    goal: (u16, u16),
) {
    use tactics::Siege;
    // Guns engaging fixed defenses have first pick of nearby escorts.
    // The other batteries still need a screen that travels with them.
    let mut guns = Vec::new();
    for &u in group {
        if !matches!(u.kind, Kind::Vehicle | Kind::Naval) || u.docked || u.deploy_transitioning {
            continue;
        }
        let Some(p) = fighting_profile(profiles, u) else {
            continue;
        };
        let (moving, pinned) = match firing.get(&u.id) {
            Some(Siege::Unscreened) => continue,
            Some(Siege::Screen(_)) => (false, true),
            Some(Siege::Approach) => (true, false),
            Some(Siege::Bombarding) => (false, true),
            Some(Siege::Firing) => (false, false),
            None if orders.held(u.id) || u.deployed || p.speed <= 0 || !battery(p) => continue,
            None => (true, false),
        };
        guns.push((u, p, moving, pinned));
    }
    if guns.is_empty() {
        return;
    }
    guns.sort_by_key(|&(_, _, moving, pinned)| (!pinned, moving));

    let mut candidates = BTreeMap::new();
    let mut line = 0;
    for &u in group {
        if !matches!(u.kind, Kind::Vehicle | Kind::Naval)
            || firing.contains_key(&u.id)
            || orders.held(u.id)
            || u.docked
            || u.deployed
            || u.deploy_transitioning
        {
            continue;
        }
        if let Some(p) = fighting_profile(profiles, u)
            && p.speed > 0
            && !battery(p)
            && (p.naval || p.ground_range < 8)
            && p.repair_range == 0
            && (p.hits_ground() || p.hits_air())
        {
            candidates
                .entry(u.cell)
                .or_insert_with(Vec::new)
                .push((u, p));
            line += 1usize;
        }
    }
    if line == 0 {
        return;
    }
    // Except under fire or at a fixed defense, leave a third of the mobile line
    // free. A lone escort still protects its launcher.
    let quota = |available: usize| (available * 2 / 3).max(available.min(1));
    let mut reserve = quota(line);
    let fixed = tactics::ground_guns::FixedFire::new(view, profiles);
    let contacts = super::super::view::ContactGrid::new(
        view.contacts()
            .filter(|e| e.kind.fights()
                && !e.invulnerable && e.hp > 0),
    );
    for (gun, launcher, moving, pinned) in guns {
        if !pinned && reserve == 0 {
            break;
        }
        let screen = match firing.get(&gun.id) {
            Some(Siege::Screen(at)) => Some(*at),
            _ => None,
        };
        let (x, y) = gun.cell;
        let lo = (x.saturating_sub(8), y.saturating_sub(8));
        let hi = (x.saturating_add(8), y.saturating_add(8));
        let guards = candidates
            .range(lo..=hi)
            .filter(|(cell, _)| distance_sq(**cell, gun.cell) <= 8 * 8)
            .flat_map(|(_, units)| units.iter().copied())
            .filter(|(u, _)| !orders.held(u.id) && can_follow(sim, profiles, u, gun));
        let mut guards = guards.peekable();
        if guards.peek().is_none() {
            continue;
        }
        // Resolve the attackers once per launcher, nearest first. A guard
        // only needs the first threat its weapon can actually reach.
        let mut threats: Vec<_> = contacts
            .within(gun.cell, 8)
            .filter_map(|e| {
                let their = profiles.get(e.type_id)?;
                (screen == Some(e.cell) || their.rate_vs(launcher) > 0).then_some((e, their))
            })
            .collect();
        threats.sort_unstable_by_key(|(e, _)| {
            (screen != Some(e.cell), distance_sq(e.cell, gun.cell), e.id)
        });
        let next_target = |u: &Own, p: &Profile, orders: &Orders<'_>| {
            threats.iter().find_map(|&(enemy, their)| {
                if !orders.needs_fire(enemy) {
                    return None;
                }
                let distance = distance_sq(enemy.cell, u.cell);
                let damage = objective::damage_in_reach(sim, u, p, enemy, their, distance);
                (damage > 0).then_some((enemy, damage))
            })
        };
        let mut ready: Vec<_> = guards
            .map(|(u, p)| (u, p, next_target(u, p, orders)))
            .collect();
        ready.sort_by_key(|(u, p, e)| {
            (
                e.is_none(),
                !p.hits_air(),
                // Passing a ship a little closer must not swap the screen
                // every turn. A chance to shoot still takes priority.
                gun.kind == Kind::Naval
                    && !state.orders.get(&u.id).is_some_and(|order| {
                        order.kind == MOVE
                            && distance_sq(decode_cell_key(order.target), gun.cell) <= 8 * 8
                    }),
                distance_sq(u.cell, gun.cell),
                u.id,
            )
        });
        let count = if pinned {
            ready.len()
        } else {
            reserve.min(ready.len()).min((1 + threats.len()).max(2))
        };
        // A shot from the rear is useful, but it does not protect the gun.
        // Put one guard on the threatened side before assigning other shots.
        let in_front = |cell: (u16, u16)| screen.is_some_and(|at| {
            let dx = i64::from(at.0) - i64::from(gun.cell.0);
            let dy = i64::from(at.1) - i64::from(gun.cell.1);
            (i64::from(cell.0) - i64::from(gun.cell.0)) * dx
                + (i64::from(cell.1) - i64::from(gun.cell.1)) * dy > 0
                && distance_sq(cell, gun.cell) <= 16
        });
        let mut screened = screen.is_none() || ready.iter().any(|(u, _, _)| in_front(u.cell));
        let mut moving_to = BTreeMap::new();
        let mut assigned = 0;
        for (u, p, threat) in ready {
            if assigned == count {
                break;
            }
            let land = gun.kind == Kind::Vehicle;
            if land && let Some(back) = fixed.withdraw(sim, profiles, orders, u, gun.cell) {
                orders.move_to_exact(state, u, back);
                orders.hold(u.id);
                assigned += 1;
                continue;
            }
            if !screened && let Some(cell) = station(sim, profiles, u, gun, screen, true)
                && in_front(cell) && !fixed.covers(cell)
            {
                orders.move_to_exact(state, u, cell);
                orders.hold(u.id);
                screened = true;
                assigned += 1;
                continue;
            }
            // Earlier escorts and the advancing force share this damage budget.
            let shot = threat.and_then(|(enemy, damage)| {
                if orders.needs_fire(enemy) {
                    Some((enemy, damage))
                } else {
                    next_target(u, p, orders)
                }
            });
            let destination = if let Some((enemy, damage)) = shot {
                orders.assign_damage(enemy, damage);
                orders.attack(state, &[u], enemy);
                None
            } else {
                let action = if u.kind == Kind::Naval && moving {
                    let previous = state
                        .orders
                        .get(&u.id)
                        .filter(|o| o.kind == MOVE)
                        .map(|o| decode_cell_key(o.target));
                    naval_station(sim, u.cell, gun.cell, goal, previous)
                } else {
                    station(sim, profiles, u, gun, screen.or(moving.then_some(goal)), false)
                        .filter(|&cell| !land || !fixed.covers(cell))
                        .map_or(Station::Hold, Station::Move)
                };
                match action {
                    // Leave the place open for the next eligible escort.
                    Station::JoinFleet => continue,
                    Station::Move(cell) => Some(cell),
                    Station::Hold => {
                        if state
                            .orders
                            .get(&u.id)
                            .is_some_and(|o| matches!(o.kind, ATTACK | MOVE | ATTACK_MOVE))
                            || matches!(u.mission, Some(MissionType::Move | MissionType::Attack))
                        {
                            orders.push([Command::Stop { entity_id: u.id }]);
                            state.orders.remove(&u.id);
                        }
                        None
                    }
                }
            };
            if let Some(cell) = destination {
                moving_to.entry(cell).or_insert_with(Vec::new).push(u);
            } else {
                orders.hold(u.id);
            }
            assigned += 1;
        }
        if pinned {
            line -= assigned;
            reserve = quota(line);
        } else {
            reserve -= assigned;
        }
        // A shared move lets the ordinary formation planner spread escorts
        // instead of having them compete for one destination.
        for (cell, escorts) in moving_to {
            orders.move_to(state, &escorts, cell);
            for escort in escorts {
                orders.hold(escort.id);
            }
        }
    }
}

/// A nearby unit across a channel or under a bridge cannot follow a gun
/// just because the two are close on the map.
pub(in super::super) fn mobile_cover(p: &Profile, airborne: bool) -> bool {
    p.speed > 0 && p.hits_air() && p.air_range > 0 && p.repair_range == 0
        && !p.naval && !p.airport_bound && !p.open_topped
        && if airborne { p.flies } else { p.kind == Kind::Vehicle && !p.flies }
}

// One ground screen and one airborne patrol can support several guns.
// A guard fires from station and never chases an aircraft past the guns.
pub(super) fn column_cover(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, main: &[&Own],
) -> BTreeSet<u64> {
    let guns: Vec<_> = view.army().filter(|u| {
        u.kind == Kind::Vehicle && !u.docked && !u.in_team
            && profiles.get(u.type_id).is_some_and(battery)
            && (state.wave.contains(&u.id)
                || matches!(u.mission, Some(MissionType::Move | MissionType::Attack | MissionType::AttackMove)))
    }).collect();
    if guns.is_empty() { return BTreeSet::new(); }
    let air: Vec<_> = view.contacts().filter(|e| e.hp > 0 && !e.invulnerable
        && profiles.get(e.type_id).is_some_and(|p| p.flies && p.hits_land)).collect();
    let mut guarding = BTreeSet::new();
    let mut covered = Vec::new();
    let fixed = tactics::ground_guns::FixedFire::new(view, profiles);
    for gun in guns {
        if covered.iter().any(|&at| distance_sq(at, gun.cell) <= 6 * 6) { continue; }
        covered.push(gun.cell);
        let engaged = sim.entities().attack_target_of(gun.id)
            .and_then(|t| view.contact(t.object_id()?))
            .filter(|e| !e.invulnerable && e.hp > 0 && distance_sq(e.cell, gun.cell) <= 12 * 12);
        // Send nearby spare fliers to the same fight, without peeling
        // the rest of the wing away from its own approach.
        for role in 0..if engaged.is_some() { 4 } else { 2 } {
            let flying = role != 0;
            let guard = main.iter().copied().filter_map(|u| {
                if u.docked || u.in_team || u.airborne != flying || u.cargo.iter().any(|&id| profiles.get(id).is_some_and(|p| p.spy)) || orders.held(u.id)
                    || u.id == gun.id || guarding.contains(&u.id)
                    || distance_sq(u.cell, gun.cell) > if role > 1 { 12 * 12 } else { 30 * 30 }
                    || on_flank(state, u.id) || state.relief.contains(&u.id) || state.guard.contains(&u.id)
                    || matches!(u.mission, Some(MissionType::Enter | MissionType::Unload))
                { return None; }
                let p = fighting_profile(profiles, u)?;
                if !mobile_cover(p, flying)
                    || (flying && sim.interner().object_type(u.type_id, rules).is_none_or(|ty| ty.ammo > 0))
                    || (!flying && !can_follow(sim, profiles, u, gun))
                    || !air.is_empty() && !air.iter().any(|e| profiles.get(e.type_id).is_some_and(|q| p.rate_vs(q) > 0))
                { return None; }
                let retained = state.orders.get(&u.id).is_some_and(|o| o.kind == MOVE
                    && distance_sq(decode_cell_key(o.target), gun.cell) <= 25);
                Some(((distance_sq(u.cell, gun.cell).saturating_sub(if retained { 25 } else { 0 }), u.id), u, p))
            }).min_by_key(|(key, _, _)| *key);
            let Some((_, u, p)) = guard else { continue };
            let shot = air.iter().copied().filter_map(|e| {
                if !orders.needs_fire(e) || distance_sq(e.cell, gun.cell) > 12 * 12 { return None; }
                let distance = distance_sq(u.cell, e.cell);
                let damage = objective::damage_in_reach(sim, u, p, e, profiles.get(e.type_id)?, distance);
                (damage > 0 && distance <= p.air_range.min(64).pow(2)).then_some(((distance, e.id), e, damage))
            }).min_by_key(|(key, _, _)| *key);
            // Fire at aircraft first. Aid the guns against a ground target
            // only from a safe firing cell. Never chase it past the column.
            let unsafe_leg = |post| view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|q|
                        q.hits_air() && q.rate_vs(p) > 0 && distance_to_way_sq(e.cell, u.cell, post)
                            <= (q.air_range.clamp(1, 64) + 2).pow(2)));
            let assist = engaged.filter(|e| orders.needs_fire(e) && flying && p.hits_land && !unsafe_leg(u.cell)
                && profiles.get(e.type_id).is_some_and(|t| !t.flies && p.rate_vs(t) > 0));
            let shot = shot.or_else(|| {
                let e = assist?;
                let distance = distance_sq(u.cell, e.cell);
                let damage = objective::damage_in_reach(sim, u, p, e, profiles.get(e.type_id)?, distance);
                (damage > 0).then_some(((distance, e.id), e, damage))
            });
            if let Some((_, target, damage)) = shot {
                orders.assign_damage(target, damage);
                orders.attack(state, &[u], target);
            } else {
                let aim = assist.map(|e| toward(e.cell, gun.cell, (p.ground_range - 1).clamp(1, 12)))
                    .filter(|&at| distance_sq(at, gun.cell) <= 6 * 6);
                if role > 1 && aim.is_none() { continue; }
                let near = aim.map_or_else(|| distance_sq(u.cell, gun.cell) <= 3 * 3, |at| at == u.cell);
                let post = if flying { aim.unwrap_or(gun.cell) } else {
                    // Prefer the current flank. If another escort already
                    // owns that cell, try a reachable alternative by the guns.
                    let open = |&at: &(u16, u16)| !fixed.covers(at) && !orders.blocks_ground_cell(at, false);
                    station(sim, profiles, u, gun, None, false).filter(open).or_else(|| {
                        if near { return None; }
                        let road = reach_of(sim, profiles, u)?;
                        [(-3, 0), (3, 0), (0, -3), (0, 3)].into_iter()
                            .filter_map(|(dx, dy)| {
                                let at = (gun.cell.0.checked_add_signed(dx)?, gun.cell.1.checked_add_signed(dy)?);
                                reach_cell(sim, road, at, 1)
                            }).filter(open).min_by_key(|&at| (distance_sq(u.cell, at), at))
                    }).unwrap_or(u.cell)
                };
                if !near && post == u.cell { continue; }
                if flying {
                    if unsafe_leg(post) { continue; }
                } else if !near && (fixed.covers(post) || orders.blocks_ground_cell(post, false)) {
                    continue;
                }
                if !near {
                    orders.move_to_exact(state, u, post);
                } else if u.mission == Some(MissionType::Move) && state.orders.get(&u.id).is_some_and(|o|
                    matches!(o.kind, MOVE | ATTACK_MOVE) && distance_sq(decode_cell_key(o.target), gun.cell) > 36)
                {
                    orders.push([Command::Stop { entity_id: u.id }]);
                    state.orders.remove(&u.id);
                }
            }
            orders.hold(u.id);
            guarding.insert(u.id);
        }
    }
    guarding
}

fn can_follow(sim: &Simulation, profiles: &Profiles, escort: &Own, gun: &Own) -> bool {
    if escort.kind != gun.kind {
        return false;
    }
    if gun.kind == Kind::Naval {
        return counterbattery::same_sea(sim, escort.cell, gun.cell);
    }
    let Some(reach) = reach_of(sim, profiles, escort) else {
        return false;
    };
    let Some(map) = sim.zone_grid().and_then(|g| g.map_for(reach.zone())) else {
        return false;
    };
    let layer = if gun.on_bridge {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    map.zone_at(gun.cell.0, gun.cell.1, layer) == reach.component()
}

/// Stay within a few cells of the launcher. Stop a previous attack or
/// march once in position, before it carries the escort into the target.
fn station(
    sim: &Simulation,
    profiles: &Profiles,
    escort: &Own,
    gun: &Own,
    goal: Option<(u16, u16)>,
    exact: bool,
) -> Option<(u16, u16)> {
    let reach = if escort.kind == Kind::Naval {
        reach_at(sim, MovementZone::Water, escort.cell)?
    } else {
        reach_of(sim, profiles, escort)?
    };
    if goal.is_none() && distance_sq(escort.cell, gun.cell) <= 9 {
        return None;
    }
    let near = toward(gun.cell, goal.unwrap_or(escort.cell), 2);
    let map = sim.zone_grid()?.map_for(reach.zone())?;
    let slot = if gun.on_bridge
        && map.zone_at(near.0, near.1, MovementLayer::Bridge) == reach.component()
    {
        near
    } else {
        reach_cell(sim, reach, near, if goal.is_some() { 2 } else { 1 })?
    };
    (exact || goal.is_none() || distance_sq(escort.cell, slot) > 4).then_some(slot)
}

enum Station {
    Move((u16, u16)),
    Hold,
    JoinFleet,
}

/// A faster escort directly in front can block the launcher whenever it
/// stops. Prefer an open position on the escort's own side of the course.
fn naval_station(
    sim: &Simulation,
    escort: (u16, u16),
    gun: (u16, u16),
    goal: (u16, u16),
    previous: Option<(u16, u16)>,
) -> Station {
    let Some(reach) = reach_at(sim, MovementZone::Water, escort) else {
        return Station::JoinFleet;
    };
    let Some(map) = sim.zone_grid().and_then(|grid| grid.map_for(reach.zone())) else {
        return Station::JoinFleet;
    };
    let water = |(x, y)| map.zone_at(x, y, MovementLayer::Ground) == reach.component();
    let dx = i32::from(goal.0) - i32::from(gun.0);
    let dy = i32::from(goal.1) - i32::from(gun.1);
    let span = dx.abs().max(dy.abs());
    // With two cells ahead and three across, a diagonal course puts
    // the station one cell along one axis and five along the other.
    const MAX_STATION_SQ: i32 = 1 + 5 * 5;
    let previous = previous.filter(|&at| water(at) && distance_sq(at, gun) <= MAX_STATION_SQ);
    let (x, y) = (i32::from(gun.0), i32::from(gun.1));
    let cross = |(a, b): (u16, u16)| dx * (i32::from(b) - y) - dy * (i32::from(a) - x);
    let along = |(a, b): (u16, u16)| dx * (i32::from(a) - x) + dy * (i32::from(b) - y);
    if span <= 2 {
        // Don't stop a ship in the last few cells of the approach.
        if along(escort) > 0
            && cross(escort).abs() < span
            && distance_sq(escort, gun) <= distance_sq(goal, gun)
        {
            return Station::JoinFleet;
        }
        if let Some(cell) = previous {
            return Station::Move(cell);
        }
        if distance_sq(escort, gun) <= 25 {
            return Station::Hold;
        }
        return (2..=4)
            .map(|r| toward(gun, escort, r))
            .find(|&at| water(at))
            .map_or(Station::JoinFleet, Station::Move);
    }
    let side = if cross(escort) < 0 { -1 } else { 1 };
    let point = |(ahead, across): (i32, i32)| {
        let a = u16::try_from(x + (ahead * dx - side * across * dy) / span).ok()?;
        let b = u16::try_from(y + (ahead * dy + side * across * dx) / span).ok()?;
        water((a, b)).then_some((a, b))
    };
    let flank = [(2, 3), (1, 2), (0, 3), (0, 2)].into_iter().find_map(point);
    let slot = if let Some(cell) = flank {
        cell
    } else {
        // In single file, never turn a ship back through the launcher.
        if along(escort) > 0 {
            return Station::JoinFleet;
        }
        let Some(cell) = [(-2, 0), (-3, 0)].into_iter().find_map(point) else {
            return Station::JoinFleet;
        };
        cell
    };
    // An existing move that still covers the station needs no new order.
    if let Some(cell) = previous.filter(|&at| {
        distance_sq(at, slot) <= 9
            && if flank.is_some() {
                side * cross(at) >= 2 * span
            } else {
                along(at) < 0 && cross(at).abs() <= span
            }
    }) {
        return Station::Move(cell);
    }
    if distance_sq(escort, slot) <= 1 {
        Station::Hold
    } else {
        Station::Move(slot)
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn batteries_follow_weapon_profiles_on_land_and_water() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 64);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    let ps = Profiles::new(sim.interner(), r);
    for name in [
        "SREF", "V3", "TELE", "DRED", "CARRIER", "BSUB", "DEST", "HTNK",
    ] {
        let p = ps.get(sim.interner().get(name).unwrap()).unwrap();
        assert_eq!(
            battery(p),
            !matches!(name, "DEST" | "HTNK"),
            "{name} range {} vs buildings {}",
            p.ground_range,
            p.rate_vs_buildings()
        );
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn column_cover_uses_the_active_weapons_and_movement_type() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let profile = |id| Profile::of(rules.object(id).unwrap(), rules);
    for (id, flying) in [("FV", false), ("JUMPJET", true)] {
        let mut variant = profile(id);
        assert!(mobile_cover(&variant, flying), "{id}");
        assert!(!mobile_cover(&variant, !flying));
        variant.repair_range = 3;
        assert!(!mobile_cover(&variant, flying));
        variant.repair_range = 0;
        variant.hits_air = false;
        assert!(!mobile_cover(&variant, flying));
    }
    assert!(!mobile_cover(&profile("AEGIS"), false));
}
