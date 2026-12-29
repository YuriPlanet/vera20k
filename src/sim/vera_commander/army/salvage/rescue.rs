//! Protect economic units and costly or experienced vehicles during infestation.
use super::super::{fighting_profile, unit_reaches};
use super::*;
use crate::rules::object_type::ObjectCategory;
use crate::sim::{commander_bridge::PlayerBuildRoster, production};

pub(super) fn valuable(sim: &Simulation, u: &Own, cost: i32) -> bool {
    matches!(u.kind, Kind::Harvester | Kind::Mcv)
        || cost >= 1500
        || sim
            .entities()
            .get(u.id)
            .is_some_and(|e| e.veterancy.rank() > 0)
}

// A normal Enter order uses the harvester's teleport locomotor and leaves
// the parasite at the departure cell. Only legal dock types can trigger it.
pub(super) fn jump(sim: &Simulation, rules: &RuleSet, view: &View, u: &Own) -> Option<u64> {
    let ty = sim.interner().object_type(u.type_id, rules)?;
    if !ty.teleporter || !ty.harvester {
        return None;
    }
    view.own
        .iter()
        .filter(|b| {
            b.kind.building()
                && !matches!(
                    b.mission,
                    Some(MissionType::Selling | MissionType::Construction)
                )
        })
        .filter(|b| {
            sim.interner()
                .object_type(b.type_id, rules)
                .is_some_and(|dock| {
                    dock.refinery
                        && ty
                            .dock
                            .iter()
                            .any(|name| name.eq_ignore_ascii_case(&dock.id))
                })
        })
        .filter(|b| {
            sim.entities().get(b.id).is_some_and(|e| {
                e.building_online()
                    && !e.in_construction_bstate()
                    && e.seldom.radio_contacts.has_free_or(u.id)
            })
        })
        .min_by_key(|b| (distance_sq(u.cell, b.cell), b.id))
        .map(|b| b.id)
}

// Some(None) means a depot is already being built. Approach it while
// construction runs, without repeatedly requesting another copy.
pub(super) fn prepare(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    life: i32,
) -> Option<Option<i32>> {
    let depot = |t: &crate::rules::object_type::ObjectType| t.unit_repair && !t.helipad && !t.naval;
    for b in &view.own {
        if b.kind.building()
            && sim
                .interner()
                .object_type(b.type_id, rules)
                .is_some_and(depot)
        {
            return (sim.entities().get(b.id)?.in_construction_bstate() && life > 30)
                .then_some(None);
        }
    }
    for (_, f) in sim.production().factories().holders_insertion_ordered() {
        if f.owner() == view.owner
            && let Some(obj) = f.object()
            && sim
                .interner()
                .object_type(obj.type_id, rules)
                .is_some_and(depot)
        {
            let remaining = i32::from(production::PRODUCTION_STEPS.saturating_sub(f.progress()))
                * i32::from(f.step_rate_frames());
            return (remaining.saturating_add(30) < life).then_some(None);
        }
    }
    let house = sim.houses().get(&view.owner)?;
    let roster = PlayerBuildRoster::of(sim, rules, view.owner);
    rules
        .type_array_ids(ObjectCategory::Building)
        .iter()
        .filter_map(|id| rules.object_in_category(ObjectCategory::Building, id))
        .filter(|t| {
            depot(t)
                && !super::super::super::site_failed(house, t.base_plan_type_index)
                && roster.can_build(sim, rules, t)
        })
        .filter_map(|t| {
            let eta = production::type_build_time(t, rules, sim.production().live_rules());
            (eta.saturating_add(30) < life).then_some((eta, t.base_plan_type_index))
        })
        .min()
        .map(|(_, idx)| Some(idx))
}

