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
    // The patrol at the front door leaves the other side exposed.
    let mut split = s.clone();
    drive(&mut split, &v);
    assert_eq!(split.orders[&van].kind, MOVE);
    assert!(!split.orders.contains_key(&(van + 10)));
    // Close the far side as well. Only the front leg can use the escort.
    v.seen.push(Seen { id: 903, cell: (44, 21), ..dog.clone() });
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
    let mut lost = state.clone();
    lost.insertions[0].carrier = car + 10000;
    assert!(just_delivered(&sim, owner, &lost));
    assert!(step(&sim, &mut lost).contains(&Command::CaptureBuilding {
        engineer_id: rider, target_building_id: plant
    }));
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

#[test]
fn simultaneous_spies_pick_each_upgrade_and_reuse_a_guarded_producer() {
    use super::super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=CAR\n1=LIFT\n[LIFT]\nStrength=200\nSpeed=15\nJumpJet=yes\nSpeedType=Winged\nMovementZone=Fly\nPassengers=4\nSizeLimit=2\n[CAR]\nStrength=200\nSpeed=9\nPassengers=1\nSizeLimit=1\n\
         [InfantryTypes]\n0=AGENT\n1=WATCH\n\
         [AGENT]\nStrength=80\nSize=1\nSpeed=5\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\n\
         [WATCH]\nStrength=80\nSpeed=7\nDetectDisguise=yes\n\
         [BuildingTypes]\n0=WORKS\n1=ANNEX\n2=SCHOOL\n3=OTHER\n\
         [WORKS]\nSpyable=yes\nFactory=UnitType\n[ANNEX]\nSpyable=yes\nFactory=UnitType\n\
         [SCHOOL]\nSpyable=yes\nFactory=InfantryType\n[OTHER]\nSpyable=no\nFactory=UnitType\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let p = Profiles::new(sim.interner(), &rules);
    let id = |name: &str| sim.interner().get(name).unwrap();
    let mut v = huts_view(12200, vec![], vec![]);
    v.map_size = (64, 64);
    v.owner = id("Americans");
    v.enemies = vec![id("Russians")];
    let agent = |i| Own {
        kind: Kind::Other,
        type_id: id("AGENT"),
        disguised_as_enemy: true,
        ..engineer_at(i, (10, 15))
    };
    for (i, name, x, y) in [
        (40, "WORKS", 40, 15),
        (41, "ANNEX", 46, 15),
        (42, "SCHOOL", 40, 40),
        (43, "OTHER", 14, 15),
        (44, "WATCH", 42, 21),
    ] {
        v.seen.push(Seen {
            id: i,
            type_id: id(name),
            cell: (x, y),
            hp: 100,
            kind: if i == 44 { Kind::Infantry } else { Kind::Building },
            owner: v.enemies[0],
            invulnerable: false,
            on_bridge: false,
            cargo: vec![],
        });
    }
    let tuning = BrainTuning {
        next_gen: true,
        multi_tactics: true,
        ..Default::default()
    };
    let plan = |v: &View, mut s: ArmyState| {
        let buildings = v
            .seen
            .iter()
            .filter(|e| e.kind.building())
            .map(|e| (e.id, e.cell, e.type_id))
            .collect::<Vec<_>>();
        let mut o = Orders::new(v.owner, 1, v.frame);
        tactics::manage_spies(
            &sim,
            &rules,
            v,
            &Memory::default(),
            &p,
            &tuning,
            &mut s,
            &mut o,
            &buildings,
            &mut vec![],
        );
        s
    };
    let need = |v: &View, s: &ArmyState, funds| {
        let mut memory = Memory::default();
        v.remember(&mut memory);
        rewards::demand(&sim, &rules, v, &memory, &p, s, funds)
    };
    let empty = ArmyState::default();
    assert!(need(&v, &empty, 2000));
    v.own.push(agent(1));
    assert!(!need(&v, &empty, 1500));
    assert!(need(&v, &empty, 2000));
    v.own.push(agent(2));
    assert!(!need(&v, &empty, 2000));
    assert!(need(&v, &empty, 4000));
    v.own.push(agent(3));
    assert!(!need(&v, &empty, 4000));
    for i in 4..=6 {
        v.own.push(Own {
            kind: Kind::Vehicle,
            type_id: id("CAR"),
            ..engineer_at(i, (11, 15))
        });
    }
    // A lost agent only counts once. The second loss at the same
    // unguarded producer warrants a vehicle and a parallel walk.
    {
        let mut bare = huts_view(v.frame, vec![], vec![]);
        bare.owner = v.owner;
        bare.map_size = v.map_size;
        bare.enemies = v.enemies.clone();
        bare.seen.push(v.seen[0].clone());
        let mut history = ArmyState::default();
        let mut waiting = sim.clone();
        for x in [18, 20] {
            let spy = waiting.spawn_object("AGENT", "Americans", x, 15, 0, &rules).unwrap();
            waiting.entities_mut_for_test().health_mut_for_test(spy).unwrap().set_for_test(0);
            assert!(waiting.entities().get(spy).is_some());
            let previous = BTreeMap::from([(spy, 40)]);
            remember_walks(&waiting, &rules, &bare, &p, &mut history, &previous);
        }
        assert!(retry_by_car(&bare, &history, 40));
        history.spy_goals.clear();
        history.spy_goals.insert(9001, 40);
        for _ in 0..3 {
            history = plan(&bare, history);
            assert!(!retry_by_car(&bare, &history, 40));
        }
        history.spy_goals.insert(9002, 40);
        history.spy_goals.insert(9003, 40);
        history = plan(&bare, history);
        assert_eq!(history.spy_goals.len(), 2);
        assert!(retry_by_car(&bare, &history, 40));
        assert!(!retry_by_car(&bare, &history, 42));
        bare.own.push(agent(1));
        assert!(need(&bare, &history, 4000));
        bare.own.push(agent(2));
        waiting.production_mut_for_test().factories_mut().test_enqueue_kernel(
            v.owner, crate::sim::production::ProductionCategory::Vehicle, id("CAR"), 1, 500,
        );
        bare.own.push(Own {
            kind: Kind::Transport,
            type_id: id("LIFT"),
            ..engineer_at(6, (11, 15))
        });
        assert!(p.get(id("LIFT")).unwrap().flies);
        let mut staging = history.clone();
        let mut out = Orders::new(bare.owner, 1, bare.frame);
        let target = [(40, bare.seen[0].cell, bare.seen[0].type_id)];
        tactics::manage_spies(&waiting, &rules, &bare, &Memory::default(), &p, &tuning,
            &mut staging, &mut out, &target, &mut vec![]);
        assert!(out.held(1));
        assert_eq!(staging.orders[&2].kind, CAPTURE);
        let mut next = Orders::new(bare.owner, 2, bare.frame + 30);
        manage_raids(&waiting, &rules, &bare, &p, None, &mut staging, &mut next, &[], &tuning, true);
        assert!(staging.insertions.is_empty());
        bare.own.pop();
        bare.own.extend_from_slice(&v.own[3..]);
        history = plan(&bare, history);
        assert_eq!(history.spy_goals.get(&1), Some(&40));
        assert_eq!(history.spy_goals.get(&2), Some(&40));
        let free = bare.own[2..].iter().collect::<Vec<_>>();
        let mut o = Orders::new(bare.owner, 2, bare.frame + 30);
        manage_raids(&sim, &rules, &bare, &p, None, &mut history, &mut o, &free, &tuning, true);
        assert_eq!(history.insertions.len(), 1);
        assert_eq!(history.insertions[0].passenger, 1);
        assert_eq!(history.orders[&2].kind, CAPTURE);
        bare.seen.clear();
        bare.own.clear();
        assert!(plan(&bare, history).spy_goals.is_empty());
    }
    let mut s = plan(&v, ArmyState::default());
    assert_eq!(s.spy_goals, BTreeMap::from([(1, 40), (2, 42), (3, 41)]));
    v.seen.retain(|e| e.id != 41);
    s = plan(&v, s);
    assert_eq!(s.spy_goals, BTreeMap::from([(1, 40), (2, 42), (3, 40)]));
    // Both spies are closer to the school. Reordering by the distance
    // to the previous assignment used to swap the two jobs every think.
    v.seen.iter_mut().find(|e| e.id == 42).unwrap().cell = (18, 15);
    let assignments = s.spy_goals.clone();
    for _ in 0..6 {
        v.frame += 30;
        s = plan(&v, s);
        assert_eq!(s.spy_goals, assignments);
    }
    let mut linked = v.own[3].clone();
    assert!(spare_spy_car(&sim, &v, &p, &s, &linked));
    linked.docked = true;
    assert!(!spare_spy_car(&sim, &v, &p, &s, &linked));
    linked.passengers = 1;
    assert!(!spare_spy_car(&sim, &v, &p, &s, &linked));

    // The first rider staged outside the base before a vehicle arrived.
    v.own[0].cell = (30, 34);
    let free = v.own[3..].iter().collect::<Vec<_>>();
    let mut o = Orders::new(v.owner, 2, v.frame + 30);
    manage_raids(&sim, &rules, &v, &p, None, &mut s, &mut o, &free, &tuning, true);
    assert_eq!(s.orders[&4].kind, MOVE);
    assert_eq!(decode_cell_key(s.orders[&4].target), v.own[0].cell);
    let mut late = s.clone();
    late.insertions.truncate(1);
    late.insertions[0].released = Some(v.frame);
    late.orders.insert(1, LastOrder { kind: CAPTURE, target: 40, frame: v.frame });
    assert_eq!(s.insertions.iter().filter(|r| r.target == 40).count(), 2);
    assert_eq!(
        s.insertions
            .iter()
            .map(|r| r.carrier)
            .collect::<BTreeSet<_>>()
            .len(),
        3
    );
    v.own.retain(|u| u.id != 1);
    s.insertions[0].boarded = true;
    assert!(!need(&v, &s, 4000));
    v.seen.retain(|e| e.id == 43);
    v.own.clear();
    assert!(!need(&v, &empty, 4000));
    // A teammate has just earned vehicle training. Stop the extra dash.
    v.own.push(agent(1));
    v.seen.push(Seen { id: 40, type_id: id("WORKS"), ..v.seen[0].clone() });
    sim.houses_mut_for_test().get_mut(&v.owner).unwrap().grant_veteran_units();
    let mut o = Orders::new(v.owner, 3, v.frame + 60);
    manage_raids(&sim, &rules, &v, &p, None, &mut late, &mut o, &[], &tuning, true);
    assert!(!late.orders.contains_key(&1));
    assert!(late.insertions.is_empty());
    assert!(!o.held(1));
}

