//! Gather idle reinforcements in each connected sea before a sortie. Leave emergencies and nearby contacts to the interceptors.
use super::*;

const MAX_WAIT: u32 = 2700;

use crate::sim::commander_state::NavalWave;

// Compare closing speed along the line of sight. A faster ship
// crossing our bow can still be intercepted. A stern chase cannot.
fn opening_gap(from: (u16,u16), at: (u16,u16), to: (u16,u16), speed: i32, other: i32) -> bool {
    let dx = i64::from(at.0) - i64::from(from.0);
    let dy = i64::from(at.1) - i64::from(from.1);
    let vx = i64::from(to.0) - i64::from(at.0);
    let vy = i64::from(to.1) - i64::from(at.1);
    let dot = dx*vx + dy*vy;
    if dot <= 0 || other < speed || speed <= 0 { return false; }
    let away = i128::from(dot) * i128::from(other);
    away * away >= i128::from(speed).pow(2) * i128::from(dx*dx + dy*dy) * i128::from(vx*vx + vy*vy)
}

pub(super) fn outrun(view: &View, profiles: &Profiles,
    ship: &Own, gun: &Profile, target: &Seen,
    destination: Option<crate::sim::components::NavTargetRef>, in_range: impl FnOnce() -> bool) -> bool {
    use crate::sim::components::NavTargetRef;
    let Some(p) = profiles.get(target.type_id) else { return false };
    if target.kind != Kind::Naval || p.speed < gun.speed || !counterbattery::specialist(gun)
        || counterbattery::urgency(target, view, profiles) >= 2 { return false; }
    let Some(NavTargetRef::Cell { rx, ry }) = destination else { return false };
    opening_gap(ship.cell, target.cell, (rx, ry), gun.speed, p.speed)
        && !in_range()
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_faster_contact_can_be_intercepted_crossing_but_not_from_astern() {
    let away = |to, speed| opening_gap((10,10), (20,10), to, 4, speed);
    assert!(away((24,12), 6));
    assert!(away((21,10), 4));
    assert!(!away((26,10), 3));
    assert!(!away((20,10), 6));
    assert!(!away((20,17), 6));
    assert!(!away((17,10), 6));
}

/// A ship can fire from open water without entering the shore guns
/// guarding its target. Never use a bombardment weapon's range for a
/// torpedo shot or the engine's unlimited aircraft launch range.
pub(super) fn naval_firing_position(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    ship: &Own,
    gun: &Profile,
    target: &Seen,
) -> Option<(u16, u16)> {
    if outrun(view, profiles, ship, gun, target,
            sim.entities().get(target.id).and_then(|unit| unit.navigation.nav_com()),
            || contacts::in_range(strikes::selected_weapon(sim, rules, ship, target), ship, target)) { return None; }
    if !strikes::shore_blocked(view, profiles, gun, ship.cell, target.cell) {
        return Some(target.cell);
    }
    let weapon = strikes::selected_weapon(sim, rules, ship, target)?;
    let range = if weapon.spawner {
        crate::sim::commander_bridge::anti_sub_patrol_radius(
            sim.entities(),
            sim.interner(),
            rules,
            ship.id,
        )?
    } else {
        (weapon.range_leptons / 256).clamp(1, 24)
    };
    let at = strikes::approach_cell(ship.cell, target.cell, (range - 1).max(1));
    (counterbattery::same_sea(sim, ship.cell, at)
        && !strikes::shore_blocked(view, profiles, gun, ship.cell, at))
    .then_some(at)
}

// A shot or detour replaces LastOrder. It must not turn each survivor
// into a new recruit at the oldest waiting ship's station.
fn sail(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &[&Own],
    mut wave: NavalWave,
) {
    let group: Vec<_> = fleet
        .iter()
        .copied()
        .filter(|s| {
            wave.ships.contains(&s.id)
                && !s.docked
                && !matches!(s.mission, Some(MissionType::Enter | MissionType::Unload))
                && profiles
                    .get(s.type_id)
                    .is_some_and(|p| p.hits_ships && p.speed > 0 && !p.hits_air())
        })
        .collect();
    if group.len() < 3 {
        return;
    }
    let center = centroid(&group).unwrap();
    let compatible = |s: &Own, e: &Seen| {
        profiles
            .get(s.type_id)
            .zip(profiles.get(e.type_id))
            .is_some_and(|(gun, p)| counterbattery::hunter(gun, p)
                && !outrun(view, profiles, s, gun, e,
            sim.entities().get(e.id).and_then(|unit| unit.navigation.nav_com()),
            || contacts::in_range(strikes::selected_weapon(sim, rules, s, e), s, e)))
    };
    let viable = |e: &Seen| {
        e.kind == Kind::Naval
            && !e.invulnerable
            && e.hp > 0
            && !crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
            && counterbattery::same_sea(sim, group[0].cell, e.cell)
            && group.iter().filter(|s| compatible(s, e)).take(3).count() >= 3
    };
    let next = view.contact(wave.target).filter(|e| viable(e)).or_else(|| {
        view.contacts()
            .filter(|e| viable(e))
            .min_by_key(|e| (distance_sq(center, e.cell), e.hp, e.id))
    });
    let Some(target) = next else {
        // A brief loss of contact must not assign survivors to another
        // port. Keep the group here through the next few scans.
        if wave.target != 0 {
            wave.target = 0;
            wave.started = view.frame;
            wave.stations.clear();
        }
        if view.frame.saturating_sub(wave.started) < 300 {
            for ship in group {
                orders.hold(ship.id);
            }
            state.naval_waves.push(wave);
        }
        return;
    };
    // A moving target can cross the formation. Never send the front rank
    // backwards through it just to reach a now obsolete rendezvous.
    let forming = !wave.stations.is_empty() || wave.started == view.frame;
    if wave.target != target.id {
        wave.target = target.id;
        wave.stations.clear();
        if forming {
            wave.started = view.frame;
        }
    }
    // An escort can cover the station even if the objective cannot.
    // Ask which weapon actually engages a hull, not its shore range.
    let arcs: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            if e.kind != Kind::Naval || distance_sq(e.cell, target.cell) > 56 * 56 {
                return None;
            }
            let enemy = profiles.get(e.type_id)?;
            if !enemy.hits_ships {
                return None;
            }
            let reach = group
                .iter()
                .filter(|s| {
                    profiles
                        .get(s.type_id)
                        .is_some_and(|p| enemy.rate_vs(p) > 0)
                })
                .map(|s| {
                    strikes::weapon_between(sim, rules, e.id, s.id)
                        .map_or(enemy.ground_range, |w| w.range_leptons / 256)
                        .clamp(0, 24)
                })
                .max()?;
            (reach > 0).then_some((e.id, e.cell, reach))
        })
        .collect();
    let reach = arcs.iter().find(|a| a.0 == target.id).map_or(3, |a| a.2);
    let safe = |at| {
        arcs.iter()
            .all(|&(_, center, r)| distance_sq(at, center) > (r + 2).pow(2))
    };
    let close = group
        .iter()
        .filter(|s| {
            !orders.held(s.id)
                && (distance_sq(s.cell, target.cell) <= (reach + 2).pow(2)
                    || contacts::in_range(strikes::selected_weapon(sim, rules, s, target), s, target))
        })
        .count();
    let enough = |n: usize| n * 4 >= group.len() * 3;
    wave.stations
        .retain(|&id, _| group.iter().any(|s| s.id == id));
    let exposed = wave.stations.values().any(|&at| !safe(at));
    // Each ship gets a stable, distinct water cell. A change of mission
    // for a local shot does not change these destinations.
    if (wave.started == view.frame || exposed)
        && !enough(close)
        && distance_sq(center, target.cell) > (reach + 10).pow(2)
    {
        wave.stations.clear();
        let station = toward(target.cell, center, reach + 7);
        for s in &group {
            let gun = profiles.get(s.type_id).unwrap();
            if let Some(at) = strikes::firing_water(s.cell, station, 4, |at| {
                !wave.stations.values().any(|&p| p == at)
                    && safe(at)
                    && counterbattery::same_sea(sim, s.cell, at)
                    && !strikes::shore_blocked(view, profiles, gun, s.cell, at)
            }) {
                wave.stations.insert(s.id, at);
            }
        }
    }
    let ready = group
        .iter()
        .filter(|s| {
            !orders.held(s.id)
                && wave
                    .stations
                    .get(&s.id)
                    .is_some_and(|&pos| distance_sq(s.cell, pos) <= 3 * 3)
        })
        .count();
    if enough(close)
        || enough(ready)
        || wave.stations.values().any(|&at| !safe(at))
        || wave.stations.len() < 3
        || view.frame.saturating_sub(wave.started) > MAX_WAIT
    {
        wave.stations.clear();
    }
    wave.ships.clear();
    let mut attack = Vec::new();
    for s in group {
        if !compatible(s, target) {
            continue;
        }
        let gun = profiles.get(s.type_id).unwrap();
        if !orders.held(s.id) && wave.stations.is_empty() {
            let Some(at) = naval_firing_position(sim, rules, view, profiles, s, gun, target) else {
                continue;
            };
            if at != target.cell && !contacts::in_range(strikes::selected_weapon(sim, rules, s, target), s, target) {
                orders.move_to_exact(state, s, at);
                orders.hold(s.id);
            }
        }
        state.naval_muster.remove(&s.id);
        wave.ships.push(s.id);
        if orders.held(s.id) {
            continue;
        }
        if wave.stations.is_empty() {
            attack.push(s);
        } else {
            if let Some(&at) = wave.stations.get(&s.id) {
                if distance_sq(s.cell, at) > 3 * 3 {
                    orders.move_to_exact(state, s, at);
                } else if matches!(
                    s.mission,
                    Some(MissionType::Attack | MissionType::AttackMove)
                ) {
                    orders.push([Command::Stop { entity_id: s.id }]);
                }
            }
            orders.hold(s.id);
        }
    }
    if !attack.is_empty() {
        orders.attack(state, &attack, target);
        for s in attack {
            orders.hold(s.id);
        }
    }
    if wave.ships.len() >= 3 {
        state.naval_waves.push(wave);
    }
}