// A warp can leave a live, unsuppressed parasite on the ore.
// Clear nearby loose parasites before the next miner returns.
pub(super) fn cover(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    reserve: &mut BTreeSet<u64>,
) {
    for e in view.contacts() {
        let Some(target) = profiles.get(e.type_id).filter(|p| p.parasite && !p.naval) else {
            continue;
        };
        if !sim
            .entities()
            .get(e.id)
            .and_then(|a| a.parasite().class())
            .is_some_and(|p| p.victim().is_none())
        {
            continue;
        }
        // A loose parasite only warrants an emergency assignment where
        // it can threaten our vehicles. A shore target in artillery range
        // alone must not reserve a combat unit or block its repair trip.
        let danger = target.ground_range.max(6).saturating_add(2).saturating_pow(2);
        if !super::super::near_base(view, e.cell) && !view.own.iter().any(|u| {
            u.category == EntityCategory::Unit && !u.docked && !u.airborne && u.hp > 0
                && distance_sq(u.cell, e.cell) <= danger
                && profiles.get(u.type_id).is_some_and(|p| !p.naval && target.rate_vs(p) > 0)
        }) {
            continue;
        }
        if let Some(gun) = view
            .army()
            .filter(|a| {
                !a.docked
                    && !a.deploy_transitioning
                    && !orders.held(a.id)
                    && (distance_sq(a.cell, e.cell) <= danger
                        || (!matches!(a.mission, Some(MissionType::Enter | MissionType::Move | MissionType::AttackMove))
                            && sim.entities().attack_target_of(a.id)
                                .is_none_or(|t| t.object_id() == Some(e.id))))
                    && !reserve.contains(&a.id)
                    && !sim
                        .entities()
                        .get(a.id)
                        .is_some_and(|x| x.parasite().is_infested())
            })
            .filter(|a| {
                fighting_profile(profiles, a).is_some_and(|p| {
                    !p.parasite
                        && p.rate_vs(target) > 0
                        && distance_sq(a.cell, e.cell)
                            <= p.ground_range.saturating_add(4).saturating_pow(2)
                        && (distance_sq(a.cell, e.cell) <= p.ground_range.saturating_pow(2)
                            || unit_reaches(sim, profiles, a, e.cell, p.ground_range))
                })
            })
            .min_by_key(|a| (distance_sq(a.cell, e.cell), a.id))
        {
            orders.attack(state, &[gun], e);
            reserve.insert(gun.id);
        }
    }
}

pub(super) const SWAP: u8 = 25;

// The infected repair carrier cannot mend itself. Reserve a nearby spare
// while the gunner gets out. Check live boarding legality after unloading.
pub(super) fn transfer<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &'a View,
    profiles: &Profiles,
    state: &ArmyState,
    reserve: &BTreeSet<u64>,
    u: &Own,
    armor: usize,
) -> Option<(i32, &'a Own, Option<&'a Own>)> {
    use super::super::super::model::{Part, isqrt};
    let aboard = sim
        .entities()
        .get(u.id)?
        .passenger_role()
        .cargo()
        .and_then(|cargo| cargo.passengers().last().copied());
    if let Some(id) = aboard {
        let rider = sim.entities().get(id)?;
        if !profiles.repairs_in(u.type_id, rider.type_ref()) {
            return None;
        }
    }
    if aboard.is_none()
        && !state
            .orders
            .values()
            .any(|o| o.kind == SWAP && o.target == u.id)
    {
        return None;
    }
    view.own
        .iter()
        .filter_map(|car| {
            if car.id == u.id
                || car.in_team
                || car.docked
                || car.passengers != 0
                || car.deploy_transitioning
                || reserve.contains(&car.id)
                || distance_sq(car.cell, u.cell) > 8 * 8
                || !profiles
                    .get(car.type_id)
                    .is_some_and(|p| p.gunner && !p.no_manual_enter)
                || sim.entities().get(car.id)?.parasite().is_infested()
                || state.boarding.values().any(|&(dest, _)| dest == car.id)
            {
                return None;
            }
            let ready = |ty| {
                profiles
                    .part(Part::Gunner(car.type_id, ty))
                    .is_some_and(|kit| kit.repair[armor] > 0)
            };
            let (crew, start, speed, unload) = if let Some(id) = aboard {
                let ty = sim.entities().get(id)?.type_ref();
                let exit = crate::sim::commander_bridge::passenger_exit(sim, u.id)?;
                if !ready(ty)
                    || super::super::reachable_near(sim, profiles.get(ty)?.zone, exit, car.cell, 1)
                        .is_none()
                {
                    return None;
                }
                (None, u.cell, profiles.get(ty)?.speed, 15)
            } else {
                if !state.orders.get(&car.id).is_some_and(|o| {
                    o.kind == SWAP && o.target == u.id && view.frame.saturating_sub(o.frame) < 120
                }) {
                    return None;
                }
                let crew = view
                    .own
                    .iter()
                    .filter(|x| {
                        x.category == EntityCategory::Infantry
                            && !x.in_team
                            && !x.docked
                            && !reserve.contains(&x.id)
                            && distance_sq(x.cell, u.cell) <= 8 * 8
                            && ready(x.type_id)
                            && sim.can_enter_transport(rules, x.id, car.id)
                            && unit_reaches(sim, profiles, x, car.cell, 1)
                    })
                    .min_by_key(|x| (distance_sq(x.cell, u.cell), x.id))?;
                (Some(crew), crew.cell, profiles.get(crew.type_id)?.speed, 0)
            };
            let eta = unload + 15 + isqrt(distance_sq(start, car.cell)) * 60 / speed.max(1);
            Some((eta, car, crew))
        })
        .min_by_key(|(eta, car, _)| (*eta, car.id))
}

