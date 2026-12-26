//! Give an isolated derrick its own infantry before sending more transports.
use super::*;
use crate::rules::object_type::FactoryType;
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::commander_bridge::PlayerBuildRoster;
use crate::sim::commander_state::Plan;
use crate::sim::production::ProductionCategory;

fn barracks(profiles: &Profiles, u: &Own) -> bool {
    profiles
        .get(u.type_id)
        .is_some_and(|p| p.factory == Some(FactoryType::InfantryType))
}

fn oil(profiles: &Profiles, id: InternedId) -> bool {
    profiles.get(id).is_some_and(|p|p.cash_site)
}

fn guard(profiles:&Profiles,id:InternedId)->bool{
    profiles.get(id).is_some_and(|p|p.kind==Kind::Infantry && !p.flies && !p.c4 && !p.spy
        && !p.detect_disguise && p.cost<=400 && p.hits_ground())
}

pub(super) fn defend(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    for derrick in view.own.iter().filter(|u| {
        u.kind.building()
            && oil(profiles, u.type_id)
            && distance_sq(u.cell, view.base_center) > 25 * 25
    }) {
        let Some(reach) = infantry_reach_near(sim, derrick.cell) else {
            continue;
        };
        for soldier in view
            .army()
            .filter(|u| {
                u.kind == Kind::Infantry
                    && !u.in_team
                    && !u.docked
                    && guard(profiles, u.type_id)
                    && distance_sq(u.cell, derrick.cell) <= 12 * 12
                    && reaches(sim, reach, u.cell, 0)
            })
            .take(3)
        {
            if orders.held(soldier.id) {
                continue;
            }
            if soldier.mission != Some(MissionType::Attack) && !soldier.deployed {
                if distance_sq(soldier.cell, derrick.cell) > 5 * 5 {
                    let at = toward(derrick.cell, soldier.cell, 3);
                    if let Some(post) = reach_cell(sim, reach, at, 2) {
                        orders.move_to_exact(state, soldier, post);
                    }
                } else if soldier.mission != Some(MissionType::AreaGuard) {
                    orders.guard_area(state, soldier, derrick.cell);
                }
            }
            orders.hold(soldier.id);
        }
    }
}

pub(super) fn local(_sim: &Simulation, view: &View, profiles: &Profiles, b: &Own) -> bool {
    barracks(profiles, b)
        && distance_sq(b.cell, view.base_center) > 25 * 25
        && view.own.iter().any(|u| {
            u.kind.building() && oil(profiles, u.type_id) && distance_sq(u.cell, b.cell) <= 16 * 16
        })
}

