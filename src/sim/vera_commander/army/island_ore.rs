//! A spare MCV may reach an isolated ore field aboard a landing craft.
//! Its actual passenger list survives saves and decides who owns the trip.
use super::*;

pub(crate) fn aboard(sim: &Simulation, profiles: &Profiles, ship: &Own) -> bool {
    sim.entities()
        .get(ship.id)
        .and_then(|unit| unit.passenger_role().cargo())
        .is_some_and(|cargo| {
            cargo.passengers().iter().any(|&id| {
                sim.entities()
                    .get(id)
                    .and_then(|unit| profiles.get(unit.type_ref()))
                    .is_some_and(|p| p.kind == Kind::Mcv)
            })
        })
}

/// Check an empty landing craft before either purchase, using the cargo
/// comparisons without rounding fractional sizes to whole seats.
pub(crate) fn carries(
    rules: &RuleSet,
    p: &Profile,
    ship: &crate::rules::object_type::ObjectType,
    mcv: &crate::rules::object_type::ObjectType,
) -> bool {
    use crate::sim::passenger::PassengerCargo;
    p.kind == Kind::Transport
        && !p.no_manual_enter
        && !p.flies
        && ship.passengers > 0
        && matches!(
            p.zone,
            MovementZone::Amphibious
                | MovementZone::AmphibiousCrusher
                | MovementZone::AmphibiousDestroyer
        )
        && (!rules.ares_form()
            || ship.techno_combat().movement().passenger_allowed(mcv.category, &mcv.id))
        && if rules.ares_form() && !ship.ares_passengers_by_size {
            PassengerCargo::size_within_limit(mcv.size, ship.size_limit)
        } else {
            PassengerCargo::size_fits_transport(0, mcv.size, ship.passengers, ship.size_limit)
        }
}

fn zone(sim: &Simulation, movement: MovementZone, cell: (u16, u16)) -> Option<Reach> {
    reach_at(sim, movement, zone_cell(sim, movement, cell)?)
}

/// The crossing ends before a busy construction queue can start the
/// refinery. Recover the destination from an unserved yard on a separate
/// land mass, without making an empty or blocked island hold the queue.
pub(crate) fn unserved_yard(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    refinery: &crate::rules::object_type::ObjectType,
) -> Option<(u16, u16)> {
    let land = |u: &Own| zone(sim, MovementZone::Crusher, u.cell);
    let refineries: Vec<_> = view.own.iter()
        .filter(|u| profiles.get(u.type_id).is_some_and(|p| p.refinery))
        .filter_map(land)
        .collect();
    if refineries.is_empty() {
        return None;
    }
    view.own.iter().filter(|u| profiles.get(u.type_id).is_some_and(|p| p.construction_yard))
        .find_map(|yard| {
            let reach = land(yard)?;
            if refineries.contains(&reach) {
                return None;
            }
            let mut centers = Vec::new();
            crate::sim::commander_bridge::refinery_field_near(
                sim, rules, view.owner, refinery, super::super::FIELD_MIN_VALUE,
                Some(&mut centers), Some(yard.cell),
            )?;
            centers.into_iter().any(|c| reaches(sim, reach, c, 0)).then_some(yard.cell)
        })
}

pub(crate) fn site(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    state: &ArmyState,
) -> Option<(u16, u16)> {
    let home = zone(sim, MovementZone::Normal, view.base_center)?;
    let hover = zone(sim, MovementZone::Amphibious, view.base_center)?;
    let yard = expand::house_yard_type(sim, rules, view)?;
    // An enemy outpost across the channel can be closer in a straight
    // line. Use local opposition on the landing side instead of that race.
    let route = expand::OreRoute::Ferry {
        home,
        hover,
        through_walls: zone(sim, MovementZone::Destroyer, view.base_center),
    };
    expand::expansion_ore_site(sim, view, memory, rules, state, route, None, yard, None)
}