// The exiting infantryman first walks one more cell along the exit ray.
// Leave both squares clear and stop on the closest side of that walk.
pub(super) fn pickup(
    sim: &Simulation,
    profiles: &Profiles,
    u: &Own,
    car: &Own,
) -> Option<(u16, u16)> {
    let exit = crate::sim::commander_bridge::passenger_exit(sim, u.id)?;
    let next = |h: u16, x: u16| x.saturating_add_signed((i32::from(x) - i32::from(h)) as i16);
    let end = (next(u.cell.0, exit.0), next(u.cell.1, exit.1));
    let reach = reach_of(sim, profiles, car)?;
    [(-1, 0), (1, 0), (0, -1), (0, 1)]
        .into_iter()
        .filter_map(|(dx, dy)| {
            let cell = (end.0.checked_add_signed(dx)?, end.1.checked_add_signed(dy)?);
            (cell != exit
                && cell != u.cell
                && reaches(sim, reach, cell, 0)
                && sim.occupancy().get(cell.0, cell.1).is_none_or(|occ| {
                    occ.iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
                        .all(|o| o.entity_id == car.id)
                }))
            .then_some(cell)
        })
        .min_by_key(|&cell| (distance_sq(car.cell, cell), cell))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_remote_parasite_does_not_claim_a_bombardment_ship() {
    use super::super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    use crate::sim::vera_commander::view::Seen;
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &data.rules;
    let mut sim = rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    flood(&mut sim, rules, 64, (0..64).flat_map(|y| (30..64).map(move |x| (x, y))));
    let ship = sim.spawn_object("BSUB", "Russians", 39, 30, 0, rules).unwrap();
    let drone = sim.spawn_object("DRON", "Americans", 25, 30, 0, rules).unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let mut view = huts_view(90, vec![Own {
        type_id: sim.interner().get("BSUB").unwrap(),
        kind: Kind::Naval,
        hp: 1200,
        category: EntityCategory::Unit,
        ..engineer_at(ship, (39, 30))
    }], vec![]);
    view.owner = sim.interner().get("Russians").unwrap();
    view.seen.push(Seen {
        id: drone, type_id: sim.interner().get("DRON").unwrap(),
        owner: sim.interner().get("Americans").unwrap(), kind: Kind::Vehicle,
        cell: (25, 30), hp: 100, on_bridge: false, cargo: vec![], invulnerable: false,
    });
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 90, 90);
    let mut reserved = BTreeSet::new();
    cover(&sim, &view, &profiles, &mut state, &mut orders, &mut reserved);
    assert!(reserved.is_empty());
    assert!(!state.orders.contains_key(&ship));
    // The same threat near our base can request assistance.
    view.base_center = (20, 30);
    cover(&sim, &view, &profiles, &mut state, &mut orders, &mut reserved);
    assert!(reserved.contains(&ship));
}
