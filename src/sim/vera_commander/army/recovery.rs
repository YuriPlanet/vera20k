//! Withdraw before a vehicle loses its last escape window. During a lull
//! let even minor damage compete for the house's available repair slots.
use super::*;

fn needs_service(hp: i32, max: i32, incoming: i64, resting: bool) -> bool {
    let max = i64::from(max);
    let hp = i64::from(hp);
    hp > 0 && hp < max && (resting || hp * 100 <= (55 * max + incoming * 75 / 10).min(80 * max))
}

pub(super) fn pull_back(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) -> BTreeSet<u64> {
    let mut resting = BTreeSet::new();
    // Respect earlier trips, including an airfield jet already sent to
    // the same facility but not yet in radio contact with it.
    let mut used: BTreeSet<_> = state
        .orders
        .iter()
        .filter_map(|(&id, o)| {
            let actor = view.unit(id)?;
            (actor.kind == Kind::Air
                && view.frame.saturating_sub(o.frame) < 900
                && view.unit(o.target).is_some_and(|b| b.kind.building()))
            .then_some(o.target)
        })
        .collect();
    let fire = |cell, p: &Profile| {
        view.contacts()
            .filter_map(|e| {
                let t = profiles.get(e.type_id)?;
                let range = if p.flies { t.air_range } else { t.ground_range };
                (range > 0 && distance_sq(e.cell, cell) <= (range + 3).pow(2)).then(|| t.rate_vs(p))
            })
            .sum::<i64>()
    };
    let bays: Vec<_> = view
        .own
        .iter()
        .filter_map(|b| {
            if !b.kind.building() {
                return None;
            }
            let t = sim.interner().object_type(b.type_id, rules)?;
            if !t.unit_repair || t.helipad {
                return None;
            }
            let e = sim.entities().get(b.id)?;
            (e.building_online() && !e.in_construction_bstate()).then_some((b, t.naval, e))
        })
        .collect();
    let mut wounded: Vec<_> = view
        .army()
        .filter_map(|u| {
            let p = profiles.get(u.type_id)?;
            if orders.held(u.id) || u.hp >= p.hp
                || p.organic
                || u.invulnerable
                || p.airport_bound
                || u.in_team
                || p.flies
                || !matches!(u.kind, Kind::Vehicle | Kind::Naval)
            {
                return None;
            }
            Some((u, p))
        })
        .collect();
    wounded.sort_by_key(|(u, p)| (i64::from(u.hp) * 1000 / i64::from(p.hp.max(1)), u.id));
    for (u, p) in wounded {
        if u.docked || u.deploy_transitioning {
            resting.insert(u.id);
            orders.hold(u.id);
            continue;
        }
        let incoming = fire(u.cell, p);
        let naval = u.kind == Kind::Naval || p.naval;
        let engaged = u.mission == Some(MissionType::Attack)
            || (naval
                && state.naval_target.is_some()
                && state
                    .orders
                    .get(&u.id)
                    .is_some_and(|o| matches!(o.kind, ATTACK | ATTACK_MOVE | MOVE)));
        let quiet = incoming == 0
            && !engaged
            && (!out_with_attack(state, u.id) || distance_sq(u.cell, view.base_center) <= 18 * 18);
        let returning = state.orders.get(&u.id).is_some_and(|o| {
            o.kind == ENTER
                && bays.iter().any(|(b, _, _)| o.target == b.id)
                && view.frame.saturating_sub(o.frame) < 900
        });
        if !needs_service(u.hp, p.hp, incoming, quiet || returning) {
            continue;
        }
        let reach = reach_of(sim, profiles, u);
        let reachable = |cell| reach.is_none_or(|r| reaches(sim, r, cell, 4));
        let bay = bays
            .iter()
            .filter(|(b, sea, e)| {
                *sea == naval
                    && !used.contains(&b.id)
                    && e.seldom.radio_contacts.has_free_or(u.id)
                    && reachable(b.cell)
                    && fire(b.cell, p) == 0
            })
            .min_by_key(|(b, _, _)| {
                (
                    state
                        .orders
                        .get(&u.id)
                        .is_none_or(|o| o.kind != ENTER || o.target != b.id),
                    distance_sq(u.cell, b.cell),
                    b.id,
                )
            });
        let mechanic = view
            .army()
            .filter(|m| {
                !naval
                    && m.id != u.id
                    && !m.docked
                    && !orders.held(m.id)
                    && fighting_profile(profiles, m).is_some_and(|kit| {
                        kit.repairs() && kit.repair[p.armor] > 0 && fire(m.cell, kit) == 0
                    })
                    && reachable(m.cell)
            })
            .min_by_key(|m| (distance_sq(u.cell, m.cell), m.id));
        if let Some(m) = mechanic.filter(|m| {
            bay.is_none_or(|(b, _, _)| distance_sq(m.cell, u.cell) < distance_sq(b.cell, u.cell))
        }) {
            if distance_sq(u.cell, m.cell) > 9 || incoming > 0 {
                orders.move_to(state, &[u], toward(m.cell, u.cell, 1));
            } else {
                if !u.deployed && matches!(u.mission, Some(MissionType::Attack | MissionType::Move))
                {
                    orders.push([Command::Stop { entity_id: u.id }]);
                    state.orders.remove(&u.id);
                }
                orders.issue_attack(state, &[m], u.id);
            }
            orders.hold(m.id);
            resting.insert(m.id);
        } else if let Some((b, _, _)) = bay {
            orders.enter(state, &[u], b.id);
            used.insert(b.id);
        } else if incoming > 0 {
            let dest = if naval {
                bays.iter()
                    .filter(|(_, sea, _)| *sea)
                    .min_by_key(|(b, _, _)| distance_sq(u.cell, b.cell))
                    .map_or(view.base_center, |(b, _, _)| b.cell)
            } else {
                view.base_center
            };
            let goal = toward(u.cell, dest, 10.min(isqrt(distance_sq(u.cell, dest))));
            let Some(cell) = reach
                .map_or(Some(goal), |r| reach_cell(sim, r, goal, 5))
                .filter(|&c| fire(c, p) < incoming)
            else {
                continue;
            };
            orders.move_to(state, &[u], cell);
        } else {
            continue;
        }
        resting.insert(u.id);
        orders.hold(u.id);
    }
    resting
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn withdraw_earlier_under_fire_and_top_up_in_quiet() {
    assert!(!needs_service(280, 400, 0, false));
    assert!(needs_service(280, 400, 1000, false));
    assert!(!needs_service(350, 400, 5000, false));
    assert!(needs_service(219, 400, 0, false));
    assert!(needs_service(399, 400, 0, true));
    assert!(!needs_service(400, 400, 0, true));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_scratched_tank_uses_a_land_bay_and_a_ship_uses_the_yard() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n1=SHIP\n[BuildingTypes]\n0=DEPOT\n1=YARD\n\
        [TANK]\nStrength=300\nSpeed=5\n[TANK2]\nStrength=300\n\
        [SHIP]\nStrength=300\nSpeed=7\nNaval=yes\n\
        [DEPOT]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n\
        [YARD]\nStrength=1000\nNaval=yes\nUnitRepair=yes\nNumberOfDocks=1\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let depot = sim
        .spawn_object("DEPOT", "Russians", 20, 22, 0, &rules)
        .unwrap();
    let yard = sim
        .spawn_object("YARD", "Russians", 24, 22, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let obj = |id, name, kind, x| Own {
        type_id: sim.interner().get(name).unwrap(),
        kind,
        hp: 299,
        ..engineer_at(id, (x, 22))
    };
    let view = huts_view(
        90,
        vec![
            obj(depot, "DEPOT", Kind::Building, 20),
            obj(yard, "YARD", Kind::Building, 24),
            obj(80, "TANK", Kind::Vehicle, 25),
            obj(81, "SHIP", Kind::Naval, 19),
        ],
        vec![],
    );
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 90, 90);
    let resting = pull_back(&sim, &rules, &view, &profiles, &mut state, &mut orders);
    assert_eq!(resting, BTreeSet::from([80, 81]));
    assert_eq!(state.orders[&80].target, depot);
    assert_eq!(state.orders[&81].target, yard);
    let mut view = view;
    view.own[3].mission = Some(MissionType::Attack);
    view.own[2].kind = Kind::Air;
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 100, 100);
    assert!(pull_back(&sim, &rules, &view, &profiles, &mut state, &mut orders).is_empty());
}
