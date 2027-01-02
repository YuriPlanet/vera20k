use super::*;
use crate::rules::vera_ai::AiProfile;
use crate::sim::arena_fixture::{flat_arena, rival_arena};
use crate::sim::house_state::HouseDifficulty;

#[test]
fn retail_raid_fights_from_the_edge_and_respects_enemy_reach() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &data.rules;
    for (name, dx, n, deployed, elite) in [
        ("E1", 16, 5, false, false),
        ("E1", 15, 5, true, false),
        ("E1", 14, 5, true, true),
        ("GGI", 16, 3, false, false),
        ("GGI", 16, 1, true, false),
        ("GAPOWR", 14, 1, false, false),
        ("HTNK", 4, 1, false, false),
        ("ATESLA", 5, 1, false, false),
    ] {
        let mut sim = rival_arena(rules, 37);
        let grid = flat_arena(&mut sim, rules);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let owner = sim.interner().get("Russians").unwrap();
        let unit = sim
            .spawn_object("CCOMAND", "Russians", 9, 16, 0, rules)
            .unwrap();
        let targets: Vec<_> = (0..n)
            .map(|i| {
                sim.spawn_object(name, "Americans", 9 + dx, 16 + i, 0, rules)
                    .unwrap()
            })
            .collect();
        if deployed {
            for &id in &targets {
                if elite {
                    sim.entity_mut_for_test(id).unwrap().veterancy.set_elite();
                }
                assert!(sim.apply_command(
                    "Americans",
                    &Command::ToggleInfantryDeploy { entity_id: id },
                    Some(rules)
                ));
            }
            for _ in 0..45 {
                sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
            }
            assert!(targets.iter().all(|&id| {
                sim.entities()
                    .get(id)
                    .is_some_and(|e| e.infantry_deploy_doing())
            }));
        }
        let profiles = Profiles::new(sim.interner(), rules);
        sim.attach_drivers(crate::sim::drivers::SimDrivers {
            commander: Some(super::super::super::driver()),
            ext: None,
            teams: None,
        });
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        crate::sim::arena_fixture::discover(&mut sim, unit);
        let mut fast = 0;
        let mut max_fire = 0;
        let mut steps = vec![];
        for f in 0..210u32 {
            let between_thinks = sim.houses()[&owner].vera_commander().unwrap().next_think
                > sim.session().battle_frame();
            let frame = sim.session().battle_frame();
            sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
            if let Some(o) = sim.houses()[&owner]
                .vera_commander()
                .unwrap()
                .army
                .orders
                .get(&unit)
                && o.frame == frame
                && matches!(o.kind, RAID_MOVE | RAID_ATTACK)
                && between_thinks
            {
                fast += 1;
            }
            if f % 3 == 0 && name == "E1" {
                let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
                let u = v.unit(unit).unwrap();
                if steps.last() != Some(&u.cell) {
                    steps.push(u.cell);
                }
                let fire = threats(&sim, rules, &v, &profiles, profiles.get(u.type_id).unwrap());
                max_fire = max_fire.max(risk(&fire, u.cell).shooters);
            }
        }
        let hp = |id| sim.entities().health(id).map_or(0, |h| h.current());
        let left = targets.iter().filter(|&&id| hp(id) > 0).count();
        println!(
            "{name} deployed={deployed} elite={elite} hp={} left={left} fast={fast} exposure={max_fire} steps={steps:?}",
            hp(unit)
        );
        if name == "GGI" {
            assert_eq!(left, 0);
            assert!(hp(unit) > 0);
        } else if elite {
            assert!(hp(unit) > 0 && left < targets.len());
            assert!(max_fire <= 1);
        } else {
            assert_eq!(hp(unit), 100);
            if name == "E1" || name == "GAPOWR" {
                assert_eq!(left, 0);
            }
            if name == "E1" {
                assert_eq!(max_fire, 0);
                assert!(fast > 0);
            }
            if name == "HTNK" || name == "ATESLA" {
                assert_eq!(left, 1);
                let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
                assert!(
                    distance_sq(v.unit(unit).unwrap().cell, (9 + dx, 16)) > i32::from(dx).pow(2)
                );
            }
        }
    }
}

