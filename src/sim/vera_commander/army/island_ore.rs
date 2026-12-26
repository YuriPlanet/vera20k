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

pub(crate) fn carries(p: &Profile, size: i32) -> bool {
    p.kind == Kind::Transport
        && !p.no_manual_enter
        && !p.flies
        && p.passengers >= size
        && p.size_limit.max(1) >= size
        && matches!(
            p.zone,
            MovementZone::Amphibious
                | MovementZone::AmphibiousCrusher
                | MovementZone::AmphibiousDestroyer
        )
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
        let reach = reach_of(sim, profiles, ship)?;
        let goal = site(sim, rules, view, memory, state)
            .filter(|&cell| reaches(sim, reach, cell, 0))
            .or_else(|| reach_cell(sim, reach, view.base_center, 8))?;
        let land = reach_at(sim, MovementZone::Normal, ship.cell);
        if land.is_some()
            && land == zone(sim, MovementZone::Normal, goal)
            && distance_sq(ship.cell, goal) <= 16
        {
            orders.unload(ship.id);
        } else {
            orders.move_to(state, &[ship], goal);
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
    let mcv = view
        .own
        .iter()
        .find(|o| o.kind == Kind::Mcv && !o.in_team && !o.docked)?;
    let home = zone(sim, MovementZone::Normal, view.base_center)?;
    if !reaches(sim, home, mcv.cell, 0) {
        return None;
    }
    let goal = site(sim, rules, view, memory, state)?;
    let size = profiles.get(mcv.type_id)?.size;
    let ship = ships
        .iter()
        .copied()
        .filter(|s| {
            s.passengers == 0
                && !state.trips.iter().any(|trip| trip.transport == s.id)
                && profiles.get(s.type_id).is_some_and(|p| carries(p, size))
                && reach_of(sim, profiles, s)
                    .is_some_and(|r| reaches(sim, r, mcv.cell, 1) && reaches(sim, r, goal, 0))
        })
        .min_by_key(|s| (distance_sq(s.cell, mcv.cell), s.id))?;
    if reaches(sim, home, ship.cell, 0) && distance_sq(ship.cell, mcv.cell) <= 36 {
        orders.enter(state, &[mcv], ship.id);
    } else {
        let pickup = reach_cell(sim, reach_of(sim, profiles, ship)?, mcv.cell, 2)?;
        orders.move_to(state, &[ship], pickup);
    }
    orders.hold(mcv.id);
    Some(ship.id)
}