#[allow(
    clippy::too_many_arguments,
    reason = "same inputs as the ground expansion planner"
)]
// Collect one stranded vehicle on a quiet, otherwise abandoned component.
// Once a passenger boards, reserve() handles an MCV and the ferry planner
// brings other unassigned loads back to base through its normal return leg.
pub(super) fn retrieve(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, ships: &[&Own],
) -> Option<u64> {
    if ships.is_empty() { return None; }
    let home = zone(sim, MovementZone::Normal, view.base_center)?;
    let mut best = None;
    for u in &view.own {
        if !matches!(u.kind,Kind::Vehicle|Kind::Mcv) || u.in_team || u.docked
            || u.airborne || u.deployed || u.deploy_transitioning || orders.held(u.id)
            || u.passengers > 0 || state.repair_queue.contains_key(&u.id)
            || state.boarding.contains_key(&u.id) || state.trips.iter().any(|t|t.passengers.contains(&u.id))
            || state.drops.iter().any(|t|t.passengers.contains(&u.id))
            || insertion::reserved(state,u.id) || reaches(sim,home,u.cell,0)
            || !matches!(u.mission,Some(MissionType::Guard|MissionType::AreaGuard|MissionType::Enter|MissionType::Stop))
        { continue; }
        let Some(p) = profiles.get(u.type_id) else {continue};
        if p.flies || p.teleport_move || p.deploys_into_refinery || p.repairs()
            || super::super::production::crosses_water(p) {continue;}
        let Some(land) = reach_at(sim,MovementZone::Normal,u.cell) else {continue};
        if view.own.iter().any(|b| b.kind.building() && reaches(sim,land,b.cell,2))
            || view.contacts().any(|e| (e.kind.building() || e.kind.fights()) && reaches(sim,land,e.cell,2))
        {continue;}
        let Some(passenger) = sim.interner().object_type(u.type_id,rules) else {continue};
        for &ship in ships {
            if ship.passengers>0 || orders.held(ship.id) || ship.in_team || ship.docked
                || state.trips.iter().any(|t| t.transport==ship.id)
                || state.tech_ride.is_some_and(|r|r.carrier==ship.id)
                || state.boarding.values().any(|&(id,_)|id==ship.id)
                || insertion::reserved(state,ship.id) {continue;}
            let Some(hull)=profiles.get(ship.type_id) else {continue};
            if !sim.interner().object_type(ship.type_id,rules)
                .is_some_and(|ty|carries(rules,hull,ty,passenger)) {continue;}
            let Some(r)=reach_of(sim,profiles,ship) else {continue};
            if !reaches(sim,r,view.base_center,5) || !reaches(sim,r,u.cell,0) {continue;}
            if view.contacts().any(|e|profiles.get(e.type_id).is_some_and(|q|
                q.rate_vs(hull)>0 && distance_to_way_sq(e.cell,ship.cell,u.cell)
                    <= (q.ground_range.clamp(0,100)+2).pow(2))) {continue;}
            let key=(u.kind!=Kind::Mcv,-p.cost,distance_sq(ship.cell,u.cell),ship.id,u.id);
            if best.is_none_or(|(k,_,_)| key<k) {best=Some((key,ship,u));}
        }
    }
    let (_,ship,u)=best?;
    if distance_sq(ship.cell,u.cell)<=16 && sim.can_enter_transport(rules,u.id,ship.id) {
        orders.enter(state,&[u],ship.id);
    } else {
        let land=reach_at(sim,MovementZone::Normal,u.cell)?;
        let r=reach_of(sim,profiles,ship)?;
        let dest=[(1,0),(0,1),(-1,0),(0,-1)].into_iter().filter_map(|(dx,dy)|
            Some((u.cell.0.checked_add_signed(dx)?,u.cell.1.checked_add_signed(dy)?)))
            .filter(|&c|reaches(sim,land,c,0) && reaches(sim,r,c,0) && !orders.blocks_ground_cell(c,false))
            .min_by_key(|&c| distance_sq(ship.cell,c))?;
        orders.move_to_exact(state,ship,dest);
    }
    orders.hold(u.id);
    orders.hold(ship.id);
    Some(ship.id)
}