#[test]
fn retail_teleporter_dodges_a_live_round() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &data.rules;
    for kind in ["MTNK", "HTNK"] {
        for dodge in [false, true] {
            let mut sim = rival_arena(rules, 42);
            let grid = flat_arena(&mut sim, rules);
            sim.intern_rule_type_ids(rules);
            sim.resolve_type_handles(rules);
            let owner = sim.interner().get("Americans").unwrap();
            let unit = sim
                .spawn_object("CCOMAND", "Americans", 15, 16, 0, rules)
                .unwrap();
            let foe = sim
                .spawn_object(kind, "Russians", 19, 16, 0, rules)
                .unwrap();
            let profiles = Profiles::new(sim.interner(), rules);
            let mut state = ArmyState::default();
            assert!(sim.apply_command(
                "Russians",
                &Command::Attack {
                    attacker_id: foe,
                    target_id: unit
                },
                Some(rules)
            ));
            let mut dodges = 0;
            for f in 0..150 {
                if dodge && f % 3 == 0 {
                    let v = View::read(&sim, rules, &profiles, owner, false, false).unwrap();
                    if aimed_blast(&sim, rules, unit, v.unit(unit).unwrap().cell) > 0 {
                        let mut orders = Orders::new(owner, sim.session().tick(), f);
                        act(
                            &sim,
                            rules,
                            &v,
                            &profiles,
                            &mut state,
                            &mut orders,
                            &mut BTreeSet::new(),
                        );
                        for e in orders.into_groups().into_iter().flatten() {
                            assert!(matches!(e.payload, Command::Move { .. }));
                            assert!(sim.apply_command("Americans", &e.payload, Some(rules)));
                            dodges += 1;
                        }
                    }
                }
                sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
            }
            let hp = sim.entities().health(unit).unwrap().current();
            if dodge {
                assert!(dodges >= 2);
                assert_eq!(hp, 100);
            } else {
                assert!(hp < 100);
            }
        }
    }
}

#[test]
fn retail_controller_uses_a_live_link_against_the_other_tank() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &data.rules;
    for name in ["PTROOP", "YURIPR"] {
        let mut sim = rival_arena(rules, 37);
        let grid = flat_arena(&mut sim, rules);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let owner = sim.interner().get("Americans").unwrap();
        let unit = sim
            .spawn_object(name, "Americans", 9, 16, 0, rules)
            .unwrap();
        let first = sim
            .spawn_object("MTNK", "Russians", 15, 16, 0, rules)
            .unwrap();
        let other = sim
            .spawn_object("MTNK", "Russians", 15, 17, 0, rules)
            .unwrap();
        let profiles = Profiles::new(sim.interner(), rules);
        let mut state = ArmyState::default();
        let mut linked = false;
        for f in 0..60 {
            if f % 3 == 0 {
                let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
                let mut orders = Orders::new(owner, sim.session().tick(), f);
                act(
                    &sim,
                    rules,
                    &v,
                    &profiles,
                    &mut state,
                    &mut orders,
                    &mut BTreeSet::new(),
                );
                for e in orders.into_groups().into_iter().flatten() {
                    if matches!(e.payload,Command::Attack{attacker_id,target_id} if attacker_id==first && target_id==other)
                    {
                        assert!(v.unit(first).is_some());
                        assert!(
                            sim.entities()
                                .get(unit)
                                .unwrap()
                                .capture_manager()
                                .unwrap()
                                .has_any()
                        );
                        linked = true;
                    }
                    assert!(sim.apply_command("Americans", &e.payload, Some(rules)));
                }
            }
            sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        }
        assert!(linked);
    }
}