pub(in super::super) fn train(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    roster: &PlayerBuildRoster<'_>,
    state: &ArmyState,
    plan: &mut Plan,
    orders: &mut Orders<'_>,
) {
    let online = |u: &&Own| {
        barracks(profiles, u)
            && sim
                .entities()
                .get(u.id)
                .is_some_and(|e| e.building_online() && !e.in_construction_bstate())
    };
    let Some(home) = view
        .own
        .iter()
        .filter(online)
        .min_by_key(|b| distance_sq(view.base_center, b.cell))
    else {
        return;
    };
    let cash = crate::sim::credit_income::available_money(sim.houses(), view.owner);
    let emergency = view
        .contacts()
        .any(|e| e.kind.fights() && distance_sq(e.cell, view.base_center) < 22 * 22);
    let queue = sim
        .production()
        .factories()
        .holders_insertion_ordered()
        .filter(|(_, f)| f.owner() == view.owner && f.category() == ProductionCategory::Infantry)
        .find_map(|(_, f)| f.object().map(|o| o.type_id));

    for b in view
        .own
        .iter()
        .filter(online)
        .filter(|b| b.id != home.id && local(sim, view, profiles, b))
    {
        let Some(reach) = infantry_reach_near(sim, b.cell) else {
            continue;
        };
        let nearby = |cell| distance_sq(cell, b.cell) <= 20 * 20 && reaches(sim, reach, cell, 3);
        let needs_engineer = view.tech.iter().any(|&(id, c)| {
            nearby(c)
                && sim
                    .entities()
                    .get(id)
                    .is_some_and(|e| oil(profiles, e.type_ref()))
                && !hut_given_up(state, id, view.frame)
                && !state.hut_trips.values().any(|t| t.hut == id)
                && !view.contacts().any(|e| {
                    (e.kind.fights() || e.kind == Kind::Defense) && distance_sq(e.cell, c) <= 64
                })
        }) && !view
            .own
            .iter()
            .any(|u| u.kind == Kind::Engineer && nearby(u.cell));
        let guards = view
            .army()
            .filter(|u| u.kind == Kind::Infantry && !u.in_team && !u.docked && guard(profiles,u.type_id) && nearby(u.cell))
            .count();
        if emergency || (!needs_engineer && (guards >= 3 || cash < 1500 && queue.is_none())) {
            continue;
        }
        let Some((index, ty)) = profiles
            .production_candidates(UnitChoiceKind::Infantry)
            .iter()
            .find_map(|&(index, id, _)| {
                let obj = sim.interner().object_type(id, rules)?;
                let wanted = if needs_engineer {
                    profiles.get(id)?.kind == Kind::Engineer
                } else {
                    guard(profiles, id)
                };
                (wanted
                    && roster.can_build(sim, rules, obj)
                    && (queue == Some(id) || cash >= plan.reserve.saturating_add(obj.cost)))
                .then_some((index as i32, id))
            })
        else {
            continue;
        };
        if queue.is_some_and(|id| id != ty) {
            continue;
        }
        plan.infantry.retain(|&i| i != index);
        plan.infantry.insert(0, index);
        plan.lead[2] = 1;
        plan.near[2] = 0;
        if !sim.production().is_primary_factory(b.id) {
            orders.push([Command::TogglePrimaryFactory { entity_id: b.id }]);
            if let Some(cell) = reach_cell(sim, reach, b.cell, 4) {
                orders.rally(vec![b.id], cell);
            }
        }
        return;
    }
    if !sim.production().is_primary_factory(home.id)
        && view.own.iter().any(|b| {
            barracks(profiles, b)
                && sim.production().is_primary_factory(b.id)
                && (local(sim, view, profiles, b)
                    || (distance_sq(home.cell, b.cell) > 25 * 25
                        && infantry_reach_near(sim, home.cell)
                            .is_some_and(|r| !reaches(sim, r, b.cell, 4))))
        })
    {
        orders.push([Command::TogglePrimaryFactory { entity_id: home.id }]);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn remote_barracks_trains_an_engineer_then_a_guard() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules=RuleSet::from_ini(&clear_ground_ini("[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=NAHAND\n1=CAOILD\n[NAHAND]\nStrength=500\nFactory=InfantryType\nTechLevel=1\nOwner=Americans,Russians\n[CAOILD]\nProduceCashAmount=20\nProduceCashDelay=30\nStrength=1000\nNeedsEngineer=yes\n[InfantryTypes]\n0=E2\n1=SENGINEER\n[E2]\nPrimary=Rifle\nStrength=125\nTechLevel=1\nOwner=Americans,Russians\nSpeed=4\nPrerequisite=NAHAND\nCost=100\n[SENGINEER]\nStrength=75\nSpeed=4\nPrerequisite=NAHAND\nEngineer=yes\nTechLevel=1\nOwner=Americans,Russians\nCost=500\n[Rifle]\nDamage=20\nROF=15\nRange=4\nProjectile=Shot\nWarhead=AP\n[Shot]\nAG=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n")).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .add_credits(4000);
    sim.spawn_object("NAHAND", "Russians", 10, 24, 0, &rules)
        .unwrap();
    let forward = sim
        .spawn_object("NAHAND", "Russians", 48, 24, 0, &rules)
        .unwrap();
    sim.spawn_object("CAOILD", "Russians", 46, 25, 0, &rules)
        .unwrap();
    let goal = sim
        .spawn_object("CAOILD", "Americans", 51, 25, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.base_center = (10, 24);
    view.tech = vec![(goal, (51, 25))];
    let roster = PlayerBuildRoster::of(&sim, &rules, owner);
    let run = |v: &View| {
        let mut plan = Plan::default();
        let mut orders = Orders::new(owner, 1, 1);
        train(
            &sim,
            &rules,
            v,
            &profiles,
            &roster,
            &ArmyState::default(),
            &mut plan,
            &mut orders,
        );
        assert!(
            orders
                .groups()
                .iter()
                .flatten()
                .any(|o| o.payload == Command::TogglePrimaryFactory { entity_id: forward })
        );
        plan.infantry.first().copied()
    };
    assert_eq!(run(&view), Some(1));
    view.tech.clear();
    assert_eq!(run(&view), Some(0));
}