pub(super) fn reserve(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    ships: &[&Own],
) -> Option<u64> {
    if let Some(&ship) = ships.iter().find(|s| aboard(sim, profiles, s)) {
        let Some(reach) = reach_of(sim, profiles, ship) else {
            return Some(ship.id);
        };
        let Some(goal) = site(sim, rules, view, memory, state)
            .filter(|&cell| reaches(sim, reach, cell, 0))
            .or_else(|| reach_cell(sim, reach, view.base_center, 8))
        else {
            return Some(ship.id);
        };
        let land = reach_at(sim, MovementZone::Normal, ship.cell);
        if land.is_some()
            && land == zone(sim, MovementZone::Normal, goal)
            && distance_sq(ship.cell, goal) <= 16
        {
            if ship.mission != Some(MissionType::Unload) {
                orders.unload(ship.id);
            }
        } else {
            orders.move_to_exact(state, ship, goal);
        }
        return Some(ship.id);
    }
    if ships.is_empty()
        || !view
            .own
            .iter()
            .any(|o| profiles.get(o.type_id).is_some_and(|p| p.construction_yard))
    {
        return None;
    }
    // Reserve as soon as the factory accepts the MCV. Otherwise the
    // combat ferry planner can take its ride during production.
    let mcv = view
        .own
        .iter()
        .find(|o| o.kind == Kind::Mcv && !o.in_team && !o.docked);
    let pending = || {
        sim.production()
            .factories()
            .holders_insertion_ordered()
            .filter(|(_, f)| f.owner() == view.owner)
            .flat_map(|(_, f)| {
                f.object()
                    .map(|o| o.type_id)
                    .into_iter()
                    .chain(f.queue().iter().map(|q| q.type_id))
            })
            .find(|&id| profiles.get(id).is_some_and(|p| p.kind == Kind::Mcv))
    };
    let kind = mcv.map(|unit| unit.type_id).or_else(pending)?;
    let home = zone(sim, MovementZone::Normal, view.base_center)?;
    let pickup = mcv.map_or(view.base_center, |unit| unit.cell);
    if mcv.is_some() && !reaches(sim, home, pickup, 0) {
        return None;
    }
    // Keep a land expansion's MCV on its own route, even if a different
    // field on the map would require a ferry.
    if state.land_reach == Some(true)
        && expand::wants_early_expansion_mcv(
            sim, view, memory, rules, state, true,
            view.own.iter().filter(|o| profiles.get(o.type_id).is_some_and(|p| p.construction_yard)).count(),
            false, false,
        )
    {
        return None;
    }
    let goal = site(sim, rules, view, memory, state)?;
    let passenger = sim.interner().object_type(kind, rules)?;
    let pickup_radius = if mcv.is_some() { 2 } else { 4 };
    // A craft crossing its own shipyard can temporarily have neither a
    // boardable cell nor a valid movement zone. Keep the rendezvous while
    // it sails through. Actual loading still needs the engine's approval.
    let sailing = |s: &Own| reach_of(sim, profiles, s).or_else(|| {
        zone(sim, profiles.get(s.type_id)?.zone, s.cell)
    });
    let available = ships
        .iter()
        .copied()
        .filter(|s| {
            profiles.get(s.type_id).zip(sim.interner().object_type(s.type_id, rules))
                .is_some_and(|(p, ship)| carries(rules, p, ship, passenger))
                && sailing(s)
                    .is_some_and(|r| reaches(sim, r, pickup, pickup_radius) && reaches(sim, r, goal, 0))
        })
        .collect::<Vec<_>>();
    let ship = available
        .iter()
        .copied()
        .filter(|s| s.passengers == 0
            && state.tech_ride.is_none_or(|ride| ride.carrier != s.id)
            && !state.trips.iter().any(|t| t.transport == s.id))
        .min_by_key(|s| (distance_sq(s.cell, pickup), s.id));
    let Some(ship) = ship else {
        if let Some(unit) = mcv
            && available.iter().any(|s| s.passengers > 0
                || state.tech_ride.is_some_and(|ride| ride.carrier == s.id)
                || state.trips.iter().any(|trip| trip.transport == s.id))
        {
            orders.hold(unit.id);
        }
        return None;
    };
    let Some(mcv) = mcv else { return Some(ship.id) };
    if reaches(sim, home, ship.cell, 0) && distance_sq(ship.cell, mcv.cell) <= 36
        && sim.can_enter_transport(rules, mcv.id, ship.id)
    {
        orders.enter(state, &[mcv], ship.id);
    } else {
        let pickup = reach_cell(sim, sailing(ship)?, mcv.cell, pickup_radius)?;
        orders.move_to_exact(state, ship, pickup);
    }
    orders.hold(mcv.id);
    Some(ship.id)
}