#[test]
fn retail_controller_only_orders_a_legal_building_capture_then_sells() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let mut stock = data.rules.clone();
    // The rules-only arena has no SHP catalogue. The retail art entry
    // names GAWEAPMK. Supply a sale animation as in captured_sites tests.
    stock.set_buildup_control_for_test("GAWEAP", [0, 17, 3]);
    let rules = &stock;
    for name in ["PTROOP", "YURIPR"] {
        let mut sim = rival_arena(rules, 37);
        let grid = flat_arena(&mut sim, rules);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let owner = sim.interner().get("Americans").unwrap();
        let controller = sim
            .spawn_object(name, "Americans", 9, 16, 0, rules)
            .unwrap();
        sim.spawn_object("GACNST", "Americans", 4, 5, 0, rules)
            .unwrap();
        let target = sim
            .spawn_object("GAWEAP", "Russians", 13, 16, 0, rules)
            .unwrap();
        let profiles = Profiles::new(sim.interner(), rules);
        let mut state = ArmyState::default();
        let mut attack = false;
        let mut sold = false;
        for f in 0..120 {
            if f % 3 == 0 {
                let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
                let mut orders = Orders::new(owner, sim.session().tick(), f);
                act(
                    &sim,
                    rules,
                    &v,
                    &profiles,
                    &mut state,
                    &mut orders,
                    &mut BTreeSet::new(),
                );
                captured_sites::sell_captures(
                    &sim,
                    rules,
                    &v,
                    &profiles,
                    &mut state,
                    &mut orders,
                    true,
                );
                for e in orders.into_groups().into_iter().flatten() {
                    if matches!(e.payload,Command::Attack{attacker_id,target_id} if attacker_id==controller && target_id==target)
                    {
                        attack = true;
                    }
                    if matches!(e.payload,Command::SellBuilding{entity_id} if entity_id==target) {
                        assert!(v.unit(target).is_some());
                        sold = true;
                    }
                    assert!(sim.apply_command("Americans", &e.payload, Some(rules)));
                }
            }
            sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        }
        assert_eq!(sim.entities().get(target).is_none(), name == "YURIPR");
        assert_eq!((attack, sold), (name == "YURIPR", name == "YURIPR"));
    }
}

#[test]
fn a_covered_rifle_does_not_hide_an_exposed_power_plant() {
    let patch = crate::rules::ini_parser::IniFile::from_str("[105mm]\nRange=10\n");
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "amazon.mmx",
        &patch,
    ) else {
        return;
    };
    let rules = &data.rules;
    let mut sim = rival_arena(rules, 37);
    let _grid = flat_arena(&mut sim, rules);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Americans").unwrap();
    let unit = sim
        .spawn_object("CCOMAND", "Americans", 15, 16, 0, rules)
        .unwrap();
    sim.spawn_object("E1", "Russians", 24, 16, 0, rules)
        .unwrap();
    sim.spawn_object("MTNK", "Russians", 26, 16, 0, rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Russians", 3, 16, 0, rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
    let mut orders = Orders::new(owner, sim.session().tick(), 0);
    act(
        &sim,
        rules,
        &v,
        &profiles,
        &mut ArmyState::default(),
        &mut orders,
        &mut BTreeSet::new(),
    );
    assert!(orders.into_groups().into_iter().flatten().any(|e|matches!(e.payload,Command::Move{entity_id,target_rx,..} if entity_id==unit && target_rx<15)));
}

#[test]
fn a_single_link_switches_only_for_a_clear_improvement_at_safe_range() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else { return; };
    let rules = &data.rules;
    for (x, next, switch) in [(25,"HTK",false), (25,"APOC",true), (10,"APOC",false)] {
        let mut sim = rival_arena(rules, 37);
        let grid = flat_arena(&mut sim, rules);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let owner = sim.interner().get("Americans").unwrap();
        let unit = sim.spawn_object("YURIPR","Americans",9,16,0,rules).unwrap();
        let old = sim.spawn_object("HTK","Russians",x,16,0,rules).unwrap();
        assert!(sim.capture_unit_for_test(unit,old,rules,None,&mut Default::default()));
        let better = sim.spawn_object(next,"Russians",15,16,0,rules).unwrap();
        let profiles = Profiles::new(sim.interner(),rules);
        let mut state = ArmyState::default();
        for f in 0..45 {
            if f%3==0 {
                let v = View::read(&sim,rules,&profiles,owner,true,true).unwrap();
                let mut orders = Orders::new(owner,sim.session().tick(),f);
                act(&sim,rules,&v,&profiles,&mut state,&mut orders,&mut BTreeSet::new());
                for e in orders.into_groups().into_iter().flatten() {
                    sim.apply_command("Americans",&e.payload,Some(rules));
                }
            }
            sim.advance_tick(&[],Some(rules),Some(&grid),None,67);
            if sim.entities().get(better).is_some_and(|e|e.owner()==owner) { break; }
        }
        assert_eq!(sim.entities().get(better).is_some_and(|e|e.owner()==owner),switch,"{x} {next}");
        if switch { assert_ne!(sim.entities().get(old).unwrap().owner(),owner); }
    }
}