#[test]
fn three_spies_earn_both_training_upgrades_and_research_in_parallel() {
    use crate::sim::world::{FrameEffects, TickLane};
    let Some(ret) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &ret.rules;

    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 8, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.session_mut_for_test().game_options_mut_for_test().short_game = false;
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let mut cars = vec![];
    for y in [20, 26, 14] {
        cars.push(sim.spawn_object("FV", "Americans", 11, y, 0, rules).unwrap());
        sim.spawn_object("SPY", "Americans", 9, y, 0, rules).unwrap();
    }

    use crate::sim::commander_bridge::PlayerBuildRoster;
    let can = |sim: &Simulation| {
        PlayerBuildRoster::of(sim, rules, owner).can_build(sim, rules, rules.object("CCOMAND").unwrap())
    };
    for (i, kind) in ["GACNST", "GAPOWR", "GAPILE", "GAWEAP", "GATECH", "GAAIRC"]
        .iter()
        .enumerate()
    {
        sim.spawn_object(kind, "Americans", 9 + (i as u16) * 6, 38, 0, rules)
            .unwrap();
    }
    let lab = sim.spawn_object("GATECH", "Russians", 29, 14, 0, rules).unwrap();
    let barracks = sim.spawn_object("GAPILE", "Russians", 36, 26, 0, rules).unwrap();
    let plant = sim.spawn_object("GAWEAP", "Russians", 44, 20, 0, rules).unwrap();

    // A guard covers the rear of the factory. Its front entrance is
    // close enough for a passenger to beat the guard after unloading.
    let guard = sim.spawn_object("ADOG", "Russians", 49, 21, 0, rules).unwrap();
    let model = sim.spawn_object("E2", "Russians", 51, 24, 0, rules).unwrap();
    let advance = |sim: &mut Simulation| {
        sim.advance_app_frame(&[], rules, 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap()
    };
    for _ in 0..8 {
        advance(&mut sim);
    }
    let mut state = ArmyState::default();
    let p = Profiles::new(sim.interner(), rules);
    let step = |sim: &Simulation, s: &mut ArmyState| {
        let mut v = View::read(sim, rules, &p, owner, false, true).unwrap();
        v.base_center = (10, 20);
        v.enemies = vec![enemy];
        for (id, kind) in [
            (plant, Kind::Building),
            (guard, Kind::Infantry),
            (model, Kind::Infantry),
            (lab, Kind::Building),
            (barracks, Kind::Building),
        ] {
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
        let tuning = BrainTuning {
            next_gen: true,
            multi_tactics: true,
            ..Default::default()
        };
        let free = v.own.iter().filter(|u| cars.contains(&u.id)).collect::<Vec<_>>();
        let dangers = Dangers::new(&v, &Memory::default(), &p, &[]);
        manage_raids(sim, rules, &v, &p, Some(&dangers), s, &mut o, &free, &tuning, true);
        let targets = [lab, barracks, plant].map(|i| {
            let t = v.contact(i).unwrap();
            (i, t.cell, t.type_id)
        });
        tactics::manage_spies(
            sim,
            rules,
            &v,
            &Memory::default(),
            &p,
            &tuning,
            s,
            &mut o,
            &targets,
            &mut vec![],
        );
        o.into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect::<Vec<_>>()
    };
    let h = &sim.houses()[&owner];
    let side = rules.object("GATECH").unwrap().ai_base_planning_side;
    assert!(!h.veteran_units() && !h.veteran_infantry() && !h.has_lab_technology(side) && !can(&sim));

    let mut parallel = false;
    let mut immediate = false;
    for tick in 0..1200 {
        advance(&mut sim);
        if tick % 30 == 0 || just_delivered(&sim, owner, &state) {
            immediate |= tick % 30 != 0 && state.insertions.iter()
                .any(|r| r.boarded && at_door(&sim, owner, &state, r));
            let out = step(&sim, &mut state);
            for c in out {
                assert!(sim.apply_command("Americans", &c, Some(rules)));
            }
            let aboard = state
                .insertions
                .iter()
                .filter(|r| r.spy && r.boarded && r.released.is_none());
            if aboard.clone().count() == 3 {
                assert_eq!(
                    aboard.map(|r| r.target).collect::<BTreeSet<_>>(),
                    BTreeSet::from([lab, barracks, plant])
                );
                parallel = true;
            }
            let h = &sim.houses()[&owner];
            if h.veteran_units() && h.veteran_infantry() && can(&sim) {
                break;
            }
        }
    }
    let h = &sim.houses()[&owner];
    assert!(parallel);
    assert!(immediate, "a loaded car should wake the commander on arrival");
    assert!(h.veteran_units());
    assert!(h.veteran_infantry());
    assert!(h.has_lab_technology(side) && can(&sim));
}

#[test]
fn a_raid_can_cross_fire_but_must_survive_the_drop() {
    use super::super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let van = sim.spawn_object("FV", "Americans", 10, 20, 0, rules).unwrap();
    let mechanic = sim.spawn_object("FV", "Russians", 32, 19, 0, rules).unwrap();
    let vehicle = sim.interner().object_type(sim.interner().get("FV").unwrap(), rules).unwrap();
    let crew = sim.interner().object_type(sim.interner().get("ENGINEER").unwrap(), rules).unwrap();
    sim.entity_mut_for_test(mechanic).unwrap().set_gunner_weapon(crew.ifv_mode, vehicle, rules.ares());
    let p = Profiles::new(sim.interner(), rules);
    let id = |name| sim.interner().get(name).unwrap();
    let mut car = Own {
        kind: Kind::Vehicle, type_id: id("FV"), hp: 200, passengers: 1,
        ..engineer_at(van, (10, 20))
    };
    let mut v = huts_view(3000, vec![car.clone()], vec![]);
    v.owner = id("Americans");
    v.map_size = (64, 64);
    v.enemies = vec![id("Russians")];
    let target = Seen {
        id: 900, cell: (38, 20), owner: v.enemies[0], kind: Kind::Building,
        type_id: id("GAWEAP"), hp: 1000, cargo: vec![], on_bridge: false, invulnerable: false,
    };
    v.seen.push(target.clone());
    v.seen.push(Seen {
        id: 901, cell: (34, 21), hp: 50, kind: Kind::Infantry, type_id: id("E2"),
        ..target
    });
    let grid = Dangers::new(&v, &Memory::default(), &p, &[]);
    let hull = p.get(car.type_id).unwrap();
    let fire = grid.fire_at(&p, hull);
    for who in ["SPY", "ENGINEER"] {
        car.cargo = vec![id(who)];
        let route = |u: &Own, door| drive_way(&sim, rules, &v, &p, &grid, &fire, u, hull, door);
        let exposed = (36, 20);
        let safe = (26, 20);
        let way = route(&car, exposed).unwrap();
        assert!((1..1000).contains(&way.lost));
        let stopped = Own { cell: exposed, ..car.clone() };
        let at_door = route(&stopped, exposed).unwrap();
        assert_eq!(drive_loss(&grid, &fire, &p, &at_door, exposed, 1024), 0);
        assert!(at_door.lost > 0 && at_door.lost < way.lost);
        let detour = drive_to_door(&sim, rules, &v, &p, &grid, &fire, &car, hull,
            [exposed, safe].into_iter()).unwrap();
        assert_eq!(detour.turns.last(), Some(&safe));
        let damaged = Own { hp: 1, ..car.clone() };
        assert!(route(&damaged, exposed).is_none());
        assert!(route(&damaged, safe).is_some());
    }
    let mut watched = huts_view(3000, vec![car.clone()], vec![]);
    watched.map_size = v.map_size;
    watched.owner = v.owner;
    watched.enemies = v.enemies.clone();
    watched.seen.push(Seen {
        id: mechanic, cell: (32, 19), type_id: car.type_id, kind: Kind::Vehicle,
        cargo: vec![], ..v.seen[0].clone()
    });
    let check = Dangers::new(&watched, &Memory::default(), &p, &[]);
    let index = check.threats.iter().position(|g| g.type_id == car.type_id).unwrap();
    assert!(check.fire_at(&p, hull)[index] > 0);
    assert_eq!(raid_fire(sim.entities(), sim.interner(), rules, &check, &watched, &p, hull)[index], 0);
    let walker = p.get(id("ENGINEER")).unwrap();
    assert!(can_enter(sim.entities(), sim.interner(), rules, &v, &p, walker, 1, (23, 20), (25, 20)));
    assert!(!can_enter(sim.entities(), sim.interner(), rules, &v, &p, walker, 1, (36, 20), (38, 20)));
    let alt = alternate_drop(&sim, rules, &v, &p, &grid, &car, 902, 4, &BTreeMap::new());
    assert_eq!(alt.map(|r| r.0), Some(target.id));
}

#[test]
fn a_patrol_can_cover_the_origin_without_covering_the_far_entrance() {
    use super::super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let p = Profiles::new(sim.interner(), rules);
    let id = |name| sim.interner().get(name).unwrap();
    let spy = Own {
        type_id: id("SPY"),
        kind: Kind::Other,
        disguised_as_enemy: true,
        ..engineer_at(1, (40, 25))
    };
    let mut v = huts_view(3000, vec![spy.clone()], vec![]);
    v.owner = id("Americans");
    v.enemies = vec![id("Russians")];
    v.map_size = (64, 64);
    let site = Seen {
        id: 2, cell: (30, 25), owner: v.enemies[0], kind: Kind::Building,
        type_id: id("GAWEAP"), hp: 1000, cargo: vec![], on_bridge: false,
        invulnerable: false,
    };
    v.seen.push(site.clone());
    let near = ((20, 25), 10);
    let choose = |guards: &[(Cell, i32)]| foot_entry(&sim, &v, &p, &spy, &site, guards, |_| false);
    let entry = choose(&[near]).unwrap();
    assert!(entry.0 > site.cell.0);
    assert!(choose(&[near, ((35, 25), 10)]).is_none());
    assert!(foot_entry(&sim, &v, &p, &spy, &site, &[near], |_| true).is_none());
}
