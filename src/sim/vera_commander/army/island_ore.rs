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
    let enemy = expand::enemy_home_hint(sim, rules, view, memory);
    // Keep land expansions first. A channel must be crossable by a landing craft.
    let spot =
        expand::expansion_ore_site(sim, view, memory, rules, state, None, None, yard, enemy)?;
    let land = reach_at(sim, MovementZone::Normal, spot)?;
    // A wall that tanks can break does not justify buying a ferry.
    let through_walls = zone(sim, MovementZone::Destroyer, view.base_center);
    (land != home
        && !through_walls.is_some_and(|r| reaches(sim, r, spot, 0))
        && reaches(sim, hover, spot, 0)
        && state
            .ore
            .iter()
            .any(|&cell| distance_sq(cell, spot) <= 100 && reaches(sim, land, cell, 0))
        && !view
            .seen
            .iter()
            .any(|e| e.kind.fights() && distance_sq(e.cell, spot) <= 144))
    .then_some(spot)
}

#[allow(
    clippy::too_many_arguments,
    reason = "same inputs as the ground expansion planner"
)]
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
    let goal = site(sim, rules, view, memory, state)?;
    let passenger = sim.interner().object_type(kind, rules)?;
    let pickup_radius = if mcv.is_some() { 2 } else { 4 };
    let available = ships
        .iter()
        .copied()
        .filter(|s| {
            profiles.get(s.type_id).zip(sim.interner().object_type(s.type_id, rules))
                .is_some_and(|(p, ship)| carries(rules, p, ship, passenger))
                && reach_of(sim, profiles, s)
                    .is_some_and(|r| reaches(sim, r, pickup, pickup_radius) && reaches(sim, r, goal, 0))
        })
        .collect::<Vec<_>>();
    let ship = available
        .iter()
        .copied()
        .filter(|s| s.passengers == 0
            && state.tech_ride.is_none_or(|ride| ride.carrier != s.id)
            && !state.trips.iter().any(|t| t.transport == s.id))
        .filter(|s| mcv.is_none_or(|unit| sim.can_enter_transport(rules, unit.id, s.id)))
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
    if reaches(sim, home, ship.cell, 0) && distance_sq(ship.cell, mcv.cell) <= 36 {
        orders.enter(state, &[mcv], ship.id);
    } else {
        let pickup = reach_cell(sim, reach_of(sim, profiles, ship)?, mcv.cell, pickup_radius)?;
        orders.move_to_exact(state, ship, pickup);
    }
    orders.hold(mcv.id);
    Some(ship.id)
}
