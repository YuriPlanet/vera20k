//! Recycle spare captives and wounded units. Keep valuable captures by
//! withdrawing their mobile controllers until the control links disappear.
mod infestation;
mod rescue;
mod overload;

use super::super::{
    model::{Kind, Profiles, distance_sq},
    view::{Own, View},
};
use super::jobs::Job;
use super::{ArmyState, Orders, reach_cell, reach_of, reaches};
use crate::map::entities::EntityCategory;
use crate::rules::{mission_data::MissionType, ruleset::RuleSet};
use crate::sim::world::Simulation;
use std::collections::{BTreeMap, BTreeSet};

fn wounded(hp: i32, max: i32) -> bool {
    hp > 0 && hp.saturating_mul(2) < max
}

// Check the live rank, not the health pulse on this particular frame.
// A veteran may acquire this ability while returning to the base.
fn can_recover(sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
    sim.entities().get(id).is_some_and(|e| {
        sim.interner().object_type(e.type_ref(), rules)
            .is_some_and(|ty| crate::sim::combat::veterancy::holds_self_heal(e, ty))
    })
}

fn quiet(view: &View, profiles: &Profiles, cell: (u16, u16), range: i32) -> bool {
    !view.contacts().any(|e| {
        profiles.get(e.type_id).is_some_and(|p| {
            let r = p.ground_range.max(range).max(6).saturating_add(2);
            (p.hits_ground() || e.kind.fights()) && distance_sq(cell, e.cell) <= r.saturating_mul(r)
        })
    })
}

