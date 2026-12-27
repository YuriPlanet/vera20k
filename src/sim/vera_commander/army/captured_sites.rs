//! Sell enemy base buildings as soon as the normal sell action is legal.
//! An ownership change alone is insufficient. A released hostage also changes
//! hands, and capturing a neutral outpost is an expansion, not a raid.
use super::*;
use crate::sim::production::can_sell_building;

pub(crate) fn observe(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
) {
    // Read the control nodes directly. A controller can take a building
    // between surveys, before it has ever appeared in enemy memory.
    let controlled: BTreeSet<_> = view
        .own
        .iter()
        .filter_map(|u| sim.entities().get(u.id)?.capture_manager())
        .flat_map(|m| m.nodes())
        .filter(|n| view.enemies.contains(&n.original_owner()))
        .map(|n| n.victim())
        .collect();
    for id in controlled {
        state.pending_sales.entry(id).or_insert(view.frame);
    }
    state.pending_sales.retain(|&id, since| {
        view.frame.saturating_sub(*since) < 900
            && view.unit(id).is_some_and(|b| {
                b.kind.building()
                    && b.hp > 0
                    && b.mission != Some(MissionType::Selling)
                    && profiles.get(b.type_id).is_some_and(|p| {
                        !p.capturable_tech && !p.bridge_hut && p.tech_site.is_none()
                    })
                    && sim
                        .interner()
                        .object_type(b.type_id, rules)
                        .is_some_and(|t| !t.unsellable && !t.needs_engineer)
            })
    });
}

pub(crate) fn issue(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &ArmyState,
    orders: &mut Orders<'_>,
) {
    for &id in state.pending_sales.keys() {
        if sim
            .entities()
            .get(id)
            .is_some_and(|e| e.owner() == view.owner)
            && can_sell_building(sim, rules, id)
            && !orders
                .groups()
                .iter()
                .flatten()
                .any(|e| matches!(e.payload,Command::SellBuilding{entity_id} if entity_id==id))
        {
            orders.push([Command::SellBuilding { entity_id: id }]);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn sell_a_controlled_or_engineered_enemy_factory_but_keep_tech_and_returned_property() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::capture_manager::CaptureManagerState;
    let mut rules=RuleSet::from_ini(&clear_ground_ini("[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=SHOP\n1=POST\n2=LOCKED\n[SHOP]\nStrength=800\nCost=1100\nFactory=UnitType\nCapturable=yes\n[POST]\nStrength=200\nCapturable=yes\nNeedsEngineer=yes\n[LOCKED]\nStrength=300\nUnsellable=yes\n[InfantryTypes]\n0=HANDLER\n[HANDLER]\nStrength=90\n")).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    let p = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let mut own = Vec::new();
    for (i, name) in ["SHOP", "SHOP", "SHOP", "POST", "LOCKED", "HANDLER"]
        .iter()
        .enumerate()
    {
        let x = 10 + i as u16 * 6;
        let id = sim
            .spawn_object(name, "Americans", x, 20, 0, &rules)
            .unwrap();
        own.push(Own {
            type_id: sim.interner().get(name).unwrap(),
            hp: 100,
            kind: if i == 5 {
                Kind::Infantry
            } else {
                Kind::Building
            },
            ..engineer_at(id, (x, 20))
        });
    }
    let [controlled, engineered, returned, post, locked, handler] =
        std::array::from_fn(|i| own[i].id);
    sim.entity_mut_for_test(handler)
        .unwrap()
        .set_capture_manager_for_test(Box::new(CaptureManagerState::with_nodes_for_test(&[
            (controlled, enemy),
            (post, enemy),
            (locked, enemy),
        ])));
    let mut v = huts_view(300, own, vec![]);
    v.owner = owner;
    v.enemies = vec![enemy];
    let mut state = ArmyState::default();
    state.pending_sales.insert(engineered, 290);
    observe(&sim, &rules, &v, &p, &mut state);
    assert!(!state.pending_sales.contains_key(&returned));
    assert_eq!(
        state.pending_sales.keys().copied().collect::<BTreeSet<_>>(),
        BTreeSet::from([controlled, engineered])
    );
    let mut o = Orders::new(owner, 0, 300);
    issue(&sim, &rules, &v, &state, &mut o);
    assert!(o.groups().is_empty());
    rules.set_buildup_control_for_test("SHOP", [0, 17, 3]);
    v.frame += 30;
    state.orders.clear();
    observe(&sim, &rules, &v, &p, &mut state);
    issue(&sim, &rules, &v, &state, &mut o);
    issue(&sim, &rules, &v, &state, &mut o);
    assert_eq!(o.groups().len(), 2);
    v.own.retain(|u| u.id != engineered);
    v.own[0].mission = Some(MissionType::Selling);
    observe(&sim, &rules, &v, &p, &mut state);
    assert!(state.pending_sales.is_empty());
}