#[test]
fn a_controller_finishes_its_step_when_the_contact_leaves_range() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else { return; };
    let rules = &data.rules;
    let mut sim = rival_arena(rules, 37);
    let _grid = flat_arena(&mut sim, rules);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Americans").unwrap();
    let unit = sim.spawn_object("YURIPR", "Americans", 9, 16, 0, rules).unwrap();
    let target = sim.spawn_object("HTK", "Russians", 10, 16, 0, rules).unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let mut view = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
    let mut state = ArmyState::default();
    let mut first = Orders::new(owner, 0, 0);
    step_to(&mut first, &mut state, view.unit(unit).unwrap(), (11, 16), false);
    for (frame, kind, held) in [(30, LINK_STEP, true), (30, MOVE, false), (180, LINK_STEP, false)] {
        view.seen.retain(|e| e.id != target);
        view.frame = frame;
        state.orders.get_mut(&unit).unwrap().kind = kind;
        let mut orders = Orders::new(owner, 0, frame);
        act(&sim, rules, &view, &profiles, &mut state, &mut orders, &mut BTreeSet::new());
        assert_eq!(orders.held(unit), held);
        assert!(orders.into_groups().is_empty());
    }
}

#[test]
fn a_controller_stays_only_while_its_captive_fights_beside_it() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else { return; };
    let rules = &data.rules;
    for (at, captive, enemy, mode, held) in [
        (9, 12, None, Mode::Advance, false),
        (9, 12, Some(24), Mode::Advance, true),
        (9, 12, Some(24), Mode::Retreat, false),
        (3, 22, Some(28), Mode::Advance, false),
    ] {
        let mut sim = rival_arena(rules, 37);
        let _grid = flat_arena(&mut sim, rules);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let owner = sim.interner().get("Americans").unwrap();
        let unit = sim.spawn_object("YURIPR", "Americans", at, 16, 0, rules).unwrap();
        let tank = sim.spawn_object("HTK", "Russians", captive, 16, 0, rules).unwrap();
        assert!(sim.capture_unit_for_test(unit, tank, rules, None, &mut Default::default()));
        if let Some(x) = enemy {
            sim.spawn_object("GAPOWR", "Russians", x, 16, 0, rules).unwrap();
        }
        let profiles = Profiles::new(sim.interner(), rules);
        let view = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
        let mut state = ArmyState { mode, ..Default::default() };
        let mut orders = Orders::new(owner, 0, 0);
        let mut reserved = BTreeSet::new();
        act(&sim, rules, &view, &profiles, &mut state, &mut orders, &mut reserved);
        assert_eq!(orders.held(tank), enemy.is_some());
        assert_eq!(orders.held(unit), held, "{at} {captive} {enemy:?}");
    }
}

#[test]
fn the_armor_map_answers_as_the_guns_do() {
    let guns = [
        ((5, 5), 3, false, true),
        ((20, 3), 7, true, true),
        ((12, 12), 10, false, false),
        ((23, 23), 4, false, true),
        ((9, 20), 0, false, true),
    ].map(|(at, reach, fixed, armor)| Threat {
        at, reach, fixed, armor, rate: 10, ..Default::default()
    });
    for size in [(24, 24), (0, 0)] {
        let map = ArmorCover::new(&guns, size);
        for cell in (0..30).flat_map(|x| (0..30).map(move |y| (x, y))) {
            assert_eq!(map.covers(&guns, cell), risk(&guns, cell).armor, "{cell:?}");
        }
    }
}

#[test]
fn raid_prefers_an_exposed_utility_to_a_rifle_and_ignores_armed_posts() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {return};
    let rules = &data.rules;
    let mut sim = rival_arena(rules, 37);
    let _grid = flat_arena(&mut sim, rules);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Americans").unwrap();
    let unit = sim.spawn_object("CCOMAND", "Americans", 15, 16, 0, rules).unwrap();
    sim.spawn_object("E1", "Russians", 21, 16, 0, rules).unwrap();
    sim.spawn_object("GAPILL", "Russians", 26, 17, 0, rules).unwrap();
    sim.spawn_object("GAPOWR", "Russians", 3, 16, 0, rules).unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
    let mut orders = Orders::new(owner, sim.session().tick(), 0);
    act(&sim, rules, &v, &profiles, &mut ArmyState::default(), &mut orders, &mut BTreeSet::new());
    assert!(orders.into_groups().into_iter().flatten().any(|o| matches!(
        o.payload, Command::Move{entity_id,target_rx,..} if entity_id == unit && target_rx < 15
    )));
}

