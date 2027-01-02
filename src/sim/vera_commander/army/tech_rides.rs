//! A spare vehicle can deliver an engineer to a distant tech building.
//! Reserve both units until the engineer actually leaves the passenger list.
use super::*;
use crate::sim::commander_state::TechRide;
type Cell = (u16, u16);

pub(crate) fn crosses(p: &Profile) -> bool {
    !p.no_manual_enter
        && !p.airport_bound
        && p.speed > 0
        && p.passengers > 0
        && (p.flies
            || matches!(
                p.zone,
                MovementZone::Amphibious
                    | MovementZone::AmphibiousCrusher
                    | MovementZone::AmphibiousDestroyer
            ))
}

fn safe(view: &View, cell: Cell) -> bool {
    !view.contacts().any(|e| {
        (e.kind.fights() || e.kind == Kind::Defense || !e.cargo.is_empty())
            && distance_sq(cell, e.cell) <= 100
    })
}

fn priority(sim: &Simulation, rules: &RuleSet, owner: InternedId, id: u64) -> Option<u8> {
    let site = sim.interner().object_type_in_category(
        sim.entities().get(id)?.type_ref(),
        crate::rules::object_type::ObjectCategory::Building,
        rules,
    )?;
    if !site.needs_engineer {
        return None;
    }
    if crate::sim::superweapon::capture_grants_power(sim, rules, owner, site, |name| {
        crate::sim::commander_bridge::commander_takes_paradrop(rules, name)
    }) {
        Some(0)
    } else if site.produce_cash_amount > 0 && site.produce_cash_delay > 0 {
        Some(1)
    } else {
        None
    }
}

// A dry cell within a few tiles of the target can be on the wrong bank.
// Use the same access as the infantry guarding a captured site.
pub(in super::super) fn site_reach(
    sim: &Simulation,
    zone: MovementZone,
    site: Cell,
) -> Option<Reach> {
    let map = sim.zone_grid()?.map_for(zone)?;
    // An occupied foundation may have a valid but isolated zone of its
    // own. Count the accessible perimeter on each bank, never the center.
    if let Some(id)=sim.occupancy().first_building_on_layer(site.0,site.1,MovementLayer::Ground)
        && let Some(building)=sim.entities().get(id)
    {
        let mut adjacent=BTreeSet::new();
        for (x,y) in crate::sim::occupancy::entity_occupancy_cells(building) {
            for (dx,dy) in [(-1,0),(1,0),(0,-1),(0,1)] {
                let (Some(a),Some(b))=(x.checked_add_signed(dx),y.checked_add_signed(dy)) else {continue};
                if sim.occupancy().first_building_on_layer(a,b,MovementLayer::Ground).is_none() {
                    adjacent.insert((a,b));
                }
            }
        }
        let mut banks=BTreeMap::new();
        for (a,b) in adjacent {
            let id=map.zone_at(a,b,MovementLayer::Ground);
            if id!=ZONE_INVALID {*banks.entry(id).or_insert(0usize)+=1;}
        }
        if let Some((bank,_))=banks.into_iter().max_by_key(|&(_,n)|n) {
            return Some(Reach::new(zone,bank));
        }
    }
    let component = crate::sim::commander_bridge::income_post_access(map, site)?;
    Some(Reach::new(zone, component))
}

pub(super) fn can_walk_to_site(
    sim: &Simulation,
    profiles: &Profiles,
    engineer: &Own,
    cell: Cell,
) -> bool {
    sim.zone_grid().is_none()
        || reach_of(sim, profiles, engineer)
            .is_some_and(|foot| site_reach(sim, foot.zone(), cell) == Some(foot))
}

// A walking engineer on the target bank gets first refusal. Being close
// on the opposite side of a narrow channel is not sufficient.
fn local_engineer(sim: &Simulation, view: &View, state: &ArmyState, id: u64, cell: Cell) -> bool {
    view.own.iter().any(|u| {
        u.kind == Kind::Engineer
            && !u.in_team
            && !u.docked
            && !insertion::reserved(state, u.id)
            && !state.boarding.contains_key(&u.id)
            && state.hut_trips.get(&u.id).is_none_or(|t| t.hut == id)
            && distance_sq(u.cell, cell) < 100
            && reach_at(sim, MovementZone::Infantry, u.cell)
                .is_some_and(|r| site_reach(sim, r.zone(), cell) == Some(r))
    })
}

pub(crate) fn needs_crossing(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &ArmyState,
) -> bool {
    let Some(home) = infantry_reach_near(sim, view.base_center) else {
        return false;
    };
    view.tech.iter().any(|&(id, c)| {
        priority(sim, rules, view.owner, id).is_some()
            && safe(view, c)
            && !hut_given_up(state, id, view.frame)
            && site_reach(sim, home.zone(), c).is_some_and(|target| target != home)
            && !local_engineer(sim, view, state, id, c)
            && access::opening(sim, rules, view, home, c).is_none()
            && reach::site_hut(sim, view, state, home, c).is_none()
    })
}

// Return true only when a naval yard can add a missing ride.
// Check the same seats before buying a transport as we do before boarding.
// A smaller or restricted transport can be first in a custom build list.
#[allow(
    clippy::too_many_arguments,
    reason = "use the existing production roster and army survey"
)]
pub(crate) fn request_shuttle(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
    state: &ArmyState,
    factories: &super::super::production::Factories,
    situation: &mut super::super::production::Situation,
) -> bool {
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    use super::super::supply;
    let shuttles = || {
        supply::supplied(sim, view, profiles, |_| true).filter(|&id| {
            profiles
                .get(id)
                .is_some_and(|p| p.kind == Kind::Transport && crosses(p))
        })
    };
    let mut riders = supply::supplied(sim, view, profiles, |u| {
        !insertion::reserved(state, u.id)
            && !state.boarding.contains_key(&u.id)
            && !state.hut_trips.contains_key(&u.id)
            && u.mission != Some(MissionType::Capture)
    })
    .filter(|&id| profiles.get(id).is_some_and(|p| p.kind == Kind::Engineer));
    let waiting = riders.next();
    if waiting
        .into_iter()
        .chain(riders)
        .any(|rider| shuttles().any(|carrier| accepts(sim, rules, carrier, rider)))
    {
        return false;
    }
    let Some(passenger) = waiting.or_else(|| {
        profiles
            .production_candidates(UnitChoiceKind::Infantry)
            .iter()
            .find_map(|&(_, id, index)| {
                if profiles.profile_at(index).kind != Kind::Engineer {
                    return None;
                }
                let ty = sim.interner().object_type(id, rules)?;
                roster.can_build(sim, rules, ty).then_some(id)
            })
    }) else {
        return false;
    };
    let carries = |id| accepts(sim, rules, id, passenger);
    if shuttles().any(carries) {
        situation.wants_engineer |= waiting.is_none();
        return false;
    }
    // A combat drop, a replacement yard or an MCV crossing takes priority.
    if situation.transports_wanted > 0
        || situation.lift_wanted
        || situation.wants_mcv
        || situation.save_for_mcv
    {
        return false;
    }
    for (kind, count) in [
        (UnitChoiceKind::NavalUnit, factories.naval_yards),
        (UnitChoiceKind::Unit, factories.war_factories),
        (UnitChoiceKind::Aircraft, factories.airfields),
    ] {
        if count == 0 {
            continue;
        }
        for &(_, id, index) in profiles.production_candidates(kind) {
            let p = profiles.profile_at(index);
            if p.kind != Kind::Transport || !crosses(p) || !carries(id) {
                continue;
            }
            let Some(ty) = sim.interner().object_type(id, rules) else {
                continue;
            };
            if !roster.can_build(sim, rules, ty) {
                continue;
            }
            situation.tech_shuttle = Some(id);
            if p.flies {
                situation.lift_wanted = true;
            } else {
                situation.ferry = true;
                situation.transports_wanted = 1;
            }
            return false;
        }
    }
    // A yard cannot unlock another country's craft or a disabled type.
    // Check eligibility without requiring the very factory being planned.
    if factories.naval_yards > 0 {
        return false;
    }
    let Some(house) = sim.houses().get(&view.owner) else {
        return false;
    };
    let country = crate::sim::ai_buildable::CountryBuildMasks::for_country(
        rules,
        sim.interner().resolve(house.house_type_id()),
    );
    let options = sim.session().game_options();
    profiles
        .production_candidates(UnitChoiceKind::NavalUnit)
        .iter()
        .any(|&(_, id, index)| {
            let p = profiles.profile_at(index);
            if p.kind != Kind::Transport || !crosses(p) || !carries(id) {
                return false;
            }
            let Some(ty) = sim.interner().object_type(id, rules) else {
                return false;
            };
            (0..=house.tech_level()).contains(&sim.type_tech_levels().get(ty))
                && !options.bans.bans_type(ty)
                && crate::sim::ai_buildable::candidate_allowed(
                    ty,
                    country,
                    house.side_index(),
                    options.super_weapons,
                    rules,
                )
        })
}