pub(super) fn assemble(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &mut Vec<&Own>,
) {
    state.naval_muster.retain(|&id, _| {
        view.unit(id)
            .or_else(|| fleet.iter().copied().find(|s| s.id == id))
            .is_some_and(|s| !s.docked && s.mission != Some(MissionType::Enter))
    });
    for wave in std::mem::take(&mut state.naval_waves) {
        sail(sim, rules, view, profiles, state, orders, fleet, wave);
    }
    fleet.retain(|s| !orders.held(s.id));
    if fleet.is_empty() {
        return;
    }
    let mut seas = Vec::new();
    for yard in view.own.iter().filter(|u| {
        profiles.get(u.type_id).is_some_and(|p| {
            p.naval_factory && p.factory == Some(crate::rules::object_type::FactoryType::UnitType)
        })
    }) {
        let Some(at) = zone_cell(sim, MovementZone::Water, yard.cell) else {
            continue;
        };
        let here = |cell| counterbattery::same_sea(sim, at, cell);
        if seas.iter().copied().any(here) {
            continue;
        }
        seas.push(at);
        let opposition: Vec<_> = view
            .contacts()
            .filter(|e| {
                e.kind == Kind::Naval
                    && !e.invulnerable
                    && profiles.get(e.type_id).is_some_and(|p| p.hits_ships)
                    && here(e.cell)
            })
            .collect();
        let funded = crate::sim::credit_income::available_money(sim.houses(), view.owner) >= 8000;
        let waiting = |id| {
            state
                .orders
                .get(&id)
                .copied()
                .filter(|o| o.kind == WAIT_FOR_FLEET)
        };
        // A factory exit, rally or repair return can still be in Move.
        // Only a live engagement or a coherent attack is a reason to bypass
        // assembly. A distant target chosen by one ship is not a wave.
        let mut fresh = Vec::new();
        let mut released = Vec::new();
        for &s in fleet.iter() {
            if s.docked || orders.held(s.id) || !here(s.cell) {
                continue;
            }
            let Some(gun) = profiles
                .get(s.type_id)
                .filter(|p| p.hits_ships && !p.hits_air() && p.speed > 0)
            else {
                continue;
            };
            if matches!(s.mission, Some(MissionType::Enter | MissionType::Unload)) {
                continue;
            }
            // Surface bombardment ships do not fill an anti-submarine
            // wave. Their own planner checks firing water, cover and
            // readiness. Dual-role ships can still join the hunters.
            if gun.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE
                && gun.rate_vs_buildings() > 0
                && !gun.hits_submerged
            {
                if waiting(s.id).is_some() {
                    released.push(s.id);
                }
                continue;
            }
            let local = opposition.iter().any(|e| {
                let Some(target) = profiles.get(e.type_id) else {
                    return false;
                };
                if !counterbattery::hunter(gun, target) {
                    return false;
                }
                let d = distance_sq(s.cell, e.cell);
                if d > 24 * 24 {
                    return false;
                }
                let reach = strikes::selected_weapon(sim, rules, s, e)
                    .map_or(gun.ground_range, |w| w.range_leptons / 256);
                d <= reach.clamp(1, 24).pow(2)
            });
            if local {
                if waiting(s.id).is_some() {
                    released.push(s.id);
                }
                continue;
            }
            if let Some(last) = state.orders.get(&s.id).filter(|o| o.kind == ATTACK)
                && let Some(target) = view.contact(last.target)
                && target.kind == Kind::Naval
                && !target.invulnerable
                && here(target.cell)
                && matches!(s.mission, Some(MissionType::Attack | MissionType::Move))
                && fleet
                    .iter()
                    .filter(|u| {
                        !u.docked
                            && distance_sq(s.cell, u.cell) <= 12 * 12
                            && state
                                .orders
                                .get(&u.id)
                                .is_some_and(|o| o.kind == ATTACK && o.target == last.target)
                    })
                    .take(3)
                    .count()
                    >= 3
            {
                orders.hold(s.id);
                continue;
            }
            // A released sortie no longer has a wait timestamp. Leave its
            // orders in force until it finishes or a real opponent appears.
            // A factory exit or repair return has no such combat order.
            if matches!(
                s.mission,
                Some(MissionType::Move | MissionType::AttackMove | MissionType::Attack)
            ) && state
                .orders
                .get(&s.id)
                .is_some_and(|o| matches!(o.kind, MOVE | ATTACK_MOVE | ATTACK))
                && !opposition.iter().any(|e| {
                    profiles
                        .get(e.type_id)
                        .is_some_and(|target| counterbattery::hunter(gun, target))
                })
            {
                continue;
            }
            // A live bombardment or a permitted landing interception has
            // already been claimed by the planners that run before us.
            fresh.push(s);
        }
        fleet.retain(|s| !orders.held(s.id));
        for id in released {
            state.orders.remove(&id);
        }
        // A station is local to a formation, not the entire ocean.
        // Never recall a ship on the opposite coast to the oldest wait.
        let mut reserves = fresh;
        while !reserves.is_empty() {
            let first = reserves
                .iter()
                .filter_map(|s| {
                    state.orders.get(&s.id).filter(|o| {
                        o.kind == WAIT_FOR_FLEET
                            && distance_sq(s.cell, decode_cell_key(o.target)) <= 24 * 24
                    }).map(|o| LastOrder {
                        frame: state.naval_muster.get(&s.id).copied().unwrap_or(o.frame),
                        ..*o
                    })
                })
                .min_by_key(|o| (o.frame, o.target));
            // Keep the same station as reinforcements arrive. Start with the
            // largest existing group, even when it is far from any port.
            let near = |cell, at| distance_sq(cell, at) <= 8 * 8;
            let station = first
                .map(|o| decode_cell_key(o.target))
                .filter(|&c| here(c))
                .unwrap_or_else(|| {
                    reserves
                        .iter()
                        .min_by_key(|s| {
                            (
                                std::cmp::Reverse(
                                    reserves.iter().filter(|u| near(u.cell, s.cell)).count(),
                                ),
                                s.id,
                            )
                        })
                        .unwrap()
                        .cell
                });
            let (mut fresh, others): (Vec<_>, Vec<_>) = reserves
                .into_iter()
                .partition(|s| distance_sq(station, s.cell) <= 24 * 24);
            reserves = others;
            // Small detachments already deployed can continue a live mission
            // instead of waiting indefinitely for arrivals at the far coast.
            if fresh.len() < 3
                && !view.own.iter().any(|u| {
                    distance_sq(u.cell, station) <= 24 * 24
                        && profiles.get(u.type_id).is_some_and(|p| p.naval_factory)
                })
            {
                for s in fresh {
                    state.naval_muster.remove(&s.id);
                    if state
                        .orders
                        .get(&s.id)
                        .is_some_and(|o| o.kind == WAIT_FOR_FLEET)
                    {
                        state.orders.remove(&s.id);
                    }
                }
                continue;
            }
            let arrived = fresh.iter().filter(|s| near(s.cell, station)).count();
            let desired = wave_size(opposition.len(), funded);
            let urgent = view.contacts().any(|e| {
                e.kind == Kind::Naval
                    && here(e.cell)
                    && counterbattery::urgency(e, view, profiles) >= 2
            });
            let limit = if funded { MAX_WAIT * 2 } else { MAX_WAIT };
            // A local shot or course correction replaces LastOrder. It
            // must not restart the clock for the ships still at this port.
            let oldest = fresh
                .iter()
                .filter(|s| near(s.cell, station))
                .filter_map(|s| state.naval_muster.get(&s.id).copied())
                .chain(first.map(|o| o.frame))
                .min();
            let expired = oldest.is_some_and(|start| view.frame.saturating_sub(start) >= limit);
            // A live coastal emergency and an uncontested sea still allow
            // independent missions. An expired timer cannot launch lone ships.
            let contested = opposition.iter().any(|e| {
                profiles.get(e.type_id).is_some_and(|target| {
                    fresh.iter().any(|s| {
                        profiles
                            .get(s.type_id)
                            .is_some_and(|p| counterbattery::hunter(p, target))
                    })
                })
            });
            // On a quiet sea give the next launch time to join the first.
            // A momentary loss of sight is not a signal to disperse.
            let quiet_release = !contested
                && (arrived >= desired
                    || (!funded && first.is_none())
                    || first.is_some_and(|o| view.frame.saturating_sub(o.frame) >= MAX_WAIT / 2));
            if urgent || quiet_release {
                for s in &fresh {
                    if quiet_release {
                        state.naval_muster.remove(&s.id);
                    }
                    if state
                        .orders
                        .get(&s.id)
                        .is_some_and(|o| o.kind == WAIT_FOR_FLEET)
                    {
                        state.orders.remove(&s.id);
                    }
                }
                continue;
            }
            if arrived >= desired || expired {
                // Do not hand a ready wave straight back to unrelated patrol
                // and bombardment objectives before it leaves the station.
                let group: Vec<_> = fresh
                    .iter()
                    .copied()
                    .filter(|s| near(s.cell, station))
                    .collect();
                let attacks = |s: &Own, e: &Seen| {
                    profiles
                        .get(s.type_id)
                        .zip(profiles.get(e.type_id))
                        .is_some_and(|(gun, target)| {
                            counterbattery::hunter(gun, target)
                                && naval_firing_position(sim, rules, view, profiles, s, gun, e).is_some()
                        })
                };
                if let Some(e) = opposition
                    .iter()
                    .copied()
                    .filter(|e| {
                        let ready = group.iter().filter(|s| attacks(s, e)).count();
                        let opposition_here = opposition
                            .iter()
                            .filter(|other| distance_sq(e.cell, other.cell) <= 12 * 12)
                            .count();
                        if ready >= 3 {
                            return ready >= group.len().div_ceil(2)
                                && ready >= opposition_here.min(desired);
                        }
                        // Never peel a pair off a larger formation. Only
                        // release a small reserve against a weaker patrol.
                        if !expired || ready != group.len() || ready == 0 || ready < opposition_here
                        {
                            return false;
                        }
                        let mut enemy = Force::default();
                        for other in opposition
                            .iter()
                            .filter(|o| distance_sq(e.cell, o.cell) <= 12 * 12)
                        {
                            if let Some(p) = profiles.get(other.type_id) {
                                enemy.add(other.type_id, p, other.hp);
                            }
                        }
                        ratio(&force_of(&group, profiles), &enemy, profiles) >= 100
                    })
                    .min_by_key(|e| (distance_sq(station, e.cell), e.hp, e.id))
                {
                    let wave: Vec<_> = group.into_iter().filter(|s| attacks(s, e)).collect();
                    if wave.len() < 3 {
                        // Recheck the odds on every scan instead of
                        // committing a lone hunter after its target shifts.
                        for s in wave {
                            let gun = profiles.get(s.type_id).unwrap();
                            let Some(at) = naval_firing_position(sim, rules, view, profiles, s, gun, e) else {
                                continue;
                            };
                            if at == e.cell || contacts::in_range(strikes::selected_weapon(sim, rules, s, e), s, e) {
                                orders.attack(state, &[s], e);
                            } else {
                                orders.move_to_exact(state, s, at);
                            }
                            orders.hold(s.id);
                        }
                    } else {
                        sail(
                            sim,
                            rules,
                            view,
                            profiles,
                            state,
                            orders,
                            &wave,
                            NavalWave {
                                ships: wave.iter().map(|u| u.id).collect(),
                                started: view.frame,
                                target: e.id,
                                stations: BTreeMap::new(),
                            },
                        );
                    }
                    fleet.retain(|u| !orders.held(u.id));
                }
            }
            // An outmatched pair guards the approach to its own port.
            // Anchor the patrol to the port, not to the moving ships, so
            // each scan cannot walk the patrol into the opposing fleet.
            if expired && arrived == fresh.len() {
                let port = view
                    .own
                    .iter()
                    .filter(|u| {
                        profiles.get(u.type_id).is_some_and(|p| p.naval_factory)
                            && distance_sq(u.cell, station) <= 24 * 24
                    })
                    .min_by_key(|u| (distance_sq(u.cell, station), u.id));
                let mut posts = BTreeSet::new();
                for &s in &fresh {
                    if orders.held(s.id) {
                        continue;
                    }
                    if state
                        .orders
                        .get(&s.id)
                        .is_some_and(|o| o.kind == WAIT_FOR_FLEET)
                    {
                        state.orders.remove(&s.id);
                    }
                    // Leave full waves without a safe approach available
                    // for other objectives. Never stop a live local shot.
                    if fresh.len() >= 3 || s.mission == Some(MissionType::Attack) {
                        continue;
                    }
                    let Some(port) = port else { continue };
                    let gun = profiles.get(s.type_id).unwrap();
                    let Some(enemy) = opposition
                        .iter()
                        .min_by_key(|e| (distance_sq(port.cell, e.cell), e.id))
                    else {
                        continue;
                    };
                    let watch = toward(port.cell, enemy.cell, 12);
                    if let Some(post) = strikes::firing_water(s.cell, watch, 3, |c| {
                        !posts.contains(&c)
                            && here(c)
                            && !strikes::shore_blocked(view, profiles, gun, s.cell, c)
                            && opposition.iter().all(|e| {
                                profiles.get(e.type_id).is_none_or(|p| {
                                    p.rate_vs(gun) <= 0
                                        || distance_sq(e.cell, c)
                                            > (p.ground_range.clamp(1, 24) + 2).pow(2)
                                })
                            })
                    }) {
                        posts.insert(post);
                        if distance_sq(s.cell, post) > 4 {
                            orders.move_to_exact(state, s, post);
                        }
                        orders.hold(s.id);
                    }
                }
                fleet.retain(|s| !orders.held(s.id));
                continue;
            }
            // Only released ships leave the reserve. Distant reinforcements
            // and hulls that cannot hit this target wait for a compatible wave.
            fresh.retain(|s| !orders.held(s.id));
            let mut occupied: BTreeSet<_> = view
                .own
                .iter()
                .filter(|u| u.kind == Kind::Naval)
                .map(|s| s.cell)
                .collect();
            for &s in &fresh {
                let old = state
                    .orders
                    .get(&s.id)
                    .filter(|o| o.kind == WAIT_FOR_FLEET)
                    .copied();
                let moving = s.mission == Some(MissionType::Move);
                let departing = moving
                    && sim.entities().get(s.id).is_some_and(|unit| {
                        use crate::sim::components::NavTargetRef;
                        match unit.navigation.nav_com() {
                            Some(NavTargetRef::Cell { rx, ry }) => !near((rx, ry), station),
                            Some(NavTargetRef::Object { .. }) => true,
                            _ => false,
                        }
                    });
                if !near(s.cell, station) && (!moving || old.is_none() || departing) {
                    let taken = strikes::claimed_water(sim, view, profiles, orders, s);
                    let Some(dest) = strikes::firing_water(s.cell, station, 5, |c| {
                        !occupied.contains(&c) && !taken.contains(&c)
                            && here(c)
                            && profiles.get(s.type_id).is_some_and(|p| {
                                !strikes::shore_blocked(view, profiles, p, s.cell, c)
                            })
                    }) else {
                        state.naval_muster.remove(&s.id);
                        if old.is_some() {
                            state.orders.remove(&s.id);
                        }
                        continue;
                    };
                    occupied.insert(dest);
                    orders.move_to_exact(state, s, dest);
                } else if near(s.cell, station)
                    && (departing
                        || matches!(
                            s.mission,
                            Some(MissionType::Attack | MissionType::AttackMove)
                        ))
                {
                    orders.push([Command::Stop { entity_id: s.id }]);
                }
                // Preserve time already spent assembling. Backdating the
                // order itself makes a ship that just fought look idle.
                let frame = old.map_or(view.frame, |o| o.frame);
                state.naval_muster.entry(s.id).or_insert(frame);
                state.orders.insert(
                    s.id,
                    LastOrder { kind: WAIT_FOR_FLEET, target: cell_key(station), frame },
                );
                orders.hold(s.id);
            }
            fleet.retain(|s| !orders.held(s.id));
        }
    }
}

