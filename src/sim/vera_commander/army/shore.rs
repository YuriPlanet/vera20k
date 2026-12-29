//! A surface ship without a free dock can meet a repair vehicle on shore.
use super::*;
pub(super) const APPROACH: u8 = 19;
type Cell = (u16, u16);

// Use cardinal neighbours. A diagonal already exceeds a one-cell weapon.
fn meeting(
    ship: Cell,
    mechanic: Cell,
    water: impl Fn(Cell, Cell) -> bool,
    road: impl Fn(Cell) -> bool,
) -> Option<(Cell, Cell)> {
    let mut best = None;
    for dy in -10i16..=10 {
        for dx in -10i16..=10 {
            let (Some(x), Some(y)) = (
                mechanic.0.checked_add_signed(dx),
                mechanic.1.checked_add_signed(dy),
            ) else {
                continue;
            };
            let land = (x, y);
            if !road(land) {
                continue;
            }
            for (a, b) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (Some(i), Some(j)) = (x.checked_add_signed(a), y.checked_add_signed(b)) else {
                    continue;
                };
                let sea = (i, j);
                let cost = isqrt(distance_sq(ship, sea)) + 2 * isqrt(distance_sq(mechanic, land));
                let key = (cost, sea, land);
                if best.is_none_or(|old| key < old) && water(sea, land) {
                    best = Some(key);
                }
            }
        }
    }
    best.map(|(_, sea, land)| (sea, land))
}