fn landing(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    car: &Own,
    goal: Cell,
) -> Option<Cell> {
    let side = site_reach(sim, MovementZone::Infantry, goal)?;
    landing_near(sim, view, profiles, car, (goal, side), None, None)
}

fn landing_near(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    car: &Own,
    (goal, side): (Cell, Reach),
    preferred: Option<Cell>,
    blocked: Option<Cell>,
) -> Option<Cell> {
    let road = reach_of(sim, profiles, car);
    let flying = profiles.get(car.type_id)?.flies;
    // Stop on dry land from which a passenger can actually walk to the door.
    let nearby = (3i16..=6)
        .flat_map(|r| {
            [
                (-r, 0),
                (0, -r),
                (r, 0),
                (0, r),
                (-r, -r),
                (r, r),
                (r, -r),
                (-r, r),
            ]
        })
        .filter_map(|(x, y)| Some((goal.0.checked_add_signed(x)?, goal.1.checked_add_signed(y)?)));
    let usable = |c: Cell| {
        (flying || road.is_some_and(|r| reaches(sim, r, c, 0)))
            && reach_at(sim, MovementZone::Normal, c).is_some()
            && reach_at(sim, MovementZone::Infantry, c) == Some(side)
            && !view
                .own
                .iter()
                .any(|u| u.kind.building() && distance_sq(u.cell, c) <= 4)
            && safe(view, c)
    };
    preferred
        .into_iter()
        .chain(nearby)
        .find(|&c| blocked.is_none_or(|old| distance_sq(c, old) > 4) && usable(c))
        // A temporary obstruction can clear even if this small patch of
        // ground has no other landing. Recheck safety before trying again.
        .or_else(|| {
            blocked.filter(|&c| c == goal && car.mission != Some(MissionType::Unload) && usable(c))
        })
}

// Remember a home unload separately from a move. A ramp can remain open
// with a passenger inside if all exits were blocked after arrival.
const RETURN_UNLOAD: u8 = 31;

// A broken bridge can cut off a ground carrier after boarding. A busy
// ramp or nearby enemy alone is no reason to abandon the home bank.
fn stranded_on_land(
    sim: &Simulation,
    profiles: &Profiles,
    car: &Own,
    home: Cell,
    bank: Reach,
) -> bool {
    let Some(profile) = profiles.get(car.type_id) else {
        return false;
    };
    if profile.flies || crosses(profile) {
        return false;
    }
    let Some(road) = reach_of(sim, profiles, car) else {
        return false;
    };
    let Some(grid) = sim.zone_grid() else {
        return false;
    };
    let (Some(drive), Some(walk)) = (grid.map_for(road.zone()), grid.map_for(bank.zone())) else {
        return false;
    };
    // Look throughout the return area, including places currently
    // unsafe or occupied. Only terrain should rule out the way home.
    !(-8i16..=8).any(|dx| {
        let Some(x) = home.0.checked_add_signed(dx) else {
            return false;
        };
        (-8i16..=8).any(|dy| {
            home.1.checked_add_signed(dy).is_some_and(|y| {
                drive.zone_at(x, y, MovementLayer::Ground) == road.component()
                    && walk.zone_at(x, y, MovementLayer::Ground) == bank.component()
            })
        })
    })
}

pub(super) fn return_passenger(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    car: &Own,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    overdue: bool,
) {
    let home = view.base_center;
    let last = state.orders.get(&car.id).copied();
    let waiting = last.filter(|o| o.kind == RETURN_UNLOAD);
    if waiting.is_some_and(|o| view.frame.saturating_sub(o.frame) < 300) {
        return;
    }
    let foot = reach_at(sim, MovementZone::Infantry, car.cell);
    let home_bank = infantry_reach_near(sim, home);
    let local = overdue
        && foot.is_some()
        && foot != home_bank
        && home_bank.is_some_and(|bank| stranded_on_land(sim, profiles, car, home, bank));
    let (goal, side) = if local {
        (car.cell, foot)
    } else {
        (home, home_bank)
    };
    // Keep a replacement destination while approaching it. Re-evaluate
    // terrain, walking access and threats on every decision.
    let previous = last
        .filter(|o| o.kind == MOVE)
        .map(|o| decode_cell_key(o.target))
        .filter(|&cell| distance_sq(cell, goal) <= 72)
        .filter(|&cell| !local || reach_at(sim, MovementZone::Infantry, cell) == foot);
    let next = side.and_then(|side| {
        landing_near(
            sim,
            view,
            profiles,
            car,
            (goal, side),
            previous.or_else(|| local.then_some(car.cell)),
            waiting.map(|_| car.cell),
        )
    });
    let point = next.unwrap_or(goal);
    let unload = if local {
        // The fallback must itself be safe, dry and clear of buildings.
        next == Some(car.cell)
    } else {
        let ashore = reach_at(sim, MovementZone::Normal, car.cell).is_some()
            && foot.is_some()
            && foot == home_bank;
        let near = overdue
            && distance_sq(car.cell, home) <= 64
            && (car.mission != Some(MissionType::Move) || previous.is_none());
        ashore
            && (distance_sq(car.cell, point) <= 4
                || (near && (waiting.is_none() || next.is_none())))
    };
    if unload {
        if car.mission != Some(MissionType::Unload) {
            orders.unload(car.id);
        }
        state.orders.insert(
            car.id,
            LastOrder {
                kind: RETURN_UNLOAD,
                target: cell_key(car.cell),
                frame: view.frame,
            },
        );
    } else {
        orders.move_to_exact(state, car, point);
    }
}