#[test]
fn longer_recovery_can_put_a_landing_inside_a_mobile_guns_reach() {
    assert!(!closes_during_jump(9*9, 5, 7, 3));
    assert!(closes_during_jump(9*9, 5, 7, 90));
}

#[test]
fn two_raiders_split_the_flanks_before_either_can_fire() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {return};
    let rules = &data.rules;
    let mut sim = rival_arena(rules, 37);
    let _grid = flat_arena(&mut sim, rules);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Americans").unwrap();
    let one = sim.spawn_object("CCOMAND", "Americans", 15, 16, 0, rules).unwrap();
    let two = sim.spawn_object("CCOMAND", "Americans", 15, 17, 0, rules).unwrap();
    for (x,y) in [(5, 16), (5, 20), (26, 16)] {
        sim.spawn_object("GAPOWR", "Russians", x, y, 0, rules).unwrap();
    }
    let profiles = Profiles::new(sim.interner(), rules);
    let mut state = ArmyState::default();
    for recovering in [false,true] {
        if recovering {
            use crate::sim::game_entity::GameEntityFixtures;
            use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
            let first = sim.entity_mut_for_test(one).unwrap();
            first.install_teleport_state_for_test(Some(TeleportState::for_test(
                TeleportPhase::ChronoDelay, 15, 16, 10,
            )));
            assert!(first.is_warping_in());
        }
        let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
        let mut orders = Orders::new(owner, sim.session().tick(), if recovering { 300 } else { 0 });
        act(&sim, rules, &v, &profiles, &mut state, &mut orders, &mut BTreeSet::new());
        let steps: Vec<_> = orders.into_groups().into_iter().flatten().filter_map(|o|
            match o.payload {
                Command::Move {entity_id,target_rx,..} => Some((entity_id,target_rx)),
                _=>None
            }).collect();
        if !recovering {
            assert!(steps.iter().any(|&(id,x)| id==one && x<15), "{steps:?}");
        } else {
            assert!(!steps.iter().any(|&(id,_)| id==one), "{steps:?}");
        }
        assert!(steps.iter().any(|&(id,x)| id==two && x>15), "{steps:?}");
    }
}

#[test]
fn a_short_hop_limit_does_not_strand_a_raider_at_the_waterline() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {return};
    let rules = &data.rules;
    let mut sim = rival_arena(rules, 37);
    let _grid = flat_arena(&mut sim, rules);
    crate::sim::arena_fixture::flood(&mut sim, rules, 32,
        (0..32).flat_map(|y| (10..=17).map(move |x| (x,y))));
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Americans").unwrap();
    let unit = sim.spawn_object("CCOMAND", "Americans", 9, 16, 0, rules).unwrap();
    sim.spawn_object("GAPOWR", "Russians", 26, 16, 0, rules).unwrap();
    // A distant mobile gun favors six-cell hops, shorter than the channel.
    sim.spawn_object("HTNK", "Russians", 29, 29, 0, rules).unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
    let mut orders = Orders::new(owner, sim.session().tick(), 0);
    act(&sim, rules, &v, &profiles, &mut ArmyState::default(), &mut orders, &mut BTreeSet::new());
    let groups = orders.into_groups();
    assert!(groups.iter().flatten().any(|o| matches!(
        o.payload, Command::Move{entity_id,target_rx,..} if entity_id == unit && target_rx >= 18
    )), "{groups:?}");
}

#[test]
fn a_raider_approaching_from_behind_lands_outside_the_target() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {return};
    let rules = &data.rules;
    for (x, y) in [(15, 18), (18, 15), (18, 18)] {
        let mut sim = rival_arena(rules, 37);
        let grid = flat_arena(&mut sim, rules);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let owner = sim.interner().get("Russians").unwrap();
        let unit = sim.spawn_object("CCOMAND", "Russians", x, y, 0, rules).unwrap();
        let target = sim.spawn_object("GAPOWR", "Americans", 15, 15, 0, rules).unwrap();
        sim.attach_drivers(crate::sim::drivers::SimDrivers {
            commander: Some(super::super::super::driver()),
            ext: None,
            teams: None,
        });
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        crate::sim::arena_fixture::discover(&mut sim, unit);
        for _ in 0..150 {
            sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        }
        assert!(sim.entities().health(target).is_none_or(|h| h.current() <= 0), "{x} {y}");
    }
}

