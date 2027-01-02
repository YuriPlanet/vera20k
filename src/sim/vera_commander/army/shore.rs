//! Match a damaged surface ship to a home mechanic on a reachable shore.
use super::*;
pub(super) const APPROACH: u8 = 19;
type Cell = (u16, u16);
// Bound the search by the drive from this crew, including at expansions.
pub(super) const COAST: i32 = 36;
// A ship can sail to a different face of the same island. The
// mechanic still has to drive on its own connected land component.
pub(super) fn within_service(sea: Cell, land: Cell) -> bool {
    distance_sq(sea, land) <= (3 * COAST).pow(2)
}

pub(super) fn safe_crossing(from: Cell, to: Cell, safe: impl Fn(Cell) -> bool) -> bool {
    let len = i32::from(from.0.abs_diff(to.0).max(from.1.abs_diff(to.1)));
    let coord = |a, b, n:i32| ((i32::from(a)*(len-n) + i32::from(b)*n + len/2) / len) as u16;
    // Do not reject an escape just because it starts under fire.
    let mut clear = false;
    for n in 1..=len {
        let at = (coord(from.0, to.0, n), coord(from.1, to.1, n));
        if safe(at) { clear = true; } else if clear { return false; }
    }
    len == 0 || clear
}


// Check diagonal neighbors in leptons before accepting them.
fn meeting(
    ship: Cell,
    mechanic: Cell,
    range: i32,
    water: impl Fn(Cell, Cell) -> bool,
    road: impl Fn(Cell) -> bool,
) -> Option<(Cell, Cell)> {
    let search = |radius: i32| {
        let mut best = None;
        const BANKS: [(i16, i16); 8] = [(1,0), (-1,0), (0,1), (0,-1), (1,1), (1,-1), (-1,1), (-1,-1)];
        if range < 256 { return None; }
        let count = if i64::from(range).pow(2) >= 2 * 256 * 256 { 8 } else { 4 };
        let span = radius as i16;
        for dy in -span..=span {
            for dx in -span..=span {
                let (Some(x), Some(y)) = (
                    mechanic.0.checked_add_signed(dx),
                    mechanic.1.checked_add_signed(dy),
                ) else {
                    continue;
                };
                let land = (x, y);
                if distance_sq(mechanic, land) > radius * radius || !road(land) {
                    continue;
                }
                for &(a,b) in &BANKS[..count] {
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
    };
    search(COAST).or_else(|| search(2 * COAST))
}

pub(super) fn rendezvous(
    sim: &Simulation,
    rules: &RuleSet,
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
    let kit = fighting_profile(profiles, mechanic)?;
    let range = recovery::weapon_between(sim, rules, mechanic.id, ship.id)
        .filter(|w| w.damage < 0 && w.range_leptons >= 0)
        .map_or_else(|| kit.repair_range.saturating_mul(256), |w| w.range_leptons);
    meeting(
        ship.cell,
        mechanic.cell,
        range,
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
    // Both shores are accessible, but the near one is under fire.
    let pair = meeting((50, 24), (10, 24), 256,
        |sea, _| sea == (56,24), |bank| matches!(bank, (13,24) | (55,24)));
    assert_eq!(pair, Some(((56,24), (55,24))));
    assert!(!safe_crossing((10,10), (20,10), |c| c.0 != 16));
    assert!(safe_crossing((10,10), (20,10), |c| c.0 >= 14));
    let diagonal = |range| meeting((40, 30), (12, 12), range,
        |c, _| c == (31, 21), |c| c == (30, 20));
    assert_eq!(diagonal(256), None);
    assert_eq!(diagonal(460), Some(((31, 21), (30, 20))));
    let coast = |c: Cell, _: Cell| c.0 == 20;
    assert_eq!(
        meeting((20, 12), (18, 12), 256, coast, |c| c.0 < 20),
        Some(((20, 12), (19, 12)))
    );
    assert_eq!(meeting((20, 12), (18, 12), 256, coast, |c| c.0 < 19), None);
    assert_eq!(
        meeting((20, 12), (18, 12), 256, |c, _| c == (20, 12), |c| c == (19, 12)),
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
    // The only coastline is more than ten cells from this crew.
    // Its own move to the bank must not block the next service pass.
    let mut travel = huts_view(90, view.own.clone(), vec![]);
    travel.own[1].cell = (19, 24);
    let mut trip = ArmyState::default();
    let mut destination = None;
    // A remote crew can start and finish even if a new base shifts
    // the center to the far side of the map between passes.
    for frame in [90, 120] {
        travel.base_center = if frame == 90 { (63, 62) } else { (2, 60) };
        travel.frame = frame;
        let mut work = Orders::new(travel.owner, u64::from(frame), frame);
        work.start_tasks(&mut trip, &travel, false);
        let held = work.during(Duty::Service, |orders|
            super::recovery::pull_back(&sim, rules, &travel, &profiles, &mut trip, orders));
        work.finish_tasks(&mut trip, &mut Vec::new());
        assert_eq!(held, BTreeSet::from([80, 81]));
        let pair = (trip.repair_queue[&80], trip.orders[&81].target);
        assert_eq!(pair.0.0, 81);
        assert_eq!(*destination.get_or_insert(pair), pair);
        travel.own[1].mission = Some(MissionType::Move);
    }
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
    sim.entities_mut_for_test().attack_target_mut_for_test(medic).unwrap().set_for_test(None);
    state.orders.insert(medic, LastOrder { kind: ATTACK, target: 80, frame: 105 });
    view.frame = 135;
    let mut resume = Orders::new(view.owner, 135, 135);
    let held = super::recovery::pull_back(&sim, rules, &view, &profiles, &mut state, &mut resume);
    assert_eq!(held, BTreeSet::from([80, medic]));
    assert!(!resume.groups().is_empty());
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
    let mut stale=ArmyState::default();
    stale.naval_target=Some(555);
    stale.orders.insert(80, LastOrder {kind:ENTER, target:dock, frame:1});
    v.frame=1800;
    v.own.sort_by_key(|u|u.id);
    let mut retry=Orders::new(v.owner,1800,1800);
    super::recovery::pull_back(&sim,rules,&v,&profiles,&mut stale,&mut retry);
    assert_eq!(stale.repair_queue.get(&80).map(|q|q.0),Some(81));
    v.own.sort_by_key(|u|if u.id==80 {0} else if u.id==dock {1} else {2});
    let tuning=BrainTuning{next_gen:true,fill_carriers:true,..Default::default()};
    for id in 82..86 {v.own.push(Own{id,..ship.clone()});}
    assert_eq!(repair_need(&v,&profiles,&tuning,&ArmyState::default()).unwrap().more,2);
    assert!(!repair_need(&v, &profiles, &tuning, &ArmyState::default()).unwrap().unstaffed);
    v.base_center = (1,1);
    assert_eq!(repair_need(&v,&profiles,&tuning,&ArmyState::default()).unwrap().more,2);
    v.own[2].cell = (1,1);
    assert!(repair_need(&v, &profiles, &tuning, &ArmyState::default()).unwrap().unstaffed);
    assert_eq!(repair_need(&v,&profiles,&tuning,&ArmyState::default()).unwrap().more,3);
    for u in v.own.iter_mut().filter(|u|u.kind==Kind::Naval) {u.hp=800;}
    let standby = repair_need(&v,&profiles,&tuning,&ArmyState::default()).unwrap();
    assert_eq!(standby.more,1);
    assert!(standby.unstaffed);
    v.own.retain(|u|u.kind != Kind::Naval);
    assert_eq!(repair_need(&v,&profiles,&tuning,&ArmyState::default()).unwrap().more,0);
    assert!(!profiles.combat_gunner(ty("FV"),ty("E1")));
    assert!(profiles.combat_gunner(ty("FV"),ty("GGI")));
}