// A vehicle can itself be a passenger. It can also be on its way
// into a repair depot before the depot establishes radio contact.
pub(super) fn committed_to_trip(view: &View, state: &ArmyState, unit: &Own) -> bool {
    matches!(unit.mission, Some(MissionType::Enter | MissionType::Unload))
        || state.orders.get(&unit.id).is_some_and(|last| {
            last.kind == ENTER
                && view.frame.saturating_sub(last.frame) < 900
                && view.unit(last.target).is_some()
        })
        || state
            .trips
            .iter()
            .any(|t| t.transport == unit.id || t.passengers.contains(&unit.id))
        || state
            .drops
            .iter()
            .any(|d| d.lift == unit.id || d.passengers.contains(&unit.id))
}

/// Neither a ride to a derrick nor an offensive raid should take
/// the engineer needed at a reachable site that grants a power.
pub(super) fn preferred_power(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &ArmyState,
    eng: &Own,
    foot: Reach,
) -> Option<u64> {
    view.tech
        .iter()
        .filter(|&&(id, cell)| {
            super::super::prefers_tech_power(
                sim,
                rules,
                view.owner,
                id,
                distance_sq(eng.cell, cell),
            ) && state
                .tech_ride
                .is_none_or(|ride| ride.returning || ride.target != id)
                && !hut_given_up(state, id, view.frame)
                && !state.hut_trips.values().any(|trip| trip.hut == id)
                && site_reach(sim, foot.zone(), cell) == Some(foot)
                && super::super::safe_for_engineer(view, true, cell)
        })
        .min_by_key(|&&(id, cell)| {
            (
                view.contact(id)
                    .is_some_and(|e| view.enemies.contains(&e.owner)),
                distance_sq(eng.cell, cell),
                id,
            )
        })
        .map(|&(id, _)| id)
}

// Test the empty hull. A passenger can temporarily turn the weapon into
// a repair tool. Only fire after the passenger is physically outside.
fn ground_car(p: &Profile) -> bool {
    matches!(p.kind, Kind::Vehicle | Kind::Transport)
        && !p.flies
        && !p.naval
        && p.speed > 0
        && p.passengers > 0
        && !p.no_manual_enter
        && (!p.open_topped || p.gunner)
}

fn air_risk(v: &View, ps: &Profiles) -> bool {
    v.contacts().any(|e| e.hp > 0 && ps.get(e.type_id).is_some_and(|p|
        p.flies && p.hits_ground() && p.hits_land))
}

// Start planning at the first known aircraft factory. The escort is
// only detached once an actual ground-strike aircraft is present.
fn expect_air(v: &View, ps: &Profiles) -> bool {
    air_risk(v, ps) || v.contacts().any(|e| e.hp > 0 && ps.get(e.type_id).is_some_and(|p|
        p.factory == Some(crate::rules::object_type::FactoryType::AircraftType)))
}

