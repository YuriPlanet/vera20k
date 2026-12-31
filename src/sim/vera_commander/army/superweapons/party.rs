//! Purchase and assemble one shielded parasite assault. A request owns
//! the next matching factory object, never a hunter already on the map.
use super::*;
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::combat::combat_weapon::ParasiteVictimFacts;
use crate::sim::commander_bridge::PlayerBuildRoster;
use crate::sim::commander_state::{CurtainParty, Plan};
use crate::sim::vera_commander::army::jobs;
use crate::sim::vera_commander::{production::Situation, supply};

const MIN: usize = 5;
const MAX: usize = 9;

fn eligible(p: &Profile) -> bool {
    p.kind == Kind::Vehicle
        && p.parasite
        && p.hits_land
        && p.speed > 0
        && !p.naval
        && !p.flies
        && !p.organic
}

fn host(sim: &Simulation, rules: &RuleSet, e: &Seen) -> bool {
    if e.invulnerable || e.kind != Kind::Vehicle {
        return false;
    }
    let Some((unit, core)) = sim.entities().get_with_core(e.id) else {
        return false;
    };
    sim.interner()
        .object_type(unit.type_ref(), rules)
        .is_some_and(|ty| {
            ParasiteVictimFacts::of(
                unit,
                core.status(),
                core.health(),
                ty,
                sim.resolved_terrain(),
            )
            .admits(false)
        })
}

fn eta(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> Option<i32> {
    let supers = sim.super_weapons().get(&owner)?;
    rules
        .super_weapon_order
        .iter()
        .filter_map(|name| {
            let sw = rules.super_weapon(name)?;
            if sw.kind != SuperWeaponKind::IronCurtain
                || sw.use_charge_drain
                || (rules.ares_form() && sw.money_amount != 0)
            {
                return None;
            }
            let instance = supers.get(&sim.interner().get(name)?)?;
            (instance.is_active() && !instance.is_suspended()).then(|| {
                if instance.is_ready() {
                    0
                } else {
                    instance
                        .charge_remaining(sim.session().binary_frame() as i32)
                        .max(0)
                }
            })
        })
        .min()
}

fn bind(party: &mut CurtainParty, frame: u32, id: Option<u64>) {
    if party.requested_until >= frame
        && party.requested_until != 0
        && let Some(id) = id
    {
        if !party.members.contains(&id) && party.members.len() < MAX {
            party.members.push(id);
        }
        party.requested_until = 0;
    }
}

fn expired(ready: Option<u32>, now: u32, left: i32) -> bool {
    ready.is_some_and(|t| left > 0 || now.saturating_sub(t) > 1350)
}

// Called before the ordinary task draft, including the crate and prey planners.
pub(in crate::sim::vera_commander) fn mark(
    sim: &Simulation,
    rules: &RuleSet,
    view: &mut View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let Some(mut party) = state.curtain_party.take() else {
        return;
    };
    let Some(left) = eta(sim, rules, view.owner) else {
        return;
    };
    if expired(party.ready_since, view.frame, left)
        || view.frame.saturating_sub(party.last_target) > 360
        || !profiles.get(party.unit_type).is_some_and(eligible)
    {
        return;
    }
    if left == 0 {
        party.ready_since.get_or_insert(view.frame);
    }
    let current = supply::orders(sim, view.owner)
        .find_map(|(ty, id)| (ty == party.unit_type).then_some(id).flatten());
    bind(&mut party, view.frame, current);
    party.members.retain(|&id| {
        sim.entities()
            .get(id)
            .is_some_and(|unit| unit.owner() == view.owner && unit.type_ref() == party.unit_type)
    });
    for u in &mut view.own {
        if !party.members.contains(&u.id) {
            continue;
        }
        if u.in_team || !orders.jobs.claim(u.id, jobs::Job::Curtain) {
            party.members.retain(|&id| id != u.id);
            continue;
        }
        u.in_team = true;
    }
    state.curtain_party = Some(party);
}

pub(in crate::sim::vera_commander) fn train(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    roster: &PlayerBuildRoster<'_>,
    state: &mut ArmyState,
    plan: &mut Plan,
    situation: &Situation,
    money: i32,
) {
    if !situation.land_reach
        || situation.wants_mcv
        || situation.save_for_mcv
        || situation.income_inactive
        || situation.incoming_siege
        || !sim.session().game_options().super_weapons
        || module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS,
        )
    {
        return;
    }
    let Some(left) = eta(sim, rules, view.owner).filter(|&v| v <= 2700) else {
        return;
    };
    // A ready charge already has a normal cast path. Start buying only
    // during recharge, otherwise failed plans would immediately restart.
    if left == 0 && state.curtain_party.is_none() {
        return;
    }
    let Some((cost, index, ty)) = profiles
        .production_candidates(UnitChoiceKind::Unit)
        .iter()
        .filter_map(|&(index, id, i)| {
            if !eligible(profiles.profile_at(i))
                || state
                    .curtain_party
                    .as_ref()
                    .is_some_and(|p| p.unit_type != id)
            {
                return None;
            }
            let t = sim.interner().object_type(id, rules)?;
            roster
                .can_build(sim, rules, t)
                .then(|| (sim.cost_of(view.owner, t, rules), index as i32, id))
        })
        .min()
    else {
        return;
    };
    let Some(p) = profiles.get(ty) else { return };
    let targets: Vec<_> = view
        .contacts()
        .filter(|e| {
            host(sim, rules, e)
                && profiles.get(e.type_id).is_some_and(|q| p.rate_vs(q) > 0)
                && reach_at(sim, p.zone, e.cell).is_some_and(|r| {
                    view.own.iter().any(|b| {
                        profiles
                            .get(b.type_id)
                            .is_some_and(|f| f.is_weapons_factory && !f.naval_factory)
                            && reaches(sim, r, b.cell, 5)
                    })
                })
        })
        .collect();
    let Some((_, _, _, _, goal, wanted)) = targets
        .iter()
        .filter_map(|e| {
            let count = targets
                .iter()
                .filter(|v| distance_sq(v.cell, e.cell) <= 12 * 12)
                .count()
                .min(MAX);
            if count < MIN {
                return None;
            }
            Some((
                state
                    .curtain_party
                    .as_ref()
                    .is_some_and(|p| p.target == e.id),
                count,
                -distance_sq(e.cell, view.base_center),
                std::cmp::Reverse(e.id),
                e.id,
                count as u8,
            ))
        })
        .max()
    else {
        return;
    };
    if state.curtain_party.is_none()
        && money.saturating_sub(situation.building_reserve) < cost.saturating_mul(MIN as i32)
    {
        return;
    }
    let party = state.curtain_party.get_or_insert_with(|| CurtainParty {
        unit_type: ty,
        ..Default::default()
    });
    party.target = goal;
    party.last_target = view.frame;
    party.wanted = wanted;
    if party.members.len() >= usize::from(wanted)
        || money.saturating_sub(situation.building_reserve) < cost
        || supply::orders(sim, view.owner).any(|(t, _)| t == ty)
    {
        return;
    }
    // Use the normal cost, build limits and factory dispatch. Only request
    // one at a time so the current order and its exit count exactly once.
    plan.unit.retain(|&v| v != index);
    plan.unit.insert(0, index);
    plan.lead[0] = 1;
    plan.near[0] = 0;
    party.requested_until = view.frame.saturating_add(180);
}

