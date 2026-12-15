//! A commander can announce its own rally, attack destination and request
//! for help. No enemy contacts, production queues or fog data are shared.
//! Derive these short-lived signals from existing synchronized orders.

use super::*;
use crate::sim::commander_state::{TeamPosture, TeamRole};
use crate::sim::vera_commander::team::TeamBrief;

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
                // A searching wave can find a real target after launch.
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

/// Meet an allied advance at a public start when that fits the search.
/// A distant partner should not pull the army clear across the map.
/// This is a place to investigate, never permission to target an object.
pub(super) fn rendezvous(
    base: (u16, u16),
    front: (u16, u16),
    unchecked: &[(u16, u16)],
) -> Option<(u16, u16)> {
    let nearest = unchecked
        .iter()
        .map(|&s| isqrt(distance_sq(base, s)))
        .min()?;
    let limit = (nearest + 36).min(100);
    unchecked
        .iter()
        .copied()
        .filter(|&s| distance_sq(s, front) <= 16 * 16 && distance_sq(base, s) <= limit * limit)
        .min_by_key(|&s| (distance_sq(s, front), s))
}

const REQUEST_FRAMES: u32 = 900;

/// A request may already be old by the time the reserve is free.
/// Estimate the trip to the edge of the fight. At speed six the observed
/// response time is roughly ten frames per cell. Detours can take longer.
fn can_arrive(from: (u16, u16), rally: (u16, u16), speed: i32, age: u32) -> bool {
    let remaining = REQUEST_FRAMES.saturating_sub(age);
    let distance = (isqrt(distance_sq(from, rally)) - 12).max(0);
    remaining > 0 && distance * 60 <= remaining as i32 * speed.clamp(1, 12)
}

/// A severe raid warrants a longer trip. Discount calls with travel
/// distance and prefer finishing a response to changing course.
fn aid_priority(
    call: &ArmyState,
    home: (u16, u16),
    frame: u32,
    answering: impl FnOnce() -> bool,
) -> i64 {
    let age = frame.saturating_sub(call.raid_frame);
    if call.raid < 2000 || call.raid_frame == 0 || age >= REQUEST_FRAMES {
        return 0;
    }
    let distance = i64::from(distance_sq(home, call.rally));
    let severity =
        call.raid.min(6000) + 1000 * i64::from(call.strategy.approach == Approach::Defend);
    let urgency = severity * 10000 / (10000 + distance);
    urgency + 800 * i64::from(answering())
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
    let sent = |unit: &Own, rally| {
        unit.kind == Kind::Vehicle
            && state
                .orders
                .get(&unit.id)
                .is_some_and(|last| last.kind == ATTACK_MOVE && last.target == cell_key(rally))
    };
    let Some((_, ally, call)) = partners(sim, view.owner)
        .filter_map(|(id, army)| {
            let answering = || units.iter().any(|u| sent(u, army.rally));
            let score = aid_priority(army, view.base_center, view.frame, answering);
            (score >= 1000).then_some((score, id, army))
        })
        .max_by_key(|(score, _, _)| *score)
    else {
        return Vec::new();
    };
    let rally = call.rally;
    let en_route = |unit: &Own| sent(unit, rally);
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
                && profiles.get(unit.type_id).is_some_and(|p| {
                    p.speed >= 5
                        && p.hits_ground()
                        && !p.parasite
                        && (en_route(unit)
                            || can_arrive(
                                unit.cell,
                                rally,
                                p.speed,
                                view.frame.saturating_sub(call.raid_frame),
                            ))
                })
                && unit_reaches(sim, profiles, unit, rally, 4)
        })
        .collect();
    available.sort_by_key(|u| (!en_route(u), distance_sq(u.cell, rally), u.id));
    // Keep a mobile guard at home. If the base also has a substantial
    // screen, three mobile units can spare a pair for an emergency.
    let spare_pair = available.len() == 3
        && (en_route(available[1])
            || (call.strategy.approach == Approach::Defend
                && units
                    .iter()
                    .filter(|u| {
                        u.kind != Kind::Vehicle && distance_sq(u.cell, view.base_center) <= 24 * 24
                    })
                    .take(6)
                    .count()
                    == 6));
    let count = if spare_pair { 2 } else { available.len() / 2 }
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