// Ordinary captures and wounded defenders stay on the line. Unlimited
// controllers still need free slots to stop overload damage.
fn keep_fighting(unlimited: bool, attacking: bool, assigned: bool, exposed: bool) -> bool {
    !unlimited && (attacking || assigned || exposed)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_live_defense_keeps_ordinary_captives_and_wounded_units() {
    assert!(keep_fighting(false, true, false, false));
    assert!(keep_fighting(false, false, true, false));
    assert!(keep_fighting(false, false, false, true));
    assert!(!keep_fighting(true, true, true, true));
    assert!(!keep_fighting(false, false, false, false));
    assert!(wounded(49, 100));
    assert!(!wounded(50, 100));
}

fn useful(kind: Kind, p: &super::super::model::Profile) -> bool {
    matches!(kind, Kind::Mcv | Kind::Harvester | Kind::Engineer)
        || kind.building()
        || p.spy
        || p.c4
        || p.can_c4
        // A loaded transport refunds its cargo too. Neither the cost of
        // the hull nor a soldier's deployed AA range warrants a control slot.
        || (kind != Kind::Infantry
            && p.passengers == 0
            && (p.hits_ground() || p.hits_air())
            && (p.cost >= 1500 || (p.cost >= 1200 && p.ground_range >= 9)))
}

fn infestation_retreat(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    u: &Own,
) -> Option<(u16, u16)> {
    let reach = reach_of(sim, profiles, u)?;
    // A mod may break a control link when its owner moves out of range.
    let limit =
        crate::sim::commander_bridge::control_limit(sim.interner().object_type(u.type_id, rules)?);
    let manager = sim.entities().get(u.id)?.capture_manager()?;
    let avoid = super::StructureAvoidance::new(sim, rules, view, profiles);
    std::iter::once(view.base_center)
        .chain(
            view.own
                .iter()
                .filter(|b| b.kind.building())
                .map(|b| b.cell),
        )
        .filter_map(|c| reach_cell(sim, reach, c, 5))
        .filter_map(|c| avoid.snap_cell_for_unit(u, c))
        .filter(|&c| {
            !rules.phobos()
                || limit <= 0
                || manager.victims().all(|v| {
                    view.unit(v).is_some_and(|unit| {
                        i64::from(distance_sq(c, unit.cell)) * 256 * 256
                            <= i64::from(limit) * i64::from(limit)
                    })
                })
        })
        .filter(|&c| quiet(view, profiles, c, 0))
        .min_by_key(|&c| (distance_sq(view.base_center, c), distance_sq(u.cell, c), c))
}

pub(crate) fn plan(
    sim: &Simulation,
    rules: &RuleSet,
    view: &mut View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) -> Option<i32> {
    let mut links = BTreeMap::new();
    let mut plants = Vec::new();
    for u in &view.own {
        let Some(e) = sim.entities().get(u.id) else {
            continue;
        };
        if let Some(manager) = e.capture_manager() {
            for id in manager.victims() {
                links.insert(id, u.id);
            }
        }
        if u.kind.building()
            && e.building_online()
            && !e.in_construction_bstate()
            && !matches!(
                u.mission,
                Some(MissionType::Selling | MissionType::Construction)
            )
            && let Some(t) = sim.interner().object_type(u.type_id, rules)
            && (t.grinding || (rules.ra2() && t.cloning))
        {
            plants.push((u, t.grinding));
        }
    }
    let mut reserve = overload::resolve(sim, rules, view, profiles, state, orders, &links, &plants);
    // Exclude existing jobs from all helper pools, including rescues.
    // Only new assignments from this planner are committed below.
    reserve.extend(view.own.iter().filter(|u| orders.jobs.owner(u.id).is_some()).map(|u| u.id));
    let mut recycling = BTreeSet::new();
    let engaged = |u: &Own, state: &ArmyState| {
        let controller = links.get(&u.id);
        let Some(p) = profiles.get(u.type_id) else { return false };
        // A routine captive with a short legal trip can leave the
        // fight. A distant depot does not take a gun out of combat.
        if controller.is_some() && !useful(u.kind, p)
            && plants.iter().any(|&(plant, grinder)| {
                distance_sq(u.cell, plant.cell) <= 12 * 12
                    && (if grinder {
                        crate::sim::commander_bridge::accepts_salvage(sim, rules, plant.id, u.id)
                    } else { u.category == EntityCategory::Infantry })
                    && super::unit_reaches(sim, profiles, u, plant.cell, 2)
            })
        {
            return false;
        }
        let unlimited = controller.is_some_and(|&id| sim.entities().get(id)
            .and_then(|e| e.capture_manager()).is_some_and(|m| m.infinite()));
        (controller.is_some() || wounded(u.hp, p.hp))
            && keep_fighting(unlimited, u.mission == Some(MissionType::Attack),
                super::out_with_attack(state, u.id) || state.raiders.contains_key(&u.id),
                !quiet(view, profiles, u.cell, p.ground_range.max(12)))
    };
    // The Grinder refunds passengers and the attached parasite separately.
    // Keep the load intact and claim the host before ordinary drone rescue.
    for u in view.own.iter().filter(|u| links.contains_key(&u.id)) {
        if reserve.contains(&u.id) || u.category != EntityCategory::Unit
            || u.docked || u.airborne || u.deploy_transitioning || u.invulnerable
            || (u.in_team && crate::sim::commander_bridge::in_team(sim, u.id))
            || !sim.entities().get(u.id).is_some_and(|e| {
                (u.passengers > 0 || e.parasite().is_infested())
                    && !e.capture_manager().is_some_and(|m| m.has_any())
            })
            || !profiles.get(u.type_id).is_some_and(|p| p.speed > 0 && !p.flies && !p.naval)
        {
            continue;
        }
        let reach = reach_of(sim, profiles, u);
        let Some(p) = profiles.get(u.type_id) else { continue };
        if engaged(u, state) && !sim.entities().get(u.id).is_some_and(|e| e.parasite().is_infested()) {
            continue;
        }
        let budget = crate::sim::commander_bridge::bite_budget(sim, rules, u.id, u.hp, p.armor);
        if let Some((plant, _)) = plants.iter()
            .filter(|(b, grinder)| *grinder
                && budget.is_none_or(|(life, _)| infestation::travel(distance_sq(u.cell, b.cell), 1, p.speed) < life)
                && crate::sim::commander_bridge::accepts_salvage(sim, rules, b.id, u.id)
                && reach.map_or_else(|| sim.zone_grid().is_none(), |r| reaches(sim, r, b.cell, 2)))
            .min_by_key(|(b, _)| (distance_sq(b.cell, u.cell), b.id))
        {
            route_salvage(sim, view, state, orders, u, plant, reach);
            recycling.insert(u.id);
            reserve.insert(u.id);
        }
    }
    let depot = infestation::respond(sim, rules, view, profiles, state, orders, &mut reserve);
    if plants.is_empty() && links.is_empty() && reserve.is_empty() {
        return depot;
    }
    let mut protect = BTreeSet::new();
    for u in &view.own {
        let controller = links.get(&u.id);
        let Some(p) = profiles.get(u.type_id) else {
            continue;
        };
        if orders.jobs.owner(u.id).is_some() {
            continue;
        }
        if controller.is_none() && !reserve.contains(&u.id)
            && (wounded(u.hp, p.hp) || u.mission == Some(MissionType::Eaten))
            && can_recover(sim, rules, u.id)
        {
            // Self-healing only cancels disposal motivated by damage. A
            // conversion batch deliberately sends healthy units here too.
            if !orders.held(u.id) && state.orders.get(&u.id).is_some_and(|last| {
                plants.iter().any(|(plant, _)| plant.id == last.target)
                    && ((last.kind == SCRAP_WOUNDED && u.mission == Some(MissionType::Eaten))
                        || (last.kind == APPROACH_GRINDER && u.mission == Some(MissionType::Move)))
            }) {
                orders.push([crate::sim::command::Command::Stop { entity_id: u.id }]);
                state.orders.remove(&u.id);
                reserve.insert(u.id);
            }
            continue;
        }
        let fighting = engaged(u, state);
        let spare = !fighting && controller.is_some() && !useful(u.kind, p)
            && (u.category == EntityCategory::Infantry || plants.iter().any(|(b, grinder)| {
                *grinder && crate::sim::commander_bridge::accepts_salvage(sim, rules, b.id, u.id)
                    && reach_of(sim, profiles, u).map_or_else(|| sim.zone_grid().is_none(),
                        |r| reaches(sim, r, b.cell, 2))
            }));
        if let Some(&id) = controller
            && !spare
        {
            protect.insert(id);
        }
        if reserve.contains(&u.id) {
            continue;
        }
        if controller.is_some() && !spare {
            // A stock disposal roll can precede our first think. Cancel it
            // only for a healthy, useful captive outside a scripted team.
            if u.in_team
                && !u.docked
                && (fighting || !wounded(u.hp, p.hp))
                && !crate::sim::commander_bridge::in_team(sim, u.id)
                && super::super::capture_fate::bound_for_fate(sim, rules, view.owner, u.id)
            {
                orders.push([crate::sim::command::Command::Stop { entity_id: u.id }]);
                reserve.insert(u.id);
            }
        }
        if fighting {
            continue;
        }
        // A reactor trip assigned at capture can yield to a legal sale.
        // Scripted teams and existing Grinder trips keep their orders.
        let leaving_for_power = spare
            && u.in_team
            && !crate::sim::commander_bridge::in_team(sim, u.id)
            && sim.entities().mission(u.id).is_some_and(|m| {
                let current = if m.queued() == crate::sim::mission::MissionId::NONE {
                    m.current()
                } else {
                    m.queued()
                };
                current.known() == Some(MissionType::Enter)
            });
        if (u.in_team && !leaving_for_power)
            || u.docked
            || (u.passengers != 0 && !spare)
            || u.airborne
            || u.invulnerable
            || u.deploy_transitioning
            || !matches!(u.category, EntityCategory::Infantry | EntityCategory::Unit)
            || plants.is_empty()
            || sim
                .entities()
                .get(u.id)
                .and_then(|e| e.capture_manager())
                .is_some_and(|m| m.has_any())
        {
            continue;
        }
        if !spare
            && (!wounded(u.hp, p.hp)
                || matches!(u.mission, Some(MissionType::Attack))
                || !quiet(view, profiles, u.cell, p.ground_range))
        {
            continue;
        }
        if p.flies || p.speed <= 0 || p.zone == crate::rules::locomotor_type::MovementZone::Water {
            continue;
        }
        let reach = reach_of(sim, profiles, u);
        if let Some((building, _)) = plants
            .iter()
            .filter(|(b, grinding)| {
                (if *grinding {
                    crate::sim::commander_bridge::accepts_salvage(sim, rules, b.id, u.id)
                } else {
                    u.category == EntityCategory::Infantry
                }) && reach
                    .map_or_else(|| sim.zone_grid().is_none(), |r| reaches(sim, r, b.cell, 2))
            })
            .min_by_key(|(b, _)| (distance_sq(b.cell, u.cell), b.id))
        {
            route_salvage(sim, view, state, orders, u, building, reach);
            recycling.insert(u.id);
            if controller.is_none()
                && let Some(last) = state.orders.get_mut(&u.id)
                && last.target == building.id && last.kind == super::ENTER
            {
                last.kind = SCRAP_WOUNDED;
            }
            reserve.insert(u.id);
        }
    }
    for id in protect {
        let Some(u) = view.unit(id) else { continue };
        if reserve.contains(&id)
            || u.in_team
            || u.docked
            || !matches!(u.kind, Kind::Infantry | Kind::Vehicle)
        {
            continue;
        }
        if let Some(cell) = infestation_retreat(sim, rules, view, profiles, u) {
            if distance_sq(cell, u.cell) > 9
                || !quiet(view, profiles, u.cell, 0)
                || matches!(u.mission, Some(MissionType::Move | MissionType::Attack))
            {
                orders.move_to(state, &[u], cell);
            }
            reserve.insert(id);
        }
    }
    if !plants.is_empty() {
        neutrals(
            sim,
            rules,
            view,
            profiles,
            &plants,
            &mut reserve,
            state,
            orders,
        );
    }
    for u in &mut view.own {
        if reserve.contains(&u.id) && orders.jobs.owner(u.id).is_none() {
            let job = if recycling.contains(&u.id) { Job::Recycling } else { Job::Rescue };
            orders.dedicate(u, job);
            state.raiders.remove(&u.id);
        }
    }
    depot
}

/// Spare controllers may pick up nearby neutral units. Never send a controller
/// away from a fight or occupy the last slot of one already holding a captive.
fn neutrals(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    plants: &[(&Own, bool)],
    reserve: &mut BTreeSet<u64>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    use super::super::model::isqrt;
    let Some(civilian) = crate::sim::commander_bridge::civilian_house(sim, rules).filter(|id| {
        *id != view.owner && sim.houses().get(id).is_some_and(|h| h.multiplay_passive())
    }) else {
        return;
    };
    let mut picked = BTreeSet::new();
    for u in &view.own {
        if reserve.contains(&u.id)
            || u.in_team
            || u.docked
            || u.airborne
            || u.deployed
            || u.passengers != 0
            || !matches!(u.kind, Kind::Infantry | Kind::Vehicle)
            || !sim
                .entities()
                .get(u.id)
                .and_then(|e| e.capture_manager())
                .is_some_and(|m| !m.has_any())
            || !sim
                .interner()
                .object_type(u.type_id, rules)
                .and_then(|ty| ty.weapon_at(0))
                .and_then(|id| rules.weapon(id))
                .and_then(|w| rules.weapon_warhead(w))
                .is_some_and(|w| w.mind_control)
            || !quiet(view, profiles, u.cell, 14)
        {
            continue;
        }
        let Some(p) = profiles.get(u.type_id) else {
            continue;
        };
        let Some(reach) = reach_of(sim, profiles, u) else {
            continue;
        };
        let entities = sim.entities();
        let target = (0..entities.slot_ids().len())
            .filter_map(|i| {
                let live = entities.live_slot(i)?;
                if live.owner() != civilian || live.status().in_limbo() || !live.hot().is_alive() {
                    return None;
                }
                let e = live.entity()?;
                let id = e.stable_id();
                let cell = (e.position.rx(), e.position.ry());
                let distance = distance_sq(u.cell, cell);
                if distance > 24 * 24
                    || picked.contains(&id)
                    || !matches!(
                        e.category(),
                        EntityCategory::Infantry | EntityCategory::Unit
                    )
                    || sim
                        .entities()
                        .passenger_role(e.stable_id())
                        .cargo()
                        .is_some_and(|c| c.count() != 0)
                {
                    return None;
                }
                let t = profiles.get(e.type_ref())?;
                if t.flies
                    || t.speed <= 0
                    || t.naval
                    || p.rate_vs(t) == 0
                    || t.immune_psionics
                    || useful(t.kind, t)
                    || !reaches(sim, reach, cell, p.ground_range.clamp(1, 12))
                    || !quiet(view, profiles, cell, 8)
                {
                    return None;
                }
                let home = plants
                    .iter()
                    .filter_map(|&(b, _)| {
                        let value = crate::sim::commander_bridge::neutral_salvage(
                            sim, rules, u.id, id, b.id,
                        )?;
                        let trip = distance_sq(cell, b.cell);
                        if trip > 40 * 40
                            || super::reachable_near(sim, t.zone, cell, b.cell, 2).is_none()
                        {
                            return None;
                        }
                        Some(
                            i64::from(value) * 100
                                / (8 + i64::from(isqrt(distance)) + i64::from(isqrt(trip))),
                        )
                    })
                    .max()?;
                Some((home, std::cmp::Reverse(id)))
            })
            .max();
        if let Some((_, std::cmp::Reverse(id))) = target {
            orders.issue_attack(state, &[u], id);
            picked.insert(id);
            reserve.insert(u.id);
        }
    }
}

// Hovercraft can finish an Eaten order on a neighbouring cell after
// pathfinding replaces the building destination. Sending the same click
// from there leaves the vehicle parked across the entrance.
const APPROACH_GRINDER: u8 = 40;
const SCRAP_WOUNDED: u8 = 41;

fn lost_entrance(age: u32, distance: i32, navigating: bool, mission: Option<MissionType>) -> bool {
    !navigating && age >= 90 && distance <= 36
        && matches!(mission, Some(MissionType::Eaten | MissionType::Guard | MissionType::Hunt))
}

fn route_salvage(sim: &Simulation, view: &View, state: &mut ArmyState, orders: &mut Orders<'_>,
    u: &Own, plant: &Own, reach: Option<super::Reach>) {
    if u.category == EntityCategory::Unit && let Some(last) = state.orders.get(&u.id) {
        let age = view.frame.saturating_sub(last.frame);
        if last.kind == APPROACH_GRINDER && last.target == plant.id && age < 150
            && (age < 30 || u.mission == Some(MissionType::Move)) {
            return;
        }
        if matches!(last.kind, super::ENTER | SCRAP_WOUNDED) && last.target == plant.id
            && lost_entrance(age, distance_sq(u.cell,plant.cell),
                sim.entities().get(u.id).is_some_and(|e| e.navigation.nav_com().is_some()), u.mission)
        {
            let (x,y) = plant.cell;
            let offsets = [(4,0),(0,4),(-4,0),(0,-4)];
            let start = (view.frame / 180 + u.id as u32 % 4) as usize;
            let at = (0..4).find_map(|n| {
                let (dx,dy)=offsets[(start+n)%4];
                let cell=(x.checked_add_signed(dx)?,y.checked_add_signed(dy)?);
                (distance_sq(cell,u.cell) > 9 && !orders.blocks_ground_cell(cell,false)
                    && reach.is_some_and(|r| reaches(sim,r,cell,0))
                    && !view.own.iter().any(|other| other.cell == cell)).then_some(cell)
            });
            if let Some(cell)=at {
                orders.move_to_exact(state,u,cell);
                state.orders.insert(u.id,super::LastOrder{kind:APPROACH_GRINDER,target:plant.id,frame:view.frame});
                return;
            }
            state.orders.remove(&u.id);
        }
    }
    if let Some(o) = state.orders.get_mut(&u.id)
        && o.kind == SCRAP_WOUNDED && o.target == plant.id
    {
        // The order issuer compares the actual click when suppressing duplicates.
        o.kind = super::ENTER;
    }
    orders.recycle(state,u,plant.id);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn only_a_stranded_vehicle_retries_grinder_entry() {
    let eaten=Some(MissionType::Eaten);
    assert!(lost_entrance(120,2,false,eaten));
    assert!(!lost_entrance(120,2,true,eaten));
    assert!(!lost_entrance(30,2,false,eaten));
    assert!(!lost_entrance(120,80,false,eaten));
    assert!(!lost_entrance(120,2,false,Some(MissionType::Attack)));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn recycling_respects_innate_and_rank_granted_healing() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=SCOUT\n1=MEDIC\n2=PLAIN\n\
         [SCOUT]\nStrength=300\nSpeed=5\nEliteAbilities=SELF_HEAL\n\
         [MEDIC]\nStrength=300\nSpeed=5\nSelfHealing=yes\n\
         [PLAIN]\nStrength=300\nSpeed=5\n",
    )).unwrap();
    let mut sim = rival_arena(&rules, 5);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    for (x, name, innate, elite) in [(11,"SCOUT",false,true),(13,"MEDIC",true,true),(15,"PLAIN",false,false)] {
        let id = sim.spawn_object(name,"Americans",x,14,0,&rules).unwrap();
        assert_eq!(can_recover(&sim,&rules,id), innate, "{name}");
        sim.entity_mut_for_test(id).unwrap().veterancy.set_elite();
        assert_eq!(can_recover(&sim,&rules,id), elite, "{name}");
    }
}