fn center(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    orders: &Orders<'_>,
    party: &CurtainParty,
    goal: &Seen,
    p: &Profile,
) -> Option<(u16, u16)> {
    let r = reach_at(sim, p.zone, goal.cell)?;
    let safe = |at| {
        let d = distance_sq(at, goal.cell);
        (6 * 6..=11 * 11).contains(&d)
            && !view.contacts().any(|e| {
                profiles.get(e.type_id).is_some_and(|gun| {
                    gun.rate_vs(p) > 0
                        && distance_sq(at, e.cell) <= (gun.ground_range.clamp(0, 128) + 2).pow(2)
                })
            })
            && !view
                .own
                .iter()
                .any(|u| !party.members.contains(&u.id) && !u.airborne && grid::inside(u.cell, at))
            && grid::square(at).count() == MAX
            && grid::square(at)
                .all(|c| reaches(sim, r, c, 0) && !orders.blocks_ground_cell(c, false))
    };
    if let Some(c) = party.center.filter(|&c| safe(c)) {
        return Some(c);
    }
    // Approach the near side of the target to avoid crossing the front.
    let from = party
        .members
        .iter()
        .find_map(|&id| view.unit(id).filter(|u| !u.docked).map(|u| u.cell))
        .unwrap_or(view.base_center);
    [10i16, 9, 8, 7, 6]
        .into_iter()
        .flat_map(|n| {
            [
                (n, 0),
                (-n, 0),
                (0, n),
                (0, -n),
                (n, n),
                (n, -n),
                (-n, n),
                (-n, -n),
            ]
        })
        .filter_map(|(x, y)| {
            Some((
                goal.cell.0.checked_add_signed(x)?,
                goal.cell.1.checked_add_signed(y)?,
            ))
        })
        .filter(|&at| distance_sq(from, at) < distance_sq(from, goal.cell) && safe(at))
        .min_by_key(|&at| (distance_sq(at, from), at))
}