pub(super) fn rendezvous(
    sim: &Simulation,
    profiles: &Profiles,
    ship: &Own,
    mechanic: &Own,
    orders: &Orders<'_>,
    safe: impl Fn(Cell, Cell) -> bool,
) -> Option<(Cell, Cell)> {
    let sea = reach_of(sim, profiles, ship)?;
    let road = reach_of(sim, profiles, mechanic)?;
    if sea.zone() != MovementZone::Water || mechanic.on_bridge {
        return None;
    }
    meeting(
        ship.cell,
        mechanic.cell,
        |cell, bank| reach_at(sim, MovementZone::Water, cell) == Some(sea) && safe(cell, bank),
        |cell| {
            reach_at(sim, road.zone(), cell) == Some(road)
                && !orders.blocks_ground_cell(cell, false)
        },
    )
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn requires_adjacent_reachable_land_and_water() {
    let coast = |c: Cell, _: Cell| c.0 == 20;
    assert_eq!(
        meeting((20, 12), (18, 12), coast, |c| c.0 < 20),
        Some(((20, 12), (19, 12)))
    );
    assert_eq!(meeting((20, 12), (18, 12), coast, |c| c.0 < 19), None);
    assert_eq!(
        meeting((20, 12), (18, 12), |c, _| c == (20, 12), |c| c == (19, 12)),
        Some(((20, 12), (19, 12)))
    );
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_engineer_ifv_services_a_carrier_without_a_yard() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    flood(
        &mut sim,
        rules,
        64,
        (0..64).flat_map(|y| (32..64).map(move |x| (x, y))),
    );
    let profiles = Profiles::new(sim.interner(), rules);
    let ty = |name| sim.interner().get(name).unwrap();
    let carrier = Own {
        type_id: ty("CARRIER"),
        kind: Kind::Naval,
        hp: 200,
        ..engineer_at(80, (32, 24))
    };
    let mechanic = Own {
        type_id: ty("FV"),
        kind: Kind::Vehicle,
        hp: 200,
        cargo: vec![ty("ENGINEER")],
        passengers: 1,
        ..engineer_at(81, (31, 24))
    };
    let mut view = huts_view(90, vec![carrier, mechanic], vec![]);
    let mut state = ArmyState::default();
    view.own[0].cell = (38, 24);
    state.naval_target = Some(555);
    let mut first = Orders::new(view.owner, 60, 60);
    super::recovery::pull_back(&sim, rules, &view, &profiles, &mut state, &mut first);
    assert_eq!(state.orders[&80].kind, APPROACH);
    // A second pair arriving together must use a different shoreline slot.
    let mut two = huts_view(90, view.own.clone(), vec![]);
    let mut second_ship = two.own[0].clone();
    let mut second_mechanic = two.own[1].clone();
    second_ship.id = 82;
    second_mechanic.id = 83;
    two.own.extend([second_ship, second_mechanic]);
    let mut pair_state = ArmyState::default();
    let mut pair_orders = Orders::new(two.owner, 60, 60);
    super::recovery::pull_back(&sim, rules, &two, &profiles, &mut pair_state, &mut pair_orders);
    assert_eq!(pair_state.orders[&82].kind, APPROACH);
    assert_ne!(pair_state.orders[&80].target, pair_state.orders[&82].target);
    view.own[0].cell = (32, 24);
    view.own[0].hp = 630;
    view.own[0].mission = Some(MissionType::Move);
    let mut orders = Orders::new(view.owner, 90, 90);
    let held = super::recovery::pull_back(&sim, rules, &view, &profiles, &mut state, &mut orders);
    assert_eq!(held, BTreeSet::from([80, 81]));
    assert_eq!(
        (state.orders[&81].kind, state.orders[&81].target),
        (ATTACK, 80)
    );
    // Finish active treatment even when the next pulse crosses 80%.
    let medic = sim.spawn_object("FV", "Russians", 31, 24, 0, rules).unwrap();
    let yard = sim.spawn_object("GAYARD", "Russians", 40, 24, 0, rules).unwrap();
    view.own.push(Own {
        type_id: sim.interner().get("GAYARD").unwrap(), kind: Kind::Building,
        ..engineer_at(yard, (40, 24))
    });
    view.own[0].mission = Some(MissionType::Guard);
    view.own[1].id = medic;
    sim.entities_mut_for_test().attack_target_mut_for_test(medic).unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(80)));
    view.own[0].hp = 650;
    view.own.sort_by_key(|unit| unit.id);
    let mut finish = Orders::new(view.owner, 105, 105);
    let held = super::recovery::pull_back(&sim, rules, &view, &profiles, &mut state, &mut finish);
    assert_eq!(held, BTreeSet::from([80, medic]));
    assert!(finish.groups().is_empty());
    assert!(state.repair_queue.is_empty());
    view.own.iter_mut().find(|u| u.id == 80).unwrap().hp = 800;
    let mut done = Orders::new(view.owner, 120, 120);
    assert!(
        super::recovery::pull_back(&sim, rules, &view, &profiles, &mut state, &mut done).is_empty()
    );
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_free_shore_pair_precedes_a_reachable_paid_yard_and_scales_with_damage() {
    use super::tests::{engineer_at,huts_view};
    use crate::sim::arena_fixture::{flood,rival_arena_with_size};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {return};
    let rules=&retail.rules;
    let mut sim=rival_arena_with_size(rules,7,64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    flood(&mut sim,rules,64,(0..64).flat_map(|y|(32..64).map(move|x|(x,y))));
    let dock=sim.spawn_object("GAYARD","Russians",40,25,0,rules).unwrap();
    let profiles=Profiles::new(sim.interner(),rules);
    let ty=|name|sim.interner().get(name).unwrap();
    let ship=Own {type_id:ty("CARRIER"),kind:Kind::Naval,hp:200,..engineer_at(80,(38,24))};
    let bay=Own {type_id:ty("GAYARD"),kind:Kind::Building,hp:1500,..engineer_at(dock,(40,25))};
    let mechanic=Own {type_id:ty("FV"),kind:Kind::Vehicle,hp:200,passengers:1,
        cargo:vec![ty("ENGINEER")],..engineer_at(81,(31,24))};
    let mut v=huts_view(90,vec![ship.clone(),bay],vec![]);
    v.base_center=(26,23);
    for expected in [dock,81] {
        let mut s=ArmyState::default();
        let mut o=Orders::new(v.owner,90,90);
        super::recovery::pull_back(&sim,rules,&v,&profiles,&mut s,&mut o);
        let provider=s.repair_queue.get(&80).map(|q|q.0).unwrap_or_else(||s.orders[&80].target);
        assert_eq!(provider,expected);
        if expected==dock {v.own.push(mechanic.clone());}
    }
    let tuning=BrainTuning{next_gen:true,fill_carriers:true,..Default::default()};
    for id in 82..86 {v.own.push(Own{id,..ship.clone()});}
    assert_eq!(repair_need(&v,&profiles,&tuning,&ArmyState::default()).unwrap().more,2);
    assert!(!repair_need(&v, &profiles, &tuning, &ArmyState::default()).unwrap().unstaffed);
    v.own[2].cell = (1,1);
    assert!(repair_need(&v, &profiles, &tuning, &ArmyState::default()).unwrap().unstaffed);
    assert_eq!(repair_need(&v,&profiles,&tuning,&ArmyState::default()).unwrap().more,3);
    for u in v.own.iter_mut().filter(|u|u.kind==Kind::Naval) {u.hp=800;}
    assert_eq!(repair_need(&v,&profiles,&tuning,&ArmyState::default()).unwrap().more,0);
    assert!(!repair_need(&v, &profiles, &tuning, &ArmyState::default()).unwrap().unstaffed);
    assert!(!profiles.combat_gunner(ty("FV"),ty("E1")));
    assert!(profiles.combat_gunner(ty("FV"),ty("GGI")));
}
