//! Keep the screen close to mobile batteries, including during approach.
use super::*;

pub(super) fn battery(p: &Profile) -> bool {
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
    // Guns clearing occupied buildings have first pick of nearby escorts.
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
            Some(Siege::ClearingGarrison) => (false, true),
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
    // Except at the occupied building, leave a third of the mobile line
    // free. A lone escort still protects its launcher.
    let quota = |available: usize| (available * 2 / 3).max(available.min(1));
    let mut reserve = quota(line);
    let contacts = super::super::view::ContactGrid::new(
        view.contacts()
            .filter(|e| e.kind.fights() && !e.invulnerable && e.hp > 0),
    );
    for (gun, launcher, moving, pinned) in guns {
        if !pinned && reserve == 0 {
            break;
        }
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
                (their.rate_vs(launcher) > 0).then_some((e, their))
            })
            .collect();
        threats.sort_unstable_by_key(|(e, _)| (distance_sq(e.cell, gun.cell), e.id));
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
        let mut moving_to = BTreeMap::new();
        let mut assigned = 0;
        for (u, p, threat) in ready {
            if assigned == count {
                break;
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
                    naval_station(
                        sim, u.cell, gun.cell, goal, previous,
                        &strikes::claimed_water(sim, view, profiles, orders, u),
                    )
                } else {
                    station(sim, profiles, u, gun, moving.then_some(goal))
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
    (goal.is_none() || distance_sq(escort.cell, slot) > 4).then_some(slot)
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
    taken: &std::collections::BTreeSet<(u16, u16)>,
) -> Station {
    let Some(reach) = reach_at(sim, MovementZone::Water, escort) else {
        return Station::JoinFleet;
    };
    let Some(map) = sim.zone_grid().and_then(|grid| grid.map_for(reach.zone())) else {
        return Station::JoinFleet;
    };
    let water = |(x, y)| !taken.contains(&(x, y))
        && map.zone_at(x, y, MovementLayer::Ground) == reach.component();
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

// Respond from the current firing position only. A pursuit onto the
// bank can strand the screen under the same fire as the launcher.
fn return_fire(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, fleet: &[&Own], ship: &Own, hull: &Profile,
) {
    let mut attackers = view.contacts().filter(|e| {
        (matches!(e.kind, Kind::Vehicle | Kind::Infantry) || e.kind.building()) && !e.invulnerable && e.hp > 0
            && sim.entities().attack_target_of(e.id).and_then(|t| t.object_id()) == Some(ship.id)
            && strikes::shore_fire(profiles,hull,e).is_some_and(|(_,r,_)|
                distance_sq(ship.cell, e.cell) <= (r+1).pow(2))
    }).collect::<Vec<_>>();
    if attackers.is_empty() { return; }
    attackers.sort_by_key(|e| (e.hp, distance_sq(ship.cell,e.cell), e.id));
    for &escort in fleet {
        if escort.docked || escort.hp <= 0 || orders.held(escort.id)
            || strikes::evading(state, escort, view.frame)
            || escort.mission == Some(MissionType::Enter)
            || !counterbattery::same_sea(sim, ship.cell, escort.cell)
        { continue; }
        let Some(gun) = profiles.get(escort.type_id).filter(|p| strikes::raider(p)
            && escort.hp > p.hp / 2) else { continue };
        let Some(target) = attackers.iter().copied().find(|e| {
            let Some(p) = profiles.get(e.type_id) else { return false };
            if gun.rate_vs(p) <= 0 { return false; }
            let w = strikes::weapon_between(sim, rules, escort.id, e.id);
            w.is_some_and(|w| !w.spawner && w.damage > 0) && contacts::in_range(w, escort, e)
        }) else { continue };
        let current = sim.entities().attack_target_of(escort.id).and_then(|t|t.object_id());
        // A single short volley can be affordable. Do not pin a screen
        // in overlapping fire or make it turn away from a naval duel.
        let incoming = strikes::batteries(view, profiles, gun, true)
            .filter(|&(at,r,_)| distance_sq(escort.cell,at) <= r*r)
            .map(|(_,_,rate)|rate).sum::<i64>();
        if incoming.saturating_mul(90) > i64::from(escort.hp)*200 {
            continue;
        }
        if current != Some(target.id) {
            if strikes::local_gun_target(sim, rules, view, profiles, escort)
                || state.naval_waves.iter().any(|w|w.ships.contains(&escort.id)) { continue; }
            orders.attack(state, &[escort], target);
        }
        orders.hold(escort.id);
    }
}

// Keep a nearby surface hunter with a launcher that cannot fight ships.
// Never recall a ship already firing or assigned to a formed wave.
pub(super) fn screen(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &[&Own],
) {
    // Escaping ships are deliberately absent from the free fleet on
    // later turns. They still need protection until they clear the guns.
    let withdrawing = view.army().filter(|ship| ship.kind == Kind::Naval
        && strikes::evading(state, ship, view.frame)
        && !fleet.iter().any(|u| u.id == ship.id)).collect::<Vec<_>>();
    for ship in fleet.iter().copied().chain(withdrawing) {
        let Some(hull) = profiles.get(ship.type_id) else {
            continue;
        };
        if ship.docked || !battery(hull) || hull.hits_submerged
        {
            continue;
        }
        return_fire(sim, rules, view, profiles, state, orders, fleet, ship, hull);
        // An active pursuer is more urgent than a passing ship. Keep
        // calling for cover while the launcher is opening the distance.
        let pursuing = |e: &Seen| sim.entities().attack_target_of(e.id)
            .and_then(|t| t.object_id()) == Some(ship.id);
        let threat = view
            .contacts()
            .filter(|e| {
                e.kind == Kind::Naval
                    && !e.invulnerable
                    && distance_sq(e.cell, ship.cell) <= 24 * 24
                    && profiles.get(e.type_id).is_some_and(|q| q.rate_vs(hull) > 0)
                    && counterbattery::same_sea(sim, ship.cell, e.cell)
                    && !crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
            })
            .min_by_key(|e| (!pursuing(e), distance_sq(ship.cell, e.cell), e.id));
        let urgent = threat.is_some_and(pursuing);
        if threat.is_none() && strikes::evading(state, ship, view.frame) {
            continue;
        }
        let goal = threat
            .map(|e| e.cell)
            .or_else(|| {
                state
                    .orders
                    .get(&ship.id)
                    .filter(|o| o.kind == MOVE || o.kind == ATTACK_MOVE)
                    .map(|o| decode_cell_key(o.target))
            })
            .or_else(|| {
                sim.entities()
                    .attack_target_of(ship.id)
                    .and_then(|o| view.contact(o.object_id()?))
                    .map(|e| e.cell)
            })
            .or_else(|| state.naval_target.and_then(|id| view.contact(id)).map(|e| e.cell));
        // A launcher can lose its engine target while its aircraft
        // return or reload. Keep one nearby escort on station through
        // that gap without pulling reinforcements away from the fleet.
        let station_only = goal.is_none();
        let Some(goal) = goal.or_else(|| {
            use crate::sim::spawn_manager::SpawnSlotState;
            sim.spawn_manager(ship.id)?.slots().iter().any(|s| matches!(s.state(),
                SpawnSlotState::Attacking | SpawnSlotState::InFlight
                    | SpawnSlotState::ComingHome | SpawnSlotState::Reloading
            )).then_some(ship.cell)
        }) else { continue };
        let mut candidates: Vec<_> = fleet
            .iter()
            .copied()
            .filter(|u| {
                !u.docked
                    && !orders.held(u.id)
                    && u.id != ship.id
                    && distance_sq(ship.cell, u.cell) <= if station_only { 5 * 5 } else if urgent { 56 * 56 } else { 20 * 20 }
                    && !strikes::evading(state, u, view.frame)
                    && (urgent || !state.naval_waves.iter().any(|w| w.ships.contains(&u.id)))
                    && !matches!(u.mission, Some(MissionType::Enter | MissionType::Attack))
                    && profiles.get(u.type_id).is_some_and(|p| {
                        counterbattery::specialist(p)
                            && p.hits_ships
                            && p.speed > 0
                            && u.hp > p.hp / 2
                            && (p.hits_submerged || threat.is_some())
                            && threat.is_none_or(|e| {
                                profiles
                                    .get(e.type_id)
                                    .is_some_and(|q| counterbattery::hunter(p, q))
                            })
                    })
                    && counterbattery::same_sea(sim, ship.cell, u.cell)
            })
            .collect();
        candidates.sort_by_key(|u| (distance_sq(ship.cell, u.cell), u.id));
        for u in candidates.into_iter().take(if threat.is_some() { 2 } else { 1 }) {
            let p = profiles.get(u.type_id).unwrap();
            if let Some(e) = threat
                && distance_sq(ship.cell, e.cell) <= 14 * 14
                && !strikes::shore_blocked(view, profiles, p, u.cell, e.cell)
            {
                if distance_sq(u.cell, e.cell) > 20 * 20 {
                    // Close on the fight, not a stale pursuit into the enemy base.
                    orders.attack_move(state, &[u], ship.cell);
                } else if !strikes::clear_shot(sim, rules, view, profiles, state, orders, u, e) {
                    orders.attack(state, &[u], e);
                }
                orders.hold(u.id);
                continue;
            }
            let previous = state
                .orders
                .get(&u.id)
                .filter(|o| o.kind == MOVE)
                .map(|o| decode_cell_key(o.target));
            match naval_station(
                sim, u.cell, ship.cell, goal, previous,
                &strikes::claimed_water(sim, view, profiles, orders, u),
            ) {
                Station::Move(at) if !strikes::shore_blocked(view, profiles, p, u.cell, at) => {
                    orders.move_to_exact(state, u, at);
                }
                Station::Hold => {}
                _ => continue,
            }
            orders.hold(u.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn only_a_close_escort_stays_while_the_wing_reloads() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    use crate::sim::spawn_manager::SpawnSlotState;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {return};
    let r = &retail.rules;
    let mut sim = rival_arena_with_size(r, 7, 64);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    flood(&mut sim, r, 64, (20..60).flat_map(|x| (20..56).map(move |y| (x, y))));
    let id = sim.spawn_object("CARRIER", "Americans", 42, 40, 0, r).unwrap();
    let mate = sim.spawn_object("DEST", "Americans", 45, 40, 0, r).unwrap();
    let profiles = Profiles::new(sim.interner(), r);
    let mut launcher = engineer_at(id, (42, 40));
    launcher.type_id = sim.interner().get("CARRIER").unwrap();
    launcher.kind = Kind::Naval;
    launcher.hp = 800;
    let mut escort = engineer_at(mate, (45, 40));
    escort.type_id = sim.interner().get("DEST").unwrap();
    escort.kind = Kind::Naval;
    escort.hp = 600;
    for (stage, x, held) in [
        (SpawnSlotState::Reloading, 45, true),
        (SpawnSlotState::ComingHome, 45, true),
        (SpawnSlotState::Reloading, 54, false),
        (SpawnSlotState::ReadyDocked, 45, false),
    ] {
        for slot in sim.spawn_manager_mut_for_test(id).unwrap().slots_mut_for_test() {
            slot.set_state_for_test(stage);
        }
        escort.cell.0 = x;
        let v = huts_view(300, vec![launcher.clone(), escort.clone()], vec![]);
        let mut orders = Orders::new(v.owner, 300, 300);
        screen(&sim, r, &v, &profiles, &mut ArmyState::default(), &mut orders, &[&launcher, &escort]);
        assert_eq!(orders.held(mate), held, "{stage:?} {x}");
        assert!(orders.groups().is_empty());
    }
    // The next turn filters a retreating launcher out of the free fleet.
    // Its escort must still respond to the close surface threat.
    let enemy = sim.spawn_object("DEST", "Russians", 48, 40, 0, r).unwrap();
    launcher.mission = Some(MissionType::Move);
    let mut v = huts_view(330, vec![launcher.clone(), escort.clone()], vec![]);
    v.seen.push(Seen {
        id: enemy, owner: sim.interner().get("Russians").unwrap(),
        type_id: escort.type_id, kind: Kind::Naval, cell: (48, 40),
        hp: 600, cargo: vec![], on_bridge: false, invulnerable: false,
    });
    let mut state = ArmyState::default();
    let mut prior = Orders::new(v.owner, 300, 300);
    strikes::break_away(&mut prior, &mut state, &launcher, (32, 40));
    assert!(strikes::evading(&state, &launcher, v.frame));
    let mut orders = Orders::new(v.owner, 330, 330);
    screen(&sim, r, &v, &profiles, &mut state, &mut orders, &[&escort]);
    assert!(orders.held(mate));
    assert!(strikes::evading(&state, &launcher, v.frame));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_healthy_launcher_leaves_shore_fire_while_the_screen_and_sorties_answer() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {return};
    let r=&retail.rules;
    let mut sim=rival_arena_with_size(r,7,64);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    flood(&mut sim,r,64,(20..45).flat_map(|x| (20..56).map(move|y|(x,y))));
    let id=sim.spawn_object("CARRIER","Americans",42,40,0,r).unwrap();
    let mate=sim.spawn_object("DEST","Americans",42,42,0,r).unwrap();
    let tank=sim.spawn_object("MTNK","Russians",47,40,0,r).unwrap();
    let profiles=Profiles::new(sim.interner(),r);
    let ship=|id,at| {
        let mut u=engineer_at(id,at);
        u.type_id=sim.entities().get(id).unwrap().type_ref();
        u.kind=Kind::Naval;
        u.hp=profiles.get(u.type_id).unwrap().hp;
        u
    };
    let launcher=ship(id,(42,40));
    let escort=ship(mate,(42,42));
    let mut v=huts_view(300,vec![launcher.clone(),escort.clone()],vec![]);
    v.owner=sim.interner().get("Americans").unwrap();
    v.seen.push(Seen{id:tank,owner:sim.interner().get("Russians").unwrap(),
        type_id:sim.entities().get(tank).unwrap().type_ref(),kind:Kind::Vehicle,cell:(47,40),
        hp:300,cargo:vec![],on_bridge:false,invulnerable:false});
    let rank=|s: &Simulation|counterbattery::air_rank(s,&v.seen[0],&v,&profiles,(3,20),true);
    assert_eq!(rank(&sim),(0,(3,20)));
    sim.entities_mut_for_test().attack_target_mut_for_test(tank).unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(id)));
    assert_eq!(rank(&sim),(0,(3,40)));
    assert_eq!(counterbattery::air_rank(&sim,&v.seen[0],&v,&profiles,(0,-4),true).0,0);
    let mut state=ArmyState::default();
    let mut orders=Orders::new(v.owner,300,300);
    let fleet=[&launcher,&escort];
    strikes::protect_launchers(&sim,r,&v,&profiles,&mut state,&mut orders,&fleet);
    screen(&sim,r,&v,&profiles,&mut state,&mut orders,&fleet);
    assert!(orders.groups().iter().flatten().any(|o|matches!(o.payload,
        Command::Move{entity_id,target_rx,..} if entity_id==id && target_rx<42)));
    assert!(orders.groups().iter().flatten().any(|o|matches!(o.payload,
        Command::Attack{attacker_id,target_id} if attacker_id==mate && target_id==tank)));
}
