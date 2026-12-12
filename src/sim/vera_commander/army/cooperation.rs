//! A commander can announce its own rally, attack destination and request
//! for help. No enemy contacts, production queues or fog data are shared.
//! Derive these short-lived signals from existing synchronized orders.

use super::*;

fn partners<'a>(
    sim: &'a Simulation,
    owner: InternedId,
) -> impl Iterator<Item = (InternedId, &'a ArmyState)> {
    sim.houses().order().iter().copied().filter_map(move |id| {
        let house = sim.houses().get(&id)?;
        let alliances = sim.house_alliances();
        if id == owner
            || house.is_defeated()
            || !house.plays_commander()
            || !alliances.is_allied(sim.interner(), owner, id)
            || !alliances.is_allied(sim.interner(), id, owner)
            || module_claims(
                sim.houses(),
                sim.ext_modules(),
                id,
                vera20k_wasm_ext_abi::DOMAIN_FORCES,
            )
        {
            return None;
        }
        Some((id, &house.vera_commander()?.army))
    })
}

/// A scout announces its destination, never what it found there.
pub(super) fn scout_routes(sim: &Simulation, view: &View) -> BTreeSet<(u16, u16)> {
    partners(sim, view.owner)
        .filter(|(_, army)| {
            army.scout.is_some() && view.frame.saturating_sub(army.scout_frame) <= 90
        })
        .map(|(_, army)| army.scout_cell)
        .collect()
}

/// Concentrate on a front that an ally is already pressing. Only targets
/// the listener independently knows about can become attack orders. A
/// front with two armies already committed can look after itself.
pub(super) fn offensive(sim: &Simulation, view: &View) -> Option<(InternedId, (u16, u16))> {
    let active: Vec<_> = partners(sim, view.owner)
        .filter(|(_, army)| {
            army.mode == Mode::Advance
                && army.attack.is_some()
                && army.target.is_some()
                && army.wave.len() >= 3
                && view.frame.saturating_sub(army.progress_frame) <= 900
        })
        .map(|(id, army)| (id, army.target_cell))
        .collect();
    active
        .iter()
        .copied()
        .filter(|&(ally, cell)| {
            !active
                .iter()
                .any(|&(other, site)| other != ally && distance_sq(cell, site) <= 16 * 16)
        })
        .min_by_key(|(_, cell)| distance_sq(view.base_center, *cell))
}

/// Send a mobile reserve to a nearby base under heavy pressure. Keep the
/// same responders until the alarm expires or the sender needs them more.
pub(super) fn reinforce<'a>(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&'a Own],
    log: &mut Vec<String>,
) -> Vec<&'a Own> {
    let Some((ally, call)) = partners(sim, view.owner)
        .filter(|(_, army)| {
            army.raid >= 2000
                && army.raid_frame != 0
                && view.frame.saturating_sub(army.raid_frame) < 900
                && distance_sq(army.rally, view.base_center) <= 90 * 90
        })
        .min_by_key(|(_, army)| distance_sq(army.rally, view.base_center))
    else {
        return Vec::new();
    };
    let rally = call.rally;
    let en_route = |unit: &Own| {
        state
            .orders
            .get(&unit.id)
            .is_some_and(|last| last.kind == ATTACK_MOVE && last.target == cell_key(rally))
    };
    let mut available: Vec<_> = units
        .iter()
        .copied()
        .filter(|unit| {
            unit.kind == Kind::Vehicle
                && !unit.deployed
                && !unit.in_team
                && !orders.held(unit.id)
                && state.scout != Some(unit.id)
                && !state
                    .hunt
                    .as_ref()
                    .is_some_and(|hunt| hunt.units.contains(&unit.id))
                && profiles
                    .get(unit.type_id)
                    .is_some_and(|p| p.speed >= 5 && p.hits_ground() && !p.parasite)
                && unit_reaches(sim, profiles, unit, rally, 4)
        })
        .collect();
    available.sort_by_key(|u| (!en_route(u), distance_sq(u.cell, rally), u.id));
    let count = (available.len() / 2)
        .min(6)
        .min((call.raid / 750).max(2) as usize);
    if count < 2 {
        return Vec::new();
    }
    available.truncate(count);
    if available.iter().any(|u| !en_route(u)) {
        log.push(format!(
            "team defense: {} vehicles answer {} at {:?}, raid worth {}",
            count,
            sim.interner().resolve(ally),
            rally,
            call.raid
        ));
    }
    orders.attack_move(state, &available, rally);
    available
}