fn sufficient(inside: usize, wanted: u8, wait: u32) -> bool {
    inside >= MIN && (inside >= usize::from(wanted) || wait >= 450)
}

// Keep the rally stable throughout the charge. Give a genuinely ready
// formation a bounded head start over a routine cast elsewhere.
pub(super) fn lead(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    log: &mut Vec<String>,
) -> bool {
    let Some(mut party) = state.curtain_party.take() else {
        return false;
    };
    let Some(p) = profiles.get(party.unit_type) else {
        return false;
    };
    let Some(left) = eta(sim, rules, view.owner) else {
        return false;
    };
    let mut committed = false;
    if let Some(goal) = view.contact(party.target).filter(|e| host(sim, rules, e))
        && view.frame.saturating_sub(party.last_target) <= 180
        && !party.members.is_empty()
    {
        let mut group: Vec<_> = party
            .members
            .iter()
            .filter_map(|&id| view.unit(id))
            .filter(|u| !u.docked && !orders.held(u.id) && u.hp > 0)
            .collect();
        group.sort_by_key(|u| u.id);
        let wait = view
            .frame
            .saturating_sub(party.ready_since.unwrap_or(view.frame));
        if let Some(at) = center(sim, view, profiles, orders, &party, goal, p) {
            party.center = Some(at);
            let inside = group.iter().filter(|u| grid::inside(u.cell, at)).count();
            if left == 0
                && sufficient(inside, party.wanted, wait)
                && !friendly_infantry_in_3x3(view, profiles, at)
                && !view.contacts().any(|e| {
                    grid::inside(e.cell, at)
                        || e.kind.building()
                            && building_overlaps_3x3(sim, rules, e.cell, e.type_id, at)
                })
                && let Some((power, _)) =
                    find_ready_super(sim, rules, view.owner, SuperWeaponKind::IronCurtain)
            {
                let mut hosts: Vec<_> = view
                    .contacts()
                    .filter(|e| {
                        distance_sq(e.cell, at) <= 15 * 15
                            && host(sim, rules, e)
                            && profiles.get(e.type_id).is_some_and(|q| p.rate_vs(q) > 0)
                            && reach_at(sim, p.zone, at).is_some_and(|r| reaches(sim, r, e.cell, 1))
                    })
                    .collect();
                hosts.sort_by_key(|e| (distance_sq(e.cell, at), e.id));
                if hosts.len() >= MIN
                    && close_enough(
                        p.speed,
                        p.ground_range,
                        distance_sq(at, hosts[0].cell),
                        rules.general.iron_curtain_duration,
                    )
                {
                    orders.launch_super_weapon(power, at);
                    for (u, e) in group.iter().filter(|u| grid::inside(u.cell, at)).zip(hosts) {
                        state.orders.remove(&u.id);
                        orders.attack(state, &[*u], e);
                        if let Some(o) = state.orders.get_mut(&u.id).filter(|o| o.kind == ATTACK) {
                            o.kind = CURTAIN_CHARGE;
                        }
                        orders.hold(u.id);
                    }
                    log.push(format!(
                        "Iron Curtain covers {inside} reserved attackers at {at:?}"
                    ));
                    return true;
                }
            }
            let mut free: Vec<_> = grid::square(at)
                .filter(|&cell| !group.iter().any(|u| u.cell == cell))
                .collect();
            for u in &group {
                if !grid::inside(u.cell, at)
                    && let Some(cell) = free.pop()
                {
                    orders.move_to_exact(state, u, cell);
                }
                orders.hold(u.id);
            }
            committed = left == 0 && group.len() >= MIN && wait < 600;
        }
    }
    state.curtain_party = Some(party);
    committed
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn shield_recruits_only_the_requested_product_and_releases_after_launch() {
    let mut party = CurtainParty {
        requested_until: 140,
        ..Default::default()
    };
    bind(&mut party, 100, None);
    bind(&mut party, 102, Some(44));
    bind(&mut party, 109, Some(45));
    assert_eq!(party.members, [44]);
    assert!(!expired(Some(110), 120, 0));
    assert!(expired(Some(110), 120, 4500));
    assert!(expired(Some(110), 1500, 0));
    assert!(!sufficient(4, 9, 600));
    assert!(!sufficient(6, 9, 100));
    assert!(sufficient(9, 9, 1));
    assert!(sufficient(6, 9, 450));
}