#[test]
fn temporal_infantry_stages_outside_a_defended_base_and_finishes_one_building() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 37, 96);
    sim.set_input_delay_ticks(0);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Russians").unwrap();
    let unit = sim
        .spawn_object("CLEG", "Russians", 26, 48, 0, rules)
        .unwrap();
    let goal = sim
        .spawn_object("GAPOWR", "Americans", 68, 48, 0, rules)
        .unwrap();
    let guarded = sim
        .spawn_object("GACNST", "Americans", 52, 65, 0, rules)
        .unwrap();
    for (x, y) in [(48, 65), (57, 65), (52, 61), (52, 69)] {
        sim.spawn_object("GAPILL", "Americans", x, y, 0, rules)
            .unwrap();
    }
    let profiles = Profiles::new(sim.interner(), rules);
    let h = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    h.set_difficulty_for_test(HouseDifficulty::Hard);
    h.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
    sim.run_commanders_idle_for_test();
    let mut state = ArmyState::default();
    // The same exposed utility behind a guarded approach can be
    // reached directly. A defender at the far end changes that decision.
    for guarded_landing in [false,true] {
        let mut branch=sim.clone();
        branch.spawn_object("GAPILL","Americans",44,48,0,rules).unwrap();
        if guarded_landing {
            branch.spawn_object("MTNK","Americans",68,55,0,rules).unwrap();
        }
        let p=Profiles::new(branch.interner(),rules);
        let v=View::read(&branch,rules,&p,owner,true,true).unwrap();
        let mut commands=Orders::new(owner,0,0);
        act(&branch,rules,&v,&p,&mut ArmyState::default(),&mut commands,&mut BTreeSet::new());
        let direct=commands.groups().iter().flatten().any(|x|matches!(x.payload,
            Command::Move{entity_id,target_rx,target_ry} if entity_id==unit
                && distance_sq((target_rx,target_ry),(68,48))<=6*6));
        assert_eq!(direct,!guarded_landing,"{:?}",commands.groups());
    }
    let mut hops = Vec::new();
    let mut linked = false;
    for f in 0..1200 {
        if f % 6 == 0 {
            let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
            let mut o = Orders::new(owner, sim.session().tick(), f);
            let mut reserved = BTreeSet::new();
            if f == 0 {
                let p = profiles.get(sim.interner().get("CLEG").unwrap()).unwrap();
                assert!(temporal_opening(&sim, rules, &v, &profiles, p));
                reserved.insert(unit);
                act(
                    &sim,
                    rules,
                    &v,
                    &profiles,
                    &mut state,
                    &mut o,
                    &mut reserved,
                );
                assert!(o.into_groups().is_empty());
                reserved.clear();
                o = Orders::new(owner, sim.session().tick(), f);
            }
            act(
                &sim,
                rules,
                &v,
                &profiles,
                &mut state,
                &mut o,
                &mut reserved,
            );
            for cmd in o.into_groups().into_iter().flatten() {
                match cmd.payload {
                    Command::Move {
                        target_rx,
                        target_ry,
                        ..
                    } => hops.push((target_rx, target_ry)),
                    Command::Attack { target_id, .. } => assert_eq!(target_id, goal),
                    _ => panic!("unexpected raid command"),
                }
                assert!(sim.apply_command("Russians", &cmd.payload, Some(rules)));
            }
        }
        sim.advance_tick(&[], Some(rules), None, None, 67);
        linked |= sim.entities().get(unit).unwrap().temporal().warp_target() == Some(goal);
        if sim.entities().get(goal).is_none() {
            break;
        }
    }
    eprintln!(
        "steps {hops:?}, completed frame {}",
        sim.session().battle_frame()
    );
    assert!(hops.len() >= 2 && linked, "{hops:?} linked={linked}");
    assert!(
        sim.entities().get(goal).is_none(),
        "did not finish {hops:?}"
    );
    assert!(sim.entities().get(guarded).is_some());
    let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
    let p = profiles.get(sim.interner().get("CLEG").unwrap()).unwrap();
    assert!(
        !temporal_opening(&sim, rules, &v, &profiles, p),
        "only the guarded yard remains"
    );
}

