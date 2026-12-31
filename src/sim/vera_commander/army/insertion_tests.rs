use super::*;

#[test]
fn a_loaded_escort_clears_a_single_guard_before_the_spy_can_exit() {
    use super::super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let van = sim.spawn_object("FV", "Americans", 10, 10, 0, rules).unwrap();
    let spy = sim.spawn_object("SPY", "Americans", 10, 11, 0, rules).unwrap();
    sim.entities_mut_for_test()
        .get_mut(van)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap()
        .set_passengers_for_test(vec![spy]);
    let p = Profiles::new(sim.interner(), rules);
    let id = |name| sim.interner().get(name).unwrap();
    let car = |n, crew| Own {
        kind: Kind::Vehicle,
        type_id: id("FV"),
        hp: 200,
        passengers: 1,
        cargo: vec![id(crew)],
        ..engineer_at(n, (10, 10))
    };
    let mut v = huts_view(3000, vec![car(van, "SPY"), car(van + 10, "GHOST")], vec![]);
    v.owner = id("Americans");
    v.map_size = (64, 64);
    v.enemies = vec![id("Russians")];
    let target = Seen {
        id: 900,
        cell: (40, 20),
        owner: v.enemies[0],
        kind: Kind::Building,
        type_id: id("GAWEAP"),
        hp: 1000,
        cargo: vec![],
        on_bridge: false,
        invulnerable: false,
    };
    v.seen.push(target.clone());
    let dog = Seen {
        id: 901,
        cell: (39, 21),
        hp: 50,
        kind: Kind::Infantry,
        type_id: id("ADOG"),
        ..target
    };
    v.seen.push(dog.clone());
    let mut s = ArmyState {
        insertions: vec![Insertion {
            passenger: spy,
            carrier: van,
            target: 900,
            spy: true,
            since: 2990,
            boarded: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let tuning = BrainTuning { next_gen: true, multi_tactics: true, ..Default::default() };
    let drive = |s: &mut ArmyState, v: &View| {
        let mut o = Orders::new(v.owner, 1, v.frame);
        manage_raids(&sim, rules, v, &p, None, s, &mut o, &[], &tuning, true);
    };
    let drop = (38, 20);
    assert!(!clear_dash(&sim, &v, &p, id("SPY"), drop, (40, 20)));
    v.seen[1].cell = (38, 23);
    assert!(!clear_dash(&sim, &v, &p, id("SPY"), drop, (40, 20)));
    v.seen[1].cell = (38, 24);
    assert!(clear_dash(&sim, &v, &p, id("SPY"), drop, (40, 20)));
    assert!(!dash_except(&sim, &v, &p, drop, (40, 20), None, 1));
    v.seen[1].cell = dog.cell;
    assert!(escort(&sim, &v, &p, &s, drop, (40, 20), |_| true).is_some());
    v.own[1].in_team = true;
    assert!(!can_cover(&sim, &v, &p, &s, drop, (40, 20), id("SPY")));
    v.own[1].in_team = false;
    v.own[1].cargo[0] = id("ENGINEER");
    assert!(!can_cover(&sim, &v, &p, &s, drop, (40, 20), id("SPY")));
    v.own[1].cargo[0] = id("SNIPE");
    assert!(can_cover(&sim, &v, &p, &s, drop, (40, 20), id("SPY")));
    v.seen.push(Seen { id: 902, ..dog });
    assert!(!can_cover(&sim, &v, &p, &s, drop, (40, 20), id("SPY")));
    drive(&mut s, &v);
    assert_eq!(s.insertions[0].target, 900);
    assert!(s.orders.is_empty());
    v.seen.pop();
    v.frame += 30;
    let mut late = s.clone();
    late.insertions[0].since = v.frame - 1800;
    drive(&mut late, &v);
    assert_eq!(late.insertions[0].target, 0);
    v.own.push(car(van + 11, "GHOST"));
    let mut o = Orders::new(v.owner, 1, v.frame);
    o.hold(van + 10);
    manage_raids(&sim, rules, &v, &p, None, &mut s, &mut o, &[], &tuning, true);
    assert!(!s.orders.contains_key(&(van + 10)));
    assert_eq!(s.orders[&(van + 11)].target, 901);
    assert_eq!(s.insertions[0].target, 900);
    assert!(s.orders.get(&van).is_none_or(|o|o.kind==MOVE && distance_sq(decode_cell_key(o.target),(40,20))>16));
    v.seen.pop();
    v.frame += 30;
    s.orders.clear();
    v.own[0].hp = 1;
    drive(&mut s, &v);
    assert_eq!(s.orders[&van].kind, MOVE);
    assert!(distance_sq(decode_cell_key(s.orders[&van].target), (40, 20)) <= 16);
}
#[test]
fn a_spy_takes_the_short_exit_before_a_pursuing_detector_can_reach_it() {
    use crate::sim::world::{FrameEffects, TickLane};
    let Some(ret) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &ret.rules;

    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 8, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.session_mut_for_test().game_options_mut_for_test().short_game = false;
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let car = sim.spawn_object("FV", "Americans", 24, 20, 0, rules).unwrap();
    let rider = sim.spawn_object("SPY", "Americans", 22, 20, 0, rules).unwrap();
    let plant = sim.spawn_object("GAPILE", "Russians", 26, 20, 0, rules).unwrap();
    let model = sim.spawn_object("E2", "Russians", 43, 24, 0, rules).unwrap();
    let uniform = sim.entities().get(model).unwrap().type_ref();
    sim.entity_mut_for_test(rider).unwrap().disguise_mut_for_test().acquire(
        0,
        Some(uniform),
        Some(enemy),
    );

    let advance = |sim: &mut Simulation| {
        sim.advance_app_frame(&[], rules, 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap()
    };
    for _ in 0..8 {
        advance(&mut sim);
    }
    let enter = Command::clicked_mission(rider, MissionType::Enter, TargetKind::Entity(car));
    assert!(sim.apply_command("Americans", &enter, Some(rules)));
    for _ in 0..200 {
        advance(&mut sim);
        if sim.entities().in_limbo(rider) {
            break;
        }
    }
    assert!(sim.entities().in_limbo(rider));
    let mut drive = Orders::new(owner, 10, 10);
    let mut state = ArmyState::default();
    drive.move_to_exact(&mut state, &super::super::tests::engineer_at(car, (24, 20)), (23, 20));
    for c in drive.into_groups().into_iter().flatten() {
        assert!(sim.apply_command("Americans", &c.payload, Some(rules)));
    }
    for _ in 0..45 {
        advance(&mut sim);
    }

    let dog = sim.spawn_object("ADOG", "Russians", 24, 24, 0, rules).unwrap();
    let p = Profiles::new(sim.interner(), rules);
    state.insertions.push(Insertion {
        carrier: car,
        passenger: rider,
        target: plant,
        spy: true,
        boarded: true,
        turning: Some((23, 20)),
        ..Default::default()
    });
    let step = |sim: &Simulation, s: &mut ArmyState| {
        let mut v = View::read(sim, rules, &p, owner, false, true).unwrap();
        v.base_center = (10, 20);
        v.enemies = vec![enemy];
        for (id, kind) in [(plant, Kind::Building), (dog, Kind::Infantry)] {
            let unit = sim.entities().get(id).unwrap();
            if v.contact(id).is_none() {
                v.seen.push(Seen {
                    id,
                    kind,
                    type_id: unit.type_ref(),
                    owner: enemy,
                    cell: (unit.position.rx(), unit.position.ry()),
                    hp: 100,
                    on_bridge: false,
                    cargo: vec![],
                    invulnerable: false,
                });
            }
        }
        let mut o = Orders::new(owner, sim.session().tick(), v.frame);
        let tuning = BrainTuning { next_gen: true, multi_tactics: true, ..Default::default() };
        manage_raids(sim, rules, &v, &p, None, s, &mut o, &[], &tuning, true);
        o.into_groups().into_iter().flatten().map(|e| e.payload).collect::<Vec<_>>()
    };
    let out = step(&sim, &mut state);
    assert!(
        out.contains(&Command::UnloadPassengers { transport_id: car }),
        "{out:?} {:?}",
        state.insertions
    );
    for c in out {
        assert!(sim.apply_command("Americans", &c, Some(rules)));
    }
    for _ in 0..60 {
        advance(&mut sim);
        if !sim.entities().in_limbo(rider) {
            break;
        }
    }
    assert!(just_delivered(&sim, owner, &state));
    assert!(sim.apply_command(
        "Russians",
        &Command::Attack { attacker_id: dog, target_id: rider },
        Some(rules)
    ));
    let out = step(&sim, &mut state);
    assert!(
        out.contains(&Command::CaptureBuilding { engineer_id: rider, target_building_id: plant }),
        "{out:?} {:?}",
        state.insertions
    );
    for c in out {
        assert!(sim.apply_command("Americans", &c, Some(rules)));
    }
    for _ in 0..120 {
        advance(&mut sim);
    }
    assert!(sim.houses().get(&owner).unwrap().veteran_infantry());
}