/// Coordinated alliance relief (`TeamCommand=`): when the team coordinator
/// assigns this commander as a [`TeamRole::Responder`] during
/// [`TeamPosture::Defend`], commit a real relief force (vehicles, nearby combat
/// infantry, and combat fliers—up to 65% of free units, keeping a home guard)
/// to stabilize the threatened [`TeamRole::Anchor`].
#[allow(
    clippy::too_many_arguments,
    reason = "the relief selection inputs, kept explicit"
)]
pub(super) fn reinforce_team<'a>(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&'a Own],
    brief: TeamBrief,
    log: &mut Vec<String>,
) -> Vec<&'a Own> {
    if brief.posture != TeamPosture::Defend || brief.role != TeamRole::Responder {
        return Vec::new();
    }
    let Some(ally) = brief.defend_ally else {
        return Vec::new();
    };
    let dest = brief.defend_cell;
    let dist_to_dest = isqrt(distance_sq(view.base_center, dest));
    let sent = |unit: &Own| {
        state.orders.get(&unit.id).is_some_and(|last| {
            last.kind == TEAM_RELIEF
                && distance_sq(decode_cell_key(last.target), dest) <= 24 * 24
        })
    };
    let mut available: Vec<&'a Own> = units
        .iter()
        .copied()
        .filter(|unit| {
            !unit.deployed
                && !unit.in_team
                && !orders.held(unit.id)
                && state.scout != Some(unit.id)
                && !state
                    .hunt
                    .as_ref()
                    .is_some_and(|hunt| hunt.units.contains(&unit.id))
                && fighting_profile(profiles, unit).is_some_and(|p| {
                    !p.parasite
                        && !p.airport_bound
                        && (unit.kind == Kind::Vehicle
                            || unit.kind == Kind::Air
                            || (unit.kind == Kind::Infantry && dist_to_dest <= 55))
                        && (unit.kind == Kind::Air || unit_reaches(sim, profiles, unit, dest, 5))
                })
        })
        .collect();
    if available.len() < 3 {
        return Vec::new();
    }
    available.sort_by_key(|u| {
        (
            !sent(u),
            u.kind == Kind::Infantry,
            distance_sq(u.cell, dest),
            u.id,
        )
    });
    // Commit up to 65% of available fighters (at least 3) until we match the
    // Anchor's requested relief need with a 25% safety margin, leaving >= 35%
    // at home so we never expose our own base completely.
    let max_send = (available.len() * 65 / 100).max(3).min(available.len());
    let target_value = brief.defend_need * 125 / 100;
    let mut chosen: Vec<&'a Own> = Vec::new();
    let mut value = 0i64;
    for &unit in available.iter().take(max_send) {
        let uval = force_of(&[unit], profiles).value;
        chosen.push(unit);
        value += uval;
        if chosen.len() >= 3 && value >= target_value {
            break;
        }
    }
    if chosen.len() < 3 {
        return Vec::new();
    }
    let move_to = match (dangers, centroid(&chosen)) {
        (Some(dangers), Some(from)) if distance_sq(from, dest) > 24 * 24 => {
            army_way(sim, profiles, dangers, &chosen, from, dest)
                .and_then(|way| way.next_from(from, 16))
                .unwrap_or(dest)
        }
        _ => dest,
    };
    let newly_sent = chosen.iter().filter(|u| !sent(u)).count();
    if newly_sent >= 2 || (newly_sent > 0 && chosen.iter().all(|u| !sent(u))) {
        log.push(format!(
            "team defense (Responder): {} units worth {} reinforce {} at {:?} (need {})",
            chosen.len(),
            value,
            sim.interner().resolve(ally),
            dest,
            brief.defend_need,
        ));
    }
    orders.team_relief_move(state, &chosen, move_to, dest);
    chosen
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;
use crate::sim::commander_state::{TeamPosture, TeamRole};
use crate::sim::vera_commander::team::TeamBrief;

    #[test]
    fn next_gen_rendezvous_requires_a_nearby_unchecked_start() {
        let home = (10, 10);
        let unchecked = [(40, 10), (48, 60), (140, 50)];
        assert_eq!(rendezvous(home, (52, 65), &unchecked), Some((48, 60)));
        assert_eq!(rendezvous(home, (140, 50), &unchecked), None);
        assert_eq!(rendezvous(home, (71, 45), &unchecked), None);
        assert_eq!(rendezvous(home, (52, 65), &[]), None);
    }

    #[test]
    fn next_gen_skips_relief_that_cannot_reach_the_fight_in_time() {
        // A late alarm and a fresh but very distant one both sent
        // reserves back home before they could reach the other base.
        assert!(!can_arrive((65, 143), (133, 26), 6, 749));
        assert!(!can_arrive((67, 143), (137, 29), 6, 29));
        assert!(can_arrive((30, 30), (102, 30), 6, 30));
        assert!(!can_arrive((30, 30), (102, 30), 6, 600));
        assert!(can_arrive((30, 30), (102, 30), 12, 600));
        assert!(!can_arrive((30, 30), (31, 30), 6, REQUEST_FRAMES));
    }

    #[test]
    fn next_gen_distress_can_justify_a_longer_relief_trip_until_the_call_expires() {
        let mut call = ArmyState {
            rally: (130, 10),
            raid: 2100,
            raid_frame: 3000,
            ..Default::default()
        };
        let score = |army: &ArmyState, answering| aid_priority(army, (10, 10), 3100, || answering);
        assert!(score(&call, false) < 1000);
        call.strategy.approach = Approach::Defend;
        assert!(score(&call, false) >= 1000);
        assert!(score(&call, true) > score(&call, false));
        assert_eq!(aid_priority(&call, (10, 10), 3900, || true), 0);
        call.rally = (310, 10);
        assert!(score(&call, false) < 1000);
    }
}