pub(crate) fn wave_size(threats: usize, funded: bool) -> usize {
    if funded {
        (threats + 2).clamp(6, 12)
    } else {
        (threats + 1).clamp(4, 8)
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn pairs_wait_at_port_but_a_wave_or_local_alarm_sails() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        96,
        (20..80).flat_map(|x| (20..80).map(move |y| (x, y))),
    );
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |name| sim.interner().get(name).unwrap();
    let yard = Own {
        kind: Kind::Building,
        type_id: key("YAYARD"),
        ..engineer_at(1, (30, 30))
    };
    let mut ships: Vec<_> = (2..6)
        .map(|id| Own {
            kind: Kind::Naval,
            type_id: key("BSUB"),
            mission: Some(MissionType::Guard),
            ..engineer_at(id, (32, 30))
        })
        .collect();
    let mut view = huts_view(90, vec![yard], vec![]);
    view.seen = (10..13)
        .map(|id| Seen {
            id,
            type_id: key("SUB"),
            kind: Kind::Naval,
            owner: key("Russians"),
            hp: 500,
            cell: (68, 63),
            cargo: vec![],
            invulnerable: false,
            on_bridge: false,
        })
        .collect();
    for name in ["DRED", "CARRIER"] {
        let platform = Own {
            type_id: key(name),
            ..ships[0].clone()
        };
        let mut fleet = vec![&platform];
        let mut isolated = ArmyState::default();
        let mut orders = Orders::new(view.owner, 90, 90);
        assemble(
            &sim,
            rules,
            &view,
            &profiles,
            &mut isolated,
            &mut orders,
            &mut fleet,
        );
        assert!(!orders.held(platform.id), "{name}");
        assert_eq!(fleet.len(), 1);
    }
    // A fresh group at the opposite shore must not get a port waypoint.
    let mut state = ArmyState::default();
    state.orders.insert(
        ships[0].id,
        LastOrder {
            frame: 45,
            target: cell_key(ships[0].cell),
            kind: WAIT_FOR_FLEET,
        },
    );
    let deployed: Vec<_> = ships
        .iter()
        .skip(1)
        .cloned()
        .map(|mut s| {
            s.cell = (28, 72);
            s
        })
        .collect();
    let mut detached: Vec<_> = deployed.iter().chain([&ships[0]]).collect();
    let mut orders = Orders::new(view.owner, 0, view.frame);
    assemble(
        &sim,
        rules,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &mut detached,
    );
    assert!(
        deployed
            .iter()
            .all(|s| decode_cell_key(state.orders[&s.id].target) == s.cell)
    );
    assert_eq!(
        decode_cell_key(state.orders[&ships[0].id].target),
        ships[0].cell
    );
    let mut state = ArmyState::default();
    ships[3].cell = (53, 30);
    let mut split: Vec<_> = ships.iter().collect();
    let mut orders = Orders::new(view.owner, 0, view.frame);
    assemble(
        &sim,
        rules,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &mut split,
    );
    assert!(split.is_empty());
    assert!(
        orders
            .groups()
            .iter()
            .flatten()
            .any(|o| matches!(o.payload, Command::Move { entity_id: 5, .. }))
    );
    ships[3].cell = (31, 31);
    // A late ship must not join an already departing group by itself.
    let mut late = ships[0].clone();
    late.id = 20;
    late.cell = (54, 30);
    late.mission = Some(MissionType::Move);
    let mut orders = Orders::new(view.owner, 0, view.frame);
    let mut reinforced: Vec<_> = ships.iter().chain([&late]).collect();
    assemble(
        &sim,
        rules,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &mut reinforced,
    );
    assert!(reinforced.is_empty());
    assert_eq!(state.orders[&late.id].kind, WAIT_FOR_FLEET);
    assert_eq!(state.naval_waves.len(), 1);
    let stations = state.naval_waves[0].stations.clone();
    assert_eq!(stations.len(), ships.len());
    assert_eq!(
        stations.values().copied().collect::<BTreeSet<_>>().len(),
        ships.len()
    );
    let original = ships.clone();
    for u in &mut ships {
        u.cell = stations[&u.id];
    }
    view.frame += 30;
    let mut ready: Vec<_> = ships.iter().chain([&late]).collect();
    let mut orders = Orders::new(view.owner, 0, view.frame);
    assemble(
        &sim,
        rules,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &mut ready,
    );
    assert!(ships.iter().all(|u| state.orders[&u.id].kind == ATTACK));
    assert!(state.naval_waves[0].stations.is_empty());
    // A kill and a local order change do not recall survivors to the late ship.
    let previous = state.naval_waves[0].target;
    let contacts = std::mem::take(&mut view.seen);
    view.frame += 30;
    let mut lost: Vec<_> = ships.iter().chain([&late]).collect();
    let mut orders = Orders::new(view.owner, 0, view.frame);
    assemble(
        &sim,
        rules,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &mut lost,
    );
    assert_eq!(state.naval_waves.len(), 1);
    assert!(ships.iter().all(|s| orders.held(s.id)));
    view.seen = contacts;
    view.seen.retain(|e| e.id != previous);
    state.orders.remove(&ships[0].id);
    view.frame += 30;
    let mut orders = Orders::new(view.owner, 0, view.frame);
    let mut retry: Vec<_> = ships.iter().chain([&late]).collect();
    assemble(
        &sim,
        rules,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &mut retry,
    );
    assert_ne!(state.naval_waves[0].target, previous);
    assert!(ships.iter().all(|u| state.orders[&u.id].kind == ATTACK));
    ships = original;
    state.naval_waves.clear();
    state.orders.clear();
    assert_eq!(wave_size(1, true), 6);
    assert_eq!(wave_size(11, true), 12);
    for (frame, size, x, expected) in [
        (90, 2, 68, 0),
        (110, 2, 68, 0),
        (120, 4, 68, 0),
        (180, 2, 68, 0),
        (210, 2, 33, 2),
        (300, 2, 68, 0),
        (3000, 2, 68, 0),
    ] {
        view.frame = frame;
        view.seen[0].cell = (x, x);
        let hidden = (frame == 110).then(|| std::mem::take(&mut view.seen));
        let mut orders = Orders::new(view.owner, 0, frame);
        let mut fleet: Vec<_> = ships.iter().take(size).collect();
        assemble(
            &sim,
            rules,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &mut fleet,
        );
        if let Some(seen) = hidden {
            view.seen = seen;
        }
        if frame == 120 {
            assert_eq!(state.naval_waves[0].stations.len(), 4);
        }
        assert_eq!(fleet.len(), expected, "frame {frame}");
        if frame == 3000 {
            assert!(ships[..2].iter().all(|s| state.orders[&s.id].kind == MOVE));
        }
    }

    // A local order replaced the wait. Do not make a pair wait another
    // minute when only one vulnerable ship is left.
    let rest = view.seen.split_off(1);
    view.seen[0].hp = 1;
    view.frame += 30;
    let mut orders = Orders::new(view.owner, 0, view.frame);
    let mut pair: Vec<_> = ships[..2].iter().collect();
    assemble(
        &sim,
        rules,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &mut pair,
    );
    assert!(
        ships[..2]
            .iter()
            .all(|s| state.orders[&s.id].kind == ATTACK)
    );
    view.seen[0].hp = 500;
    view.seen.extend(rest);
    state.naval_muster.clear();

    view.owner = sim.interner().get("Russians").unwrap();
    sim.houses_mut_for_test()
        .get_mut(&view.owner)
        .unwrap()
        .economy_mut_for_test()
        .set_credits_for_test(10_000);
    let opponents = std::mem::take(&mut view.seen);
    state.orders.clear();
    for (frame, expected) in [(3100, 0), (4400, 0), (4450, 2), (4480, 2), (4510, 0)] {
        if frame == 4400 {
            for s in &ships[..2] {
                state.orders.insert(s.id, LastOrder { kind: ATTACK, target: 999, frame: 4370 });
            }
        }
        view.frame = frame;
        if frame == 4510 {
            view.seen = opponents.clone();
        }
        let mut orders = Orders::new(view.owner, 0, frame);
        let mut fleet: Vec<_> = ships.iter().take(2).collect();
        assemble(
            &sim,
            rules,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &mut fleet,
        );
        assert_eq!(fleet.len(), expected, "funded sortie at {frame}");
        if frame == 4400 {
            for s in &ships[..2] {
                assert_eq!(state.naval_muster[&s.id], 3100);
                assert_eq!(state.orders[&s.id].kind, WAIT_FOR_FLEET);
                assert_eq!(state.orders[&s.id].frame, 4400);
            }
        }
        if frame == 4450 {
            for (ship, kind) in ships.iter_mut().zip([MOVE, ATTACK_MOVE]) {
                ship.mission = Some(MissionType::Move);
                state.orders.insert(
                    ship.id,
                    LastOrder {
                        kind,
                        target: cell_key((53, 57)),
                        frame,
                    },
                );
            }
        }
    }
}