#[test]
fn temporal_infantry_freezes_one_pursuer_and_resumes_the_raid() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    #[derive(Debug, PartialEq)]
    enum Response {
        FreezeFirst,
        Interrupt,
        DodgeThenFreeze,
        FinishFirst,
        Escape,
    }
    use Response::*;
    for (kind, gap, start, count, immune, response) in [
        ("ADOG", 6, 0, 1, false, FreezeFirst),
        ("APOC", 4, 0, 1, false, FreezeFirst),
        ("ADOG", 4, 180, 1, false, Interrupt),
        ("ADOG", 4, 15, 1, false, DodgeThenFreeze),
        ("ADOG", 4, 930, 1, false, FinishFirst),
        ("ADOG", 4, 180, 2, false, Escape),
        ("ADOG", 4, 180, 1, true, Escape),
    ] {
        let mut rules = retail.rules.clone();
        if immune {
            rules.object_mut_for_test(kind).unwrap().warpable = false;
        }
        // Give another infantry type the same teleport and beam capabilities.
        let shooter = if kind == "APOC" {
            let mut copy = rules.object("CLEG").unwrap().clone();
            copy.id = "E1".into();
            *rules.object_mut_for_test("E1").unwrap() = copy;
            "E1"
        } else {
            "CLEG"
        };
        let rules = &rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 37, 96);
        sim.set_input_delay_ticks(0);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let owner = sim.interner().get("Russians").unwrap();
        let unit = sim
            .spawn_object(shooter, "Russians", 44, 48, 0, rules)
            .unwrap();
        let goal = sim
            .spawn_object("GAPOWR", "Americans", 47, 48, 0, rules)
            .unwrap();
        let hp = sim.entities().health(goal).unwrap().current();
        sim.attach_drivers(crate::sim::drivers::SimDrivers {
            commander: Some(super::super::super::driver()),
            ext: None,
            teams: None,
        });
        let h = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        h.set_difficulty_for_test(HouseDifficulty::Hard);
        h.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        crate::sim::arena_fixture::discover(&mut sim, unit);
        let mut enemies = Vec::new();
        let mut jumped = false;
        let mut beams = Vec::new();
        for frame in 0..2200 {
            if frame == start {
                for i in 0..count {
                    enemies.push(
                        sim.spawn_object(kind, "Americans", 44 - gap, 48 + i, 0, rules)
                            .unwrap(),
                    );
                }
            }
            // Reacquire after a jump so one lucky escape is insufficient.
            for &foe in &enemies {
                if (frame - start) % 3 == 0
                    && sim
                        .entities()
                        .get(foe)
                        .is_some_and(|e| !e.temporal().is_warped())
                    && sim
                        .entities()
                        .attack_target_of(foe)
                        .and_then(|x| x.object_id())
                        != Some(unit)
                {
                    sim.apply_command(
                        "Americans",
                        &Command::Attack {
                            attacker_id: foe,
                            target_id: unit,
                        },
                        Some(rules),
                    );
                }
            }
            sim.advance_tick(&[], Some(rules), None, None, 67);
            let u = sim.entities().get(unit).expect("survived pursuit");
            if (u.position.rx(), u.position.ry()) != (44, 48) {
                jumped = true;
            }
            if let Some(id) = u.temporal().warp_target()
                && beams.last() != Some(&id)
            {
                if id != goal
                    && let Some(h) = sim.entities().health(goal)
                {
                    assert_eq!(h.current(), hp, "no partial damage from a released beam");
                }
                beams.push(id);
            }
            if enemies.is_empty() {
                continue;
            }
            if response == Escape && frame >= start + 120 {
                break;
            }
            if sim.entities().get(goal).is_none() && sim.entities().get(enemies[0]).is_none() {
                break;
            }
        }
        let foe = enemies[0];
        assert!(sim.entities().health(unit).is_some_and(|h| h.current() > 0));
        assert_eq!(
            jumped,
            matches!(response, Escape | DodgeThenFreeze),
            "{kind} {response:?}"
        );
        if response == Escape {
            assert!(beams.iter().all(|&id| id == goal));
            continue;
        }
        let expected = match response {
            FreezeFirst => vec![foe, goal],
            Interrupt | DodgeThenFreeze => vec![goal, foe, goal],
            FinishFirst => vec![goal, foe],
            Escape => unreachable!(),
        };
        assert_eq!(beams, expected, "{kind} {response:?}");
        assert!(sim.entities().get(foe).is_none() && sim.entities().get(goal).is_none());
    }
}