// Use the same threshold when ordering a vehicle and when boarding.
// At long distance a ride saves time even before enemy aircraft arrive.
fn road_trip(distance: i32, power: bool, air: bool) -> bool {
    distance >= 35 * 35 || (power && air && distance > 18 * 18)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn reserve_a_vehicle_for_the_same_trip_the_engineer_will_take() {
    assert!(!road_trip(17 * 17, true, true));
    assert!(!road_trip(25 * 25, true, false));
    assert!(road_trip(25 * 25, true, true));
    assert!(!road_trip(25 * 25, false, true));
    assert!(road_trip(40 * 40, true, false));
}

// Reserve one fast carrier for the trip. Its empty weapon may be the
// only air cover available between unloading and capture.
pub(in super::super) fn power_car(
    sim: &Simulation, rules: &RuleSet, v: &View, ps: &Profiles, state: &ArmyState,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
) -> Option<InternedId> {
    use super::super::supply;
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    if state.tech_ride.is_some() { return None; }
    let air = expect_air(v, ps);
    let foot = infantry_reach_near(sim,v.base_center)?;
    let site = v.tech.iter().filter(|&&(id,cell)| {
        let d = distance_sq(v.base_center,cell);
        road_trip(d, true, air) && super::super::prefers_tech_power(sim,rules,v.owner,id,d)
            && safe(v,cell) && !hut_given_up(state,id,v.frame)
            && !state.hut_trips.values().any(|t| t.hut==id)
            && (site_reach(sim,foot.zone(),cell)==Some(foot)
                || access::opening(sim,rules,v,foot,cell).is_some())
    }).min_by_key(|&&(id,c)| (distance_sq(v.base_center,c),id))?.1;
    let eng = v.own.iter().find(|u| u.kind==Kind::Engineer && !u.in_team
        && !committed_to_trip(v,state,u) && !insertion::reserved(state,u.id)
        && !state.boarding.contains_key(&u.id) && distance_sq(u.cell,v.base_center)<=18*18)
        .map(|u|u.type_id).or_else(||supply::pending(sim,v)
            .find(|&id|ps.get(id).is_some_and(|p| p.kind==Kind::Engineer)))
        .or_else(||ps.production_candidates(UnitChoiceKind::Infantry).iter().find_map(|&(_,id,idx)|{
            (air && ps.profile_at(idx).kind==Kind::Engineer
                && roster.can_build(sim,rules,sim.interner().object_type(id,rules)?)).then_some(id)
        }))?;
    let fits = |id| ps.get(id).is_some_and(ground_car) && accepts(sim,rules,id,eng);
    if supply::pending(sim,v).any(fits) || v.own.iter().any(|u| fits(u.type_id)
        && u.passengers==0 && !committed_to_trip(v,state,u) && !insertion::reserved(state,u.id)
        && !state.boarding.values().any(|&(to,_)|to==u.id)
        && unit_reaches(sim,ps,u,site,6)) {return None;}
    let wall = access::opening(sim,rules,v,foot,site);
    ps.production_candidates(UnitChoiceKind::Unit).iter().filter_map(|&(_,id,idx)|{
        let p=ps.profile_at(idx);
        if !fits(id) || !p.hits_air() {return None;}
        let obj=sim.interner().object_type(id,rules)?;
        if super::super::national::skip(rules,obj,p) || !roster.can_build(sim,rules,obj)
            || wall.is_some_and(|at|!armed_car(p) && !(obj.crusher
                && access::barrier(sim,rules,v.owner,at).is_some_and(|flags|
                    flags.crushable || obj.movement_zone==MovementZone::CrusherAll))) {
            return None;
        }
        let road=zone_cell(sim,p.zone,v.base_center).and_then(|at|reach_at(sim,p.zone,at))?;
        reaches(sim,road,site,6).then_some((sim.cost_of(v.owner,obj,rules),id))
    }).min_by_key(|x|x.0).map(|x|x.1)
}

fn armed_car(p: &Profile) -> bool {
    p.bridge_blow > 0 && p.hits_land && !p.only_submerged && p.ground_range > p.splash + 2
}

pub(in super::super) fn can_deliver_through_wall(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    ps: &Profiles,
    state: &ArmyState,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
    site: Cell,
) -> bool {
    use super::super::supply;
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    if state.tech_ride.is_some() || !safe(view, site) {
        return false;
    }
    let Some(home) = infantry_reach_near(sim, view.base_center) else {
        return false;
    };
    let Some(at) = access::opening(sim, rules, view, home, site) else {
        return false;
    };
    if !safe(view, at) {
        return false;
    }
    let Some(flags) = access::barrier(sim, rules, view.owner, at) else {
        return false;
    };
    let ready = view
        .own
        .iter()
        .filter(|u| {
            supply::for_demand(sim, view, ps, u)
                && u.passengers == 0
                && distance_sq(u.cell, view.base_center) <= 25 * 25
                && !committed_to_trip(view, state, u)
                && !insertion::reserved(state, u.id)
                && !state.boarding.values().any(|&(to, _)| to == u.id)
                && !out_with_attack(state, u.id)
                && ps.get(u.type_id).is_some_and(ground_car)
                && outside_wall(sim, rules, view, ps, u, home, at).is_some()
        })
        .map(|u| u.type_id);
    // A queued vehicle has no position or rank yet. Recheck both at pickup.
    let queued = supply::pending(sim, view).filter(|&id| {
        ps.get(id).is_some_and(|p| {
            ground_car(p)
                && (armed_car(p)
                    || sim.interner().object_type(id, rules).is_some_and(|b| {
                        b.crusher
                            && (flags.crushable || b.movement_zone == MovementZone::CrusherAll)
                    }))
        })
    });
    ready.chain(queued).any(|car| {
        ps.production_candidates(UnitChoiceKind::Infantry)
            .iter()
            .any(|&(_, id, index)| {
                ps.profile_at(index).kind == Kind::Engineer
                    && accepts(sim, rules, car, id)
                    && sim
                        .interner()
                        .object_type(id, rules)
                        .is_some_and(|b| roster.can_build(sim, rules, b))
            })
    })
}

// On this bank, leave room for the passenger outside the blast radius.
// Use the actual ground route on both sides of the passenger door.
fn outside_wall(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    ps: &Profiles,
    car: &Own,
    foot: Reach,
    at: Cell,
) -> Option<Cell> {
    let p = ps.get(car.type_id)?;
    let crush = access::drive(sim, rules, ps, car, at).is_some();
    if !ground_car(p) || (!crush && !armed_car(p)) || !safe(view, at) {
        return None;
    }
    let road = reach_of(sim, ps, car)?;
    let radius = if crush {
        5
    } else {
        p.ground_range.min(7) as i16
    };
    let clear = |c: Cell| {
        reach_at(sim, foot.zone(), c) == Some(foot)
            && sim
                .occupancy()
                .first_building_on_layer(c.0, c.1, MovementLayer::Ground)
                .is_none()
    };
    (-radius..=radius)
        .flat_map(|dx| (-radius..=radius).map(move |dy| (dx, dy)))
        .filter_map(|(x, y)| Some((at.0.checked_add_signed(x)?, at.1.checked_add_signed(y)?)))
        .filter(|&c| {
            let d = distance_sq(at, c);
            d >= if crush { 9 } else { (p.splash + 3).pow(2) }
                && d <= i32::from(radius).pow(2)
                && reaches(sim, road, c, 0)
                && clear(c)
                && safe(view, c)
                && access::neighbours(c).all(clear)
        })
        .min_by_key(|&c| (distance_sq(view.base_center, c), c))
}

fn wait_for_rider(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    ps: &Profiles,
    state: &ArmyState,
    orders: &mut Orders<'_>,
) {
    use super::super::supply;
    let Some(rider) = supply::pending(sim, view)
        .find(|&id| ps.get(id).is_some_and(|p| p.kind == Kind::Engineer))
        .or_else(|| {
            view.own
                .iter()
                .find(|u| u.kind == Kind::Engineer && supply::leaving(sim, view, ps, u))
                .map(|u| u.type_id)
        })
    else {
        return;
    };
    let Some(foot) = infantry_reach_near(sim, view.base_center) else {
        return;
    };
    let Some(wall) = view
        .tech
        .iter()
        .filter(|&&(id, c)| safe(view, c) && !hut_given_up(state, id, view.frame))
        .find_map(|&(_, site)| access::opening(sim, rules, view, foot, site))
    else {
        return;
    };
    if let Some(car) = view
        .own
        .iter()
        .filter(|u| {
            u.passengers == 0
                && !orders.held(u.id)
                && distance_sq(u.cell, view.base_center) <= 18 * 18
                && oil_post::available(view, state, u)
                && ps.get(u.type_id).is_some_and(ground_car)
                && fits_type(sim, rules, u, rider)
                && outside_wall(sim, rules, view, ps, u, foot, wall).is_some()
        })
        .min_by_key(|u| distance_sq(u.cell, view.base_center))
    {
        orders.hold(car.id);
    }
}

fn plan(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &ArmyState,
    orders: &Orders<'_>,
) -> Option<TechRide> {
    let danger = expect_air(view, profiles);
    let mut best = None;
    for eng in view.own.iter().filter(|u| {
        u.kind == Kind::Engineer
            && !u.in_team
            && !u.docked
            && !committed_to_trip(view, state, u)
            && !orders.held(u.id)
            && !insertion::reserved(state, u.id)
            && !state.boarding.contains_key(&u.id)
            && !state.hut_trips.contains_key(&u.id)
            && u.mission != Some(MissionType::Capture)
    }) {
        let Some(foot) = reach_of(sim, profiles, eng) else {
            continue;
        };
        let preferred = preferred_power(sim, rules, view, state, eng, foot);
        for &(id, c) in &view.tech {
            if preferred.is_some_and(|best| best != id) {
                continue;
            }
            let walk = site_reach(sim, foot.zone(), c) == Some(foot);
            let dist = distance_sq(eng.cell, c);
            let rank = priority(sim, rules, view.owner, id);
            let breach = (!walk).then(|| access::opening(sim, rules, view, foot, c)).flatten();
            let by_road = walk || breach.is_some();
            if (!by_road && reach::site_hut(sim, view, state, foot, c).is_some())
                || (walk && !road_trip(dist, rank == Some(0), danger))
                || (!by_road && rank.is_none())
                || !safe(view, c)
                || hut_given_up(state, id, view.frame)
                || state.hut_trips.values().any(|t| t.hut == id)
                || local_engineer(sim, view, state, id, c)
            {
                continue;
            }
            for car in view.own.iter().filter(|u| {
                matches!(u.kind, Kind::Vehicle | Kind::Transport)
                    && !u.in_team
                    && !u.docked
                    && u.passengers == 0
                    && !orders.held(u.id)
                    && !insertion::reserved(state, u.id)
                    && !state.boarding.values().any(|&(to, _)| to == u.id)
                    && !committed_to_trip(view, state, u)
                    && !u.deployed
                    && !u.deploy_transitioning
                    && profiles
                        .get(u.type_id)
                        .is_some_and(|p| p.passengers > 0 && p.speed > 0)
                    && !out_with_attack(state, u.id)
                    && !state.wave.contains(&u.id)
                    && !state.guard.contains(&u.id)
                    && !state.hunt.as_ref().is_some_and(|h| h.units.contains(&u.id))
                    && !state.pickets.iter().any(|&(id, _)| id == u.id)
                    && !state.raiders.contains_key(&u.id)
                    && state.scout != Some(u.id)
                    && u.mission != Some(MissionType::Attack)
            }) {
                let Some(p) = profiles.get(car.type_id) else {
                    continue;
                };
                let pickup = distance_sq(eng.cell, car.cell);
                if p.no_manual_enter
                    || p.passengers < 1
                    || !fits(sim, rules, car, eng)
                    || (by_road && (pickup > 12 * 12 || p.flies || p.naval || p.speed <= 0))
                    || (!by_road && (car.kind != Kind::Transport || !crosses(p)))
                    || (!p.flies
                        && !reach_of(sim, profiles, car)
                            .is_some_and(|r| reaches(sim, r, eng.cell, 1)))
                    || match breach {
                        Some(at) => outside_wall(sim, rules, view, profiles, car, foot, at).is_none(),
                        None => landing(sim, view, profiles, car, c).is_none(),
                    }
                {
                    continue;
                }
                let shoot = breach.is_some_and(|at|access::drive(sim,rules,profiles,car,at).is_none());
                let key = (by_road, rank.unwrap_or(2), dist, shoot, danger && !p.hits_air(), pickup, car.id, eng.id, id);
                if best.is_none_or(|(k, _)| key < k) {
                    best = Some((
                        key,
                        TechRide {
                            carrier: car.id,
                            engineer: eng.id,
                            target: id,
                            since: view.frame,
                            loaded: false,
                            returning: false,
                        },
                    ));
                }
            }
        }
    }
    best.map(|(_, r)| r)
}

// A passenger can replace the carrier's anti-air weapon. Keep one
// unassigned escort with the ride when the loaded weapon cannot cover it.
fn cover_ride(
    sim: &Simulation, view: &View, ps: &Profiles, state: &mut ArmyState,
    orders: &mut Orders<'_>, car: &Own, site: Cell,
) {
    let Some(hull) = ps.get(car.type_id).filter(|p| ground_car(p)) else { return };
    let gun = car.cargo.first().filter(|_| hull.gunner)
        .and_then(|&id| ps.part(Part::Gunner(car.type_id, id)));
    if gun.unwrap_or(hull).hits_air() || !air_risk(view, ps) { return; }
    let guard = view.army().filter(|u| {
        u.id != car.id && u.kind == Kind::Vehicle && u.passengers == 0
            && !orders.held(u.id) && oil_post::available(view, state, u)
            && !matches!(u.mission, Some(MissionType::Attack | MissionType::Enter))
            && distance_sq(u.cell, car.cell) <= 20 * 20
            && ps.get(u.type_id).is_some_and(|p| p.hits_air() && p.speed > 0
                && !p.flies && !p.naval && u.hp * 2 > p.hp)
            && unit_reaches(sim, ps, u, site, 6)
    }).min_by_key(|u| (distance_sq(u.cell, car.cell), u.id));
    let Some(u) = guard else { return };
    let near = toward(site, view.base_center, 4);
    let Some(at) = reach_of(sim, ps, u).and_then(|r| reach_cell(sim, r, near, 4)) else { return };
    if distance_sq(u.cell, at) > 4 {
        orders.attack_move(state, &[u], at);
    }
    orders.hold(u.id);
}

pub(super) fn manage_tech_ride(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let Some(mut ride) = state
        .tech_ride
        .take()
        .or_else(|| plan(sim, rules, view, profiles, state, orders))
    else {
        wait_for_rider(sim, rules, view, profiles, state, orders);
        // Do not walk out of boarding range when an escort is already
        // being supplied. An engineer in the field keeps the current job.
        if let Some(foot) = infantry_reach_near(sim,view.base_center)
            && let Some(eng) = view.own.iter().find(|u|
                u.kind == Kind::Engineer && !u.in_team && !u.docked && !orders.held(u.id)
                && !state.hut_trips.contains_key(&u.id) && !state.boarding.contains_key(&u.id)
                && !insertion::reserved(state,u.id) && !committed_to_trip(view,state,u)
                && distance_sq(u.cell,view.base_center)<=12*12
                && preferred_power(sim, rules, view, state, u, foot).is_some_and(|id|
                    view.tech.iter().any(|&(site, at)| site == id &&
                        road_trip(distance_sq(u.cell, at), true, expect_air(view, profiles))))
                && sim.production().factories().holders_insertion_ordered().any(|(_, f)|
                    f.owner() == view.owner && f.object().is_some_and(|obj|
                        profiles.get(obj.type_id).is_some_and(|p| ground_car(p) && p.hits_air())
                        && accepts(sim, rules, obj.type_id, u.type_id))))
        {
            orders.hold(eng.id);
        }
        return;
    };
    let Some(car) = view.unit(ride.carrier).filter(|c| !c.in_team) else {
        return;
    };
    if orders.held(car.id) || orders.held(ride.engineer) {
        state.tech_ride = Some(ride);
        return;
    }
    let loaded = sim
        .entities()
        .get(car.id)
        .and_then(|e| e.passenger_role().cargo())
        .is_some_and(|cargo| cargo.passengers().contains(&ride.engineer));
    // Begin the sailing budget at pickup even when boarding took several turns.
    if loaded && !ride.loaded {
        ride.loaded = true;
        ride.since = view.frame;
    }
    let age = view.frame.saturating_sub(ride.since);
    let goal = view
        .tech
        .iter()
        .find(|t| t.0 == ride.target)
        .map(|t| t.1)
        .filter(|&c| !ride.returning && age < 1800 && safe(view, c));
    if loaded {
        let dest = goal.and_then(|c| {
            if let Some(foot) = infantry_reach_near(sim, view.base_center)
                && let Some(at) = access::opening(sim, rules, view, foot, c)
            {
                return outside_wall(sim, rules, view, profiles, car, foot, at);
            }
            landing(sim, view, profiles, car, c)
        });
        // A contested door or landing cell can disappear for a few
        // observations. Keep the passenger aboard at a safe pickup point
        // instead of immediately unloading and boarding the same pair.
        if !ride.returning
            && dest.is_none()
            && view.frame.saturating_sub(ride.since) < 300
            && safe(view, car.cell)
        {
            // Holding a reservation alone does not cancel an outbound move.
            if car.mission == Some(MissionType::Move) {
                orders.push([Command::Stop { entity_id: car.id }]);
                state.orders.remove(&car.id);
            }
            orders.hold(car.id);
            state.tech_ride = Some(ride);
            return;
        }
        if dest.is_none() && !ride.returning {
            ride.returning = true;
            if age >= 1800 && !hut_given_up(state, ride.target, view.frame) {
                state.hut_fails.push((ride.target, view.frame));
            }
        }
        if let Some(point) = dest {
            cover_ride(sim, view, profiles, state, orders, car, point);
            // Arrival tolerance must not permit an unload across the channel.
            let ashore = reach_at(sim, MovementZone::Normal, car.cell).is_some()
                && reach_at(sim, MovementZone::Infantry, car.cell)
                    .is_some_and(|r| reaches(sim, r, point, 0));
            if ashore && distance_sq(car.cell, point) <= 4 {
                if car.mission != Some(MissionType::Unload) {
                    orders.unload(car.id);
                }
            } else {
                orders.move_to_exact(state, car, point);
            }
        } else {
            return_passenger(sim, view, profiles, car, state, orders, age > 2400);
        }
    } else if let Some(eng) = view
        .unit(ride.engineer)
        .filter(|e| !e.in_team && !orders.held(e.id))
    {
        if ride.loaded {
            if let Some(c) = goal
                && let Some(foot) = reach_of(sim, profiles, eng)
                && let Some(at) = access::opening(sim, rules, view, foot, c)
                && let Some(p) = profiles.get(car.type_id).filter(|p| ground_car(p))
                && car.passengers == 0
                && safe(view, at)
                && safe(view, eng.cell)
                && distance_sq(eng.cell, at) <= 11 * 11
            {
                let run = access::planned_drive(sim, rules, profiles, state, car, at);
                if run.is_some() || (armed_car(p) && distance_sq(eng.cell, at) > (p.splash + 1).pow(2)) {
                    if car.mission != Some(MissionType::Unload) {
                        access::issue(state, orders, car, at, run);
                    }
                    orders.hold(eng.id);
                    orders.hold(car.id);
                    state.tech_ride = Some(ride);
                    return;
                }
            }
            if let Some(cell) = goal.filter(|&at| can_walk_to_site(sim, profiles, eng, at)) {
                orders.capture(state, eng, ride.target);
                state.hut_trips.insert(
                    eng.id,
                    HutTrip {
                        hut: ride.target,
                        cell,
                        since: view.frame,
                        nearest: distance_sq(eng.cell, cell),
                        nearer_at: view.frame,
                    },
                );
                orders.hold(eng.id);
            }
            let cover = goal.is_some_and(|at| distance_sq(at,eng.cell)<=12*12)
                && orders.held(eng.id) && air_risk(view,profiles)
                && profiles.get(car.type_id).is_some_and(|p| ground_car(p) && p.hits_air());
            if cover {
                orders.guard_area(state,car,eng.cell);
            } else {
                orders.move_to(state, &[car], view.base_center);
            }
            orders.hold(car.id);
            return;
        }
        let boarding = eng.mission == Some(MissionType::Enter)
            && state
                .orders
                .get(&eng.id)
                .is_some_and(|o| o.kind == ENTER && o.target == car.id);
        if car.passengers > 0 || view.frame.saturating_sub(ride.since) > 450 {
            if boarding {
                orders.push([Command::Stop { entity_id: eng.id }]);
                state.orders.remove(&eng.id);
                orders.hold(eng.id);
            }
            return;
        }
        if goal.is_none() {
            // The enter order can finish after the destination disappears.
            // Keep the pair reserved until the passenger list catches up.
            if boarding {
                orders.hold(eng.id);
                orders.hold(car.id);
                state.tech_ride = Some(ride);
            }
            return;
        }
        if distance_sq(eng.cell, car.cell) > 25 || !unit_reaches(sim, profiles, eng, car.cell, 1) {
            orders.move_to_exact(state, car, eng.cell);
        } else {
            orders.enter(state, &[eng], car.id);
        }
        orders.hold(eng.id);
    } else {
        return;
    }
    orders.hold(car.id);
    state.tech_ride = Some(ride);
}

#[cfg(all(test, tests_sim_commander))]
mod channel_tests;

#[cfg(all(test, tests_sim_commander))]
#[test]
fn remote_engineer_rides_cross_water_or_use_spare_ground_carriers() {
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    let rules=RuleSet::from_ini(&clear_ground_ini("[Water]\nFloat=100%\n[BuildingTypes]\n0=CAOILD\n[CAOILD]\nProduceCashAmount=10\nProduceCashDelay=30\nNeedsEngineer=yes\nStrength=1000\n[InfantryTypes]\n0=ENGINEER\n[ENGINEER]\nSize=1\nEngineer=yes\nStrength=60\nSpeed=4\n[VehicleTypes]\n0=FERRY\n1=FV\n2=HTK\n3=LIFT\n4=TINY\n[TINY]\nStrength=100\nSpeed=9\nPassengers=2\nSizeLimit=0.5\n[FERRY]\nStrength=300\nPassengers=12\nSizeLimit=6\nMovementZone=Amphibious\nSpeedType=Hover\nSpeed=7\n[FV]\nSizeLimit=1\nStrength=200\nPassengers=1\nSpeed=10\n[HTK]\nSizeLimit=1\nStrength=200\nPassengers=5\nSpeed=9\n[LIFT]\nSizeLimit=1\nStrength=200\nPassengers=5\nSpeed=10\nConsideredAircraft=yes\nJumpJet=yes\nMovementZone=Fly\n")).unwrap();
    for (name, island) in [
        ("FERRY", true),
        ("LIFT", true),
        ("FV", false),
        ("HTK", false),
    ] {
        let mut sim = rival_arena_with_size(&rules, 2, 64);
        if island {
            flood(&mut sim, &rules, 64, (0..64).map(|y| (32, y)));
        }
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        let eng = sim
            .spawn_object("ENGINEER", "Russians", 12, 30, 0, &rules)
            .unwrap();
        sim.spawn_object("TINY", "Russians", 13, 30, 0, &rules)
            .unwrap();
        let car = sim
            .spawn_object(name, "Russians", 14, 30, 0, &rules)
            .unwrap();
        let oil = sim
            .spawn_object("CAOILD", "Americans", 52, 30, 0, &rules)
            .unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        view.tech = vec![(oil, (52, 30))];
        view.base_center = (12, 30);
        let mut state = ArmyState::default();
        assert_eq!(needs_crossing(&sim, &rules, &view, &state), island);
        if island {
            // Proximity across the channel is not a walking route.
            view.tech[0].1 = (36, 30);
            view.own.iter_mut().find(|u| u.id == eng).unwrap().cell = (30, 30);
            assert!(needs_crossing(&sim, &rules, &view, &state));
            view.own.iter_mut().find(|u| u.id == eng).unwrap().cell = (38, 30);
            assert!(!needs_crossing(&sim, &rules, &view, &state));
            view.own.iter_mut().find(|u| u.id == eng).unwrap().cell = (12, 30);
            view.tech[0].1 = (52, 30);
        }
        let step = |sim: &Simulation, view: &View, state: &mut ArmyState| {
            let mut orders = Orders::new(owner, u64::from(view.frame), view.frame);
            manage_tech_ride(sim, &rules, view, &profiles, state, &mut orders);
            orders
                .into_groups()
                .into_iter()
                .flatten()
                .map(|e| e.payload)
                .collect::<Vec<_>>()
        };
        state.mode = Mode::Advance;
        state.far_flank = Some(Hunt {
            units: vec![car],
            ..Default::default()
        });
        assert!(step(&sim, &view, &mut state).is_empty());
        assert!(state.tech_ride.is_none());
        state.far_flank = None;
        state.mode = Mode::Gather;
        let mut reserved = Orders::new(owner, 0, view.frame);
        reserved.hold(car);
        manage_tech_ride(&sim, &rules, &view, &profiles, &mut state, &mut reserved);
        assert!(state.tech_ride.is_none());
        assert!(reserved.groups().is_empty());
        if island {
            let mut local = view.unit(eng).unwrap().clone();
            local.id = 900;
            local.cell = (48, 30);
            view.own.push(local);
            assert!(step(&sim, &view, &mut state).is_empty());
            assert!(state.tech_ride.is_none());
            assert!(!needs_crossing(&sim, &rules, &view, &state));
            for returning in [false, true] {
                let mut reserved = ArmyState {
                    tech_ride: Some(TechRide {
                        carrier: car,
                        engineer: eng,
                        target: oil,
                        since: view.frame,
                        loaded: true,
                        returning,
                    }),
                    ..Default::default()
                };
                let mut orders = Orders::new(owner, 0, view.frame);
                orders.hold(eng);
                orders.hold(car);
                bridges::engineers(
                    &sim,
                    &rules,
                    &profiles,
                    &view,
                    &BrainTuning {
                        next_gen: true,
                        ..Default::default()
                    },
                    &mut reserved,
                    &mut orders,
                    None,
                    None,
                    &Default::default(),
                    &mut Vec::new(),
                );
                assert_eq!(
                    reserved.hut_trips.get(&900).map(|t| t.hut),
                    returning.then_some(oil)
                );
            }
            view.own.pop();
        } else {
            state.trips.push(Trip {
                transport: 990,
                passengers: vec![car],
                leg: Leg::Boarding,
                frame: view.frame,
            });
            assert!(step(&sim, &view, &mut state).is_empty());
            assert!(state.tech_ride.is_none());
            state.trips.clear();
            let mut depot = view.unit(car).unwrap().clone();
            depot.id = 991;
            depot.cell = (18, 30);
            depot.kind = Kind::Building;
            depot.category = crate::map::entities::EntityCategory::Structure;
            view.own.push(depot);
            let patient = view.own.iter_mut().find(|u| u.id == car).unwrap();
            patient.hp = 50;
            patient.kind = Kind::Vehicle;
            patient.mission = Some(MissionType::Move);
            state.orders.insert(
                car,
                LastOrder {
                    kind: ENTER,
                    target: 991,
                    frame: view.frame,
                },
            );
            assert!(step(&sim, &view, &mut state).is_empty());
            assert!(state.tech_ride.is_none());
            assert_eq!(state.orders[&car].target, 991);
            state.orders.remove(&car);
            view.own.pop();
            let patient = view.own.iter_mut().find(|u| u.id == car).unwrap();
            patient.hp = 200;
            patient.mission = Some(MissionType::Guard);
        }
        let first = step(&sim, &view, &mut state);
        assert_eq!(
            state.tech_ride.as_ref().map(|r| r.carrier),
            Some(car),
            "skip incompatible transport"
        );
        assert!(
            state.tech_ride.is_some(),
            "{name} {first:?} {:?}",
            view.unit(car).map(|u| (
                u.kind,
                u.docked,
                profiles
                    .get(u.type_id)
                    .map(|p| (p.flies, p.passengers, p.no_manual_enter))
            ))
        );
        assert_eq!(state.orders[&eng].target, car);
        let planned = std::mem::take(&mut view.tech);
        view.own.iter_mut().find(|u| u.id == eng).unwrap().mission = Some(MissionType::Enter);
        let mut entering = Orders::new(owner, 100, 100);
        manage_tech_ride(&sim, &rules, &view, &profiles, &mut state, &mut entering);
        assert!(entering.held(eng) && entering.held(car));
        assert!(state.tech_ride.is_some_and(|r| !r.loaded));
        view.tech = planned;
        sim.entities_mut_for_test()
            .get_mut(car)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .set_passengers_for_test(vec![eng]);
        let mut busy = Orders::new(owner, 100, 100);
        busy.hold(car);
        manage_tech_ride(&sim, &rules, &view, &profiles, &mut state, &mut busy);
        assert!(state.tech_ride.is_some());
        let sites = std::mem::take(&mut view.tech);
        let pickup = view.frame;
        assert!(step(&sim, &view, &mut state).is_empty());
        assert!(state.tech_ride.is_some_and(|r| r.loaded));
        view.frame = pickup + 120;
        assert!(step(&sim, &view, &mut state).is_empty());
        let mut expired = state.clone();
        view.frame = pickup + 300;
        assert!(!step(&sim, &view, &mut expired).is_empty());
        assert!(expired.tech_ride.is_some_and(|r| r.returning));
        if island {
            let mut overdue = state.clone();
            view.frame = pickup + 2401;
            view.own.iter_mut().find(|u| u.id == car).unwrap().cell = (32, 30);
            let back = step(&sim, &view, &mut overdue);
            assert!(
                matches!(back.as_slice(),
                    [Command::Move { entity_id, target_rx, .. }] if *entity_id == car && *target_rx < 32
                ),
                "{name} {back:?}"
            );
            assert!(overdue.tech_ride.is_some_and(|r| r.returning && r.loaded));
            let crew = view.own.iter_mut().find(|u| u.id == car).unwrap();
            crew.cell = (14, 30);
            crew.mission = Some(MissionType::Guard);
            assert!(matches!(step(&sim,&view,&mut overdue).as_slice(),
                 [Command::UnloadPassengers{transport_id}] if *transport_id==car));
            view.own.iter_mut().find(|u| u.id == car).unwrap().mission = Some(MissionType::Unload);
            view.frame += 299;
            assert!(step(&sim, &view, &mut overdue).is_empty());
            view.frame += 1;
            assert!(matches!(step(&sim,&view,&mut overdue).as_slice(),
                 [Command::Move{entity_id,..}] if *entity_id==car));
            view.own.iter_mut().find(|u| u.id == car).unwrap().mission = Some(MissionType::Guard);
        }
        view.frame = pickup + 150;
        view.tech = sites;
        let next = step(&sim, &view, &mut state);
        let Command::Move {
            target_rx,
            target_ry,
            ..
        } = next[0]
        else {
            panic!("{next:?}")
        };
        assert!(target_rx > 32);
        let sites = std::mem::take(&mut view.tech);
        view.own.iter_mut().find(|u| u.id == car).unwrap().mission = Some(MissionType::Move);
        assert!(matches!(step(&sim, &view, &mut state)[0],
            Command::Stop { entity_id } if entity_id == car));
        assert!(!state.orders.contains_key(&car));
        view.tech = sites;
        assert!(matches!(
            step(&sim, &view, &mut state)[0],
            Command::Move { .. }
        ));

        let stopped = view.own.iter_mut().find(|u| u.id == car).unwrap();
        stopped.cell = (target_rx - 3, target_ry);
        stopped.mission = Some(MissionType::Guard);
        view.frame += 30;
        assert!(matches!(step(&sim, &view, &mut state).as_slice(),
            [Command::Move { target_rx: x, target_ry: y, .. }]
                if (*x, *y) == (target_rx, target_ry)));
        view.own.iter_mut().find(|u| u.id == car).unwrap().cell = (target_rx, target_ry);
        assert!(matches!(
            step(&sim, &view, &mut state)[0],
            Command::UnloadPassengers { .. }
        ));
        sim.entities_mut_for_test()
            .get_mut(car)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .set_passengers_for_test(vec![]);
        view.own.iter_mut().find(|u| u.id == eng).unwrap().cell = (target_rx, target_ry);
        step(&sim, &view, &mut state);
        assert_eq!(state.orders[&eng].target, oil);
        assert_eq!(state.hut_trips[&eng].hut, oil);
        assert!(state.tech_ride.is_none());
        // A target reappearing after the aborted ride cannot cause a capture
        // order from the wrong shore.
        let returned = step(&sim, &view, &mut expired);
        assert!(
            !returned
                .iter()
                .any(|c| matches!(c, Command::CaptureBuilding { .. }))
        );
        assert!(expired.tech_ride.is_none());
    }
}

pub(super) fn fits(sim: &Simulation, rules: &RuleSet, carrier: &Own, passenger: &Own) -> bool {
    accepts(sim, rules, carrier.type_id, passenger.type_id)
}

pub(super) fn fits_type(
    sim: &Simulation,
    rules: &RuleSet,
    carrier: &Own,
    passenger: InternedId,
) -> bool {
    accepts(sim, rules, carrier.type_id, passenger)
}

pub(super) fn accepts(sim: &Simulation, rules: &RuleSet, carrier: InternedId, passenger: InternedId) -> bool {
    use crate::sim::passenger::PassengerCargo;
    let Some(car) = sim.interner().object_type(carrier, rules) else {
        return false;
    };
    let Some(unit) = sim.interner().object_type(passenger, rules) else {
        return false;
    };
    if rules.ares_form() {
        if !car
            .techno_combat()
            .movement()
            .passenger_allowed(unit.category, &unit.id)
        {
            return false;
        }
        if !car.ares_passengers_by_size {
            return PassengerCargo::size_within_limit(unit.size, car.size_limit);
        }
    }
    PassengerCargo::size_fits_transport(0, unit.size, car.passengers, car.size_limit)
}

// Take the approach to a neutral power before the engineer has to cross
// it. Do not send the rest of the opening army after a lost race.
pub(super) fn secure_power(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, busy: &mut BTreeSet<u64>,
) {
    if view.frame > 2700 || !view.own.iter().any(|u|
        profiles.get(u.type_id).is_some_and(|p|p.construction_yard))
        || view.contacts().any(|e| e.kind.fights() && distance_sq(e.cell,view.base_center)<18*18)
    { return; }
    let Some((_,site)) = view.tech.iter().copied().filter(|&(id,cell)| {
        priority(sim,rules,view.owner,id)==Some(0) && !hut_given_up(state,id,view.frame)
            && view.contact(id).is_none()
            && !view.contacts().any(|e| e.kind==Kind::Defense && distance_sq(e.cell,cell)<=100)
            && view.contacts().filter(|e| e.kind.fights() && distance_sq(e.cell,cell)<=100).take(7).count()<7
    }).min_by_key(|&(id,c)|(distance_sq(view.base_center,c),id)) else {return};
    let mut escort=Vec::new();
    for u in view.army() {
        if !matches!(u.kind,Kind::Vehicle|Kind::Infantry) || busy.contains(&u.id)
            || orders.held(u.id) || !oil_post::available(view,state,u) || u.deployed || u.passengers>0
            || !unit_reaches(sim,profiles,u,site,5) {continue;}
        let Some(p)=profiles.get(u.type_id) else {continue};
        if p.flies || p.naval || p.spy || p.c4 || p.parasite || p.passengers>0 || !p.hits_ground()
            || !p.hits_land || p.only_submerged
            || (p.deploys || p.simple_deployer) && p.walking_vs.iter().all(|&v| v<=0)
            || p.speed<=0 || u.hp < p.hp/2 {continue;}
        let eta=isqrt(distance_sq(u.cell,site))*256/vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(p.speed).max(1);
        if eta>1750 {continue;}
        escort.push((eta,u));
    }
    escort.sort_by_key(|&(eta,u)|(eta,u.id));
    for kind in [Kind::Vehicle,Kind::Infantry] {
        for &(_,u) in escort.iter().filter(|(_,u)|u.kind==kind).take(if kind==Kind::Vehicle {5} else {2}) {
            let at=toward(site,view.base_center,if kind==Kind::Vehicle {3} else {5});
            let Some(dest)=reach_of(sim,profiles,u).and_then(|r|reach_cell(sim,r,at,4)) else {continue};
            if distance_sq(site,u.cell)>7*7 && !matches!(u.mission,Some(MissionType::Attack)) {
                orders.attack_move(state,&[u],dest);
            }
            orders.hold(u.id);
            busy.insert(u.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_loaded_car_without_air_defense_borrows_one_free_escort() {
    let Some(ret) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &ret.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 8, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Americans").unwrap();
    let id = sim.spawn_object("FV", "Americans", 10, 20, 0, rules).unwrap();
    let free = sim.spawn_object("FV", "Americans", 12, 20, 0, rules).unwrap();
    let spare = sim.spawn_object("FV", "Americans", 14, 20, 0, rules).unwrap();
    let ps = Profiles::new(sim.interner(), rules);
    let mut v = View::read(&sim, rules, &ps, owner, false, true).unwrap();
    v.base_center = (10, 20);
    let mut car = v.unit(id).unwrap().clone();
    let mut state = ArmyState::default();
    let site = (40, 20);
    let check = |v: &View, car: &Own, state: &mut ArmyState| {
        let mut o = Orders::new(owner, 1, 100);
        cover_ride(&sim, v, &ps, state, &mut o, car, site);
        (o.held(free), o.held(spare))
    };
    v.seen.push(Seen {
        id: 100, owner: sim.interner().get("Russians").unwrap(),
        cell: (54, 20), kind: Kind::Air, type_id: sim.interner().get("ORCA").unwrap(),
        hp: 150, invulnerable: false, on_bridge: false, cargo: vec![],
    });
    assert_eq!(check(&v, &car, &mut state), (false, false));
    car.passengers = 1;
    car.cargo = vec![sim.interner().get("ENGINEER").unwrap()];
    assert_eq!(check(&v, &car, &mut state), (true, false));
    v.seen[0].type_id = sim.interner().get("GAAIRC").unwrap();
    v.seen[0].kind = Kind::Building;
    assert!(expect_air(&v, &ps));
    assert_eq!(check(&v, &car, &mut state), (false, false));
    v.seen.clear();
    assert!(!expect_air(&v, &ps));
    assert_eq!(check(&v, &car, &mut state), (false, false));
}
