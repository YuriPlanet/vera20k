//! Native tactical action/display regressions, using stock rules and real weapon selection.
use super::*;
use crate::app::input::context_order::OrderModifier;
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::Simulation;

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::new();
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, side, None, true, 0, 10));
    }
    let house = sim.interner().get("Americans");
    sim.session_mut_for_test().set_current_house_for_test(house);
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    // The native corpus rows hover mapped ground; Foot's shroud wrapper
    // (`0x004DDE64..0x004DDEBE`) would rewrite their answers otherwise.
    let rows = sim.session().map_height();
    reveal_rows(&mut sim, house.unwrap(), rows);
    sim
}

/// The player's map shows rows `0..rows` and shrouds the rest.
fn reveal_rows(sim: &mut Simulation, owner: crate::sim::intern::InternedId, rows: u16) {
    let (width, height) = (sim.session().map_width(), sim.session().map_height());
    let fog = sim.fog_mut_for_test();
    *fog = crate::sim::vision::FogState::new(width, height);
    fog.reveal_cells_for_owner(
        owner,
        (0..width).flat_map(|x| (0..rows).map(move |y| (x, y))),
    );
}

#[test]
fn bridge_click_tests_direct_cursor_and_wheel_share_the_lower_deck_shroud_gate() {
    use crate::app::types::OrderMode;
    use winit::keyboard::KeyCode;

    let (mut sim, mut rules, _) = crate::sim::world::entry_test_fixture::crossing_fixture();
    let owner = sim.intern("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    rules.object_mut_for_test("MTNK").unwrap().move_to_shroud = false;
    let id = sim
        .spawn_object("MTNK", "Americans", 20, 18, 0, &rules)
        .unwrap();
    sim.entities_mut_for_test().set_selected_for_test(id, true);
    let cell = (16, 18);
    let targets = CursorTargets {
        selected: vec![id],
        hover: None,
    };
    let point = crate::app::input::camera::cell_centre_world_point(16, 18, 4);
    let lower = BridgeTarget::direct(&sim, cell, point).unwrap();
    assert_eq!(lower.level, 4);
    for (mapped, allowed) in [((14, 16), true), ((12, 14), false)] {
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
        sim.fog_mut_for_test()
            .reveal_cells_for_owner(owner, [cell, mapped]);
        let query = ActionQuery {
            sim: &sim,
            rules: Some(&rules),
            overlays: None,
            viewer: Some(owner),
            selected: &targets.selected,
            modifier: OrderModifier::Normal,
            force_move_key: false,
            force_fire_key: false,
            order_mode: OrderMode::Move,
            planning: false,
            mouse_over: true,
            full_visibility: false,
        };
        let expected = if allowed {
            CursorFeedbackKind::Move
        } else {
            CursorFeedbackKind::Invalid
        };
        assert_eq!(
            query.selection_action_at_deck(cell, None, Some(lower)).0,
            Some(expected)
        );
        let mut input = MatchInputState::new(Default::default());
        let mut keys = Default::default();
        let upper = crate::app::input::camera::cell_centre_world_point(16, 18, 8);
        input.set_cursor_position(upper.0, upper.1);
        input.record_modifier_key(&mut keys, KeyCode::AltLeft, None, true, false);
        assert!(input.cycle_bridge(&sim, false, &targets, -1.0));
        assert_eq!(
            input.bridge_preview(&sim, &rules, false, &targets),
            Some((lower, allowed))
        );
    }
}

/// Techno700609 rejects berserk before Ctrl's Attack rung; Infantry51FADD
/// then answers NoMove.
#[test]
fn retail_berserk_infantry_ctrl_ground_shows_no_move() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let gi = sim
        .spawn_object("E1", "Americans", 12, 10, 0, rules)
        .unwrap();
    sim.entities_mut_for_test()
        .set_berserk_for_test(gi, crate::sim::combat::BerserkState::for_test(true, 0));
    let selected = [gi];
    let query = ActionQuery {
        sim: &sim,
        rules: Some(rules),
        overlays: None,
        viewer: sim.session().current_house(),
        selected: &selected,
        modifier: OrderModifier::ForceFire,
        force_move_key: false,
        force_fire_key: true,
        order_mode: crate::app::types::OrderMode::Move,
        planning: false,
        mouse_over: true,
        full_visibility: true,
    };
    assert_eq!(
        query.selection_action((12, 12), None).0,
        Some(CursorFeedbackKind::Invalid)
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn ares_vehicle_capture_cursor_shares_manual_action_and_preserves_shift_selection() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let patch = crate::rules::ini_parser::IniFile::from_str("[E1]\nVehicleThief=yes\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &patch,
    ) else {
        return;
    };
    let mut sim = arena(&retail.rules);
    let actor = sim
        .spawn_object("E1", "Americans", 15, 15, 0, &retail.rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 17, 15, 0, &retail.rules)
        .unwrap();
    let hover = HoverTargetKindWithId {
        stable_id: target,
        kind: HoverTargetKind::EnemyUnit,
    };
    let before = sim.state_hash();
    let control = sim.control_projection();
    assert!(crate::app::input::context_order::vehicle_capture_action(
        &sim,
        &control,
        &retail.rules,
        actor,
        target,
        OrderModifier::Normal,
        false,
    ));
    assert_eq!(
        capability_cursor_for_hover(
            &sim,
            &[actor],
            Some(actor),
            &hover,
            Some(&retail.rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ),
        CursorFeedbackKind::Enter
    );
    assert!(!crate::app::input::context_order::vehicle_capture_action(
        &sim,
        &control,
        &retail.rules,
        actor,
        target,
        OrderModifier::Shift,
        false,
    ));
    assert_eq!(
        sim.state_hash(),
        before,
        "hover must not change simulation or RNG"
    );
}

#[test]
fn retail_cell_chords_have_their_native_cursors() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut sim = arena(&retail.rules);
    let actor = sim
        .spawn_object("MTNK", "Americans", 16, 16, 64, &retail.rules)
        .unwrap();
    for (modifier, expected) in [
        (OrderModifier::AttackMove, CursorId::AttackMove),
        (OrderModifier::GuardArea, CursorId::GuardArea),
    ] {
        let feedback = empty_cell_cursor(
            &sim,
            Some(&retail.rules),
            sim.session().current_house(),
            Some(actor),
            (30, 30),
            None,
            modifier,
            crate::app::types::OrderMode::Move,
            true,
        );
        assert_eq!(
            cursor_id_for_feedback(feedback),
            Some(expected),
            "{modifier:?}"
        );
    }
}

/// Techno's Ctrl+Alt rung (`0x00700815..0x007008A3`) answers GuardArea on
/// mapped ground. Over shroud a Foot's wrapper (`0x004DDE64..0x004DDEBE`)
/// makes it Move for a MoveToShroud type, and the click asks the same rung.
/// A berserk tank never reaches it.
#[test]
fn retail_ctrl_alt_over_shroud_is_a_move_for_a_foot() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let tank = sim
        .spawn_object("MTNK", "Americans", 16, 16, 64, rules)
        .unwrap();
    let owner = sim.interner().get("Americans").unwrap();
    reveal_rows(&mut sim, owner, 20);
    let cursor = |sim: &Simulation, cell| {
        cursor_id_for_feedback(empty_cell_cursor(
            sim,
            Some(rules),
            sim.session().current_house(),
            Some(tank),
            cell,
            None,
            OrderModifier::GuardArea,
            crate::app::types::OrderMode::Move,
            true,
        ))
    };
    let guards = |sim: &Simulation, cell| {
        crate::app::input::context_order::cell_guard_area_action(
            sim,
            rules,
            tank,
            Some(owner),
            cell,
        )
    };
    assert_eq!(cursor(&sim, (10, 10)), Some(CursorId::GuardArea));
    assert_eq!(cursor(&sim, (10, 30)), Some(CursorId::Move));
    assert!(guards(&sim, (10, 10)));
    assert!(!guards(&sim, (10, 30)));
    // A berserk tank answers 0 before the rung (`0x00700609`): the arrow.
    sim.entities_mut_for_test()
        .set_berserk_for_test(tank, crate::sim::combat::BerserkState::for_test(true, 0));
    assert!(!guards(&sim, (10, 10)));
    assert_eq!(cursor(&sim, (10, 10)), Some(CursorId::Default));
}

#[test]
#[ignore = "slow; CI runs it"]
fn native_modifier_controls_match_production_cursor_queries() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/mouse_oracle/tactical_actions.json",
    ))
    .unwrap();
    for row in corpus["modifiers"].as_array().unwrap() {
        let case = &row["input"];
        let mut sim = arena(&retail.rules);
        let actor = sim
            .spawn_object(
                if case["unarmed"] == true {
                    "AMCV"
                } else {
                    "MTNK"
                },
                "Americans",
                16,
                16,
                64,
                &retail.rules,
            )
            .unwrap();
        let mut selected = vec![actor];
        if case["mixed_unarmed_selection"] == true {
            selected.push(
                sim.spawn_object("AMCV", "Americans", 15, 16, 64, &retail.rules)
                    .unwrap(),
            );
        }
        let alt = case["alt"].as_bool().unwrap();
        let mut modifier = super::super::context_order::resolve_order_modifiers(
            case["ctrl"].as_bool().unwrap(),
            case["shift"].as_bool().unwrap(),
            alt,
        );
        if modifier == OrderModifier::AttackMove
            && !super::super::context_order::selection_can_attack_move(
                &sim,
                Some(&retail.rules),
                &selected,
            )
        {
            modifier = if alt {
                OrderModifier::ForceMove
            } else {
                OrderModifier::Normal
            };
        }
        let feedback = if case["route"] == "object" {
            let own = case["relation"] == "own";
            let target = if case["self_target"] == true {
                actor
            } else {
                sim.spawn_object(
                    "MTNK",
                    if own { "Americans" } else { "Russians" },
                    17,
                    16,
                    64,
                    &retail.rules,
                )
                .unwrap()
            };
            let feedback = capability_cursor_for_hover(
                &sim,
                &selected,
                Some(actor),
                &HoverTargetKindWithId {
                    stable_id: target,
                    kind: if own {
                        HoverTargetKind::FriendlyUnit
                    } else {
                        HoverTargetKind::EnemyUnit
                    },
                },
                Some(&retail.rules),
                None,
                modifier,
                alt,
                false,
                &mut Default::default(),
            );
            promote_attack_move_feedback(feedback, modifier == OrderModifier::AttackMove)
        } else {
            let forced = (modifier == OrderModifier::ForceFire)
                .then(|| {
                    force_fire_feedback(
                        &sim,
                        actor,
                        &combat::TargetKind::Cell(17, 16),
                        selected.len(),
                        Some(&retail.rules),
                        None,
                    )
                })
                .flatten();
            forced
                .map(|kind| kind.unwrap_or(CursorFeedbackKind::Default))
                .unwrap_or_else(|| {
                    empty_cell_cursor(
                        &sim,
                        Some(&retail.rules),
                        sim.session().current_house(),
                        Some(actor),
                        (17, 16),
                        None,
                        modifier,
                        crate::app::types::OrderMode::Move,
                        true,
                    )
                })
        };
        let expected = match row["cursor_row"].as_u64().unwrap() {
            17 => CursorId::Select,
            18 => CursorId::Move,
            19 => CursorId::NoMove,
            20 => CursorId::Attack,
            21 => CursorId::AttackOutOfRange,
            22 => CursorId::GuardArea,
            71 => CursorId::AttackMove,
            n => panic!("unexpected row {n}"),
        };
        assert_eq!(cursor_id_for_feedback(feedback), Some(expected), "{case}");
    }
}

#[test]
fn native_infantry_weapon_suffix_controls_match_shared_action_owner() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/mouse_oracle/tactical_actions.json",
    ))
    .unwrap();
    for row in corpus["weapons"].as_array().unwrap() {
        let spec = &row["input"];
        let flag = |name: &str| if spec[name] == true { "yes" } else { "no" };
        let ini = format!(
            "[InfantryTypes]\n0=ACTOR\n[VehicleTypes]\n0=UNIT\n[BuildingTypes]\n0=BLD\n\
            [ACTOR]\nStrength=100\nPrimary=Gun\nC4={}\n[UNIT]\nStrength=100\n\
            [BLD]\nStrength=100\nCanC4={}\nInvisibleInGame={}\n\
            [Gun]\nDamage=60\nRange=5\nProjectile=Invisible\nWarhead=AP\nSabotageCursor={}\nMigAttackCursor={}\n\
            [Invisible]\nInviso=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            flag("c4"),
            if spec["can_c4"] == false { "no" } else { "yes" },
            flag("invisible"),
            flag("sabotage"),
            flag("mig")
        );
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&ini)).unwrap();
        let mut sim = arena(&rules);
        let actor = sim
            .spawn_object_limbo_at_height("ACTOR", "Americans", 16, 16, 0, 0, &rules)
            .unwrap();
        let building = spec["building"] == true;
        let target = sim
            .spawn_object_limbo_at_height(
                if building { "BLD" } else { "UNIT" },
                "Russians",
                17,
                16,
                0,
                0,
                &rules,
            )
            .unwrap();
        if spec["bunkered"] == true {
            sim.entity_mut_for_test(target)
                .unwrap()
                .bunker
                .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(
                    99,
                ));
        }
        let base = if spec["base_action"] == 7 {
            CursorFeedbackKind::Select
        } else {
            CursorFeedbackKind::EnemyUnit
        };
        let feedback =
            infantry_weapon_feedback(&sim, Some(&rules), actor, target, base).unwrap_or(base);
        let expected = match row["output"]["cursor_row"].as_u64().unwrap() {
            17 => CursorId::Select,
            20 => CursorId::Attack,
            52 => CursorId::Demolish,
            82 => CursorId::AirStrike,
            n => panic!("unexpected row {n}"),
        };
        assert_eq!(cursor_id_for_feedback(feedback), Some(expected), "{spec}");
    }
}

/// The second click on a lone selected infantryman takes the shared self
/// action. Drive the actual DEPLOY receiver and animation completion both
/// ways, rather than treating a cursor change as a completed undeployment.
#[test]
fn retail_gi_guardian_and_desolator_self_clicks_complete_both_deployment_directions() {
    fn advance_to(sim: &mut Simulation, rules: &RuleSet, actor: u64, doing: i32) {
        for _ in 0..256 {
            if sim
                .entities()
                .infantry_sprite_pose(actor)
                .is_some_and(|pose| pose.0 == doing)
            {
                return;
            }
            sim.advance_tick(&[], Some(rules), None, None, 67);
        }
        panic!(
            "deployment did not reach Doing{doing}: {:?}",
            sim.entities().infantry_sprite_pose(actor)
        );
    }
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    for name in ["E1", "GGI", "DESO"] {
        let mut sim = arena(rules);
        let actor = sim
            .spawn_object(name, "Americans", 16, 16, 64, rules)
            .unwrap();
        let owner = sim.session().current_house().unwrap();
        let hover = HoverTargetKindWithId {
            stable_id: actor,
            kind: HoverTargetKind::FriendlyUnit,
        };
        for destination_doing in [28, 0] {
            assert_eq!(
                cursor_id_for_feedback(capability_cursor_for_hover(
                    &sim,
                    &[actor],
                    Some(actor),
                    &hover,
                    Some(rules),
                    None,
                    OrderModifier::Normal,
                    false,
                    false,
                    &mut Default::default(),
                )),
                Some(CursorId::Deploy),
                "{name}: click toward Doing{destination_doing}"
            );
            let command = super::super::context_order::self_click_command(
                &sim,
                rules,
                None,
                owner,
                &[actor],
                Some(&hover),
                false,
            )
            .unwrap_or_else(|| {
                panic!("{name}: self-click toward Doing{destination_doing} refused")
            });
            assert!(
                sim.apply_command("Americans", &command, Some(rules)),
                "{name}"
            );
            advance_to(&mut sim, rules, actor, destination_doing);
        }
        assert!(
            !sim.entities().get(actor).unwrap().infantry_deploy_doing(),
            "{name}"
        );
    }
}

#[test]
fn self_detonate_covers_aircraft_and_structures_precedes_shift_and_respects_healer_unit() {
    use crate::rules::ini_parser::IniFile;

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[CombatDamage]\nCanDetonateTimeBomb=yes\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [WeaponTypes]\n0=FixBeam\n\
         [Warheads]\n0=FixWH\n\
         [FixWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [FixBeam]\nDamage=-25\nROF=10\nRange=5\nWarhead=FixWH\n\
         [AircraftTypes]\n0=ORCA\n\
         [ORCA]\nStrength=200\nSpeed=10\nAirportBound=yes\n\
         [BuildingTypes]\n0=POWR\n\
         [POWR]\nStrength=500\n\
         [VehicleTypes]\n0=FIXV\n\
         [FIXV]\nStrength=250\nSpeed=6\nPrimary=FixBeam\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[POWR]\nFoundation=2x2\n"),
    )
    .unwrap();
    let mut sim = arena(&rules);
    let player = sim.session().current_house().unwrap();

    let orca = sim.spawn_object("ORCA", "Russians", 12, 12, 0, &rules).unwrap();
    let powr = sim.spawn_object("POWR", "Russians", 16, 12, 0, &rules).unwrap();
    let fixv = sim.spawn_object("FIXV", "Americans", 12, 16, 0, &rules).unwrap();
    for target in [orca, powr, fixv] {
        sim.plant_bomb_for_test(target, player, 0, 120, false);
    }

    for (target, kind) in [
        (orca, HoverTargetKind::EnemyUnit),
        (powr, HoverTargetKind::EnemyStructure),
    ] {
        let hover = HoverTargetKindWithId {
            stable_id: target,
            kind,
        };
        assert!(crate::app::input::context_order::self_detonates(
            &sim,
            &rules,
            &[target],
            target,
        ));
        // Both ordinary hover and Shift-hover resolve to Detonate rather than Select.
        for modifier in [OrderModifier::Normal, OrderModifier::Shift] {
            assert_eq!(
                capability_cursor_for_hover(
                    &sim,
                    &[target],
                    Some(target),
                    &hover,
                    Some(&rules),
                    None,
                    modifier,
                    false,
                    false,
                    &mut Default::default(),
                ),
                CursorFeedbackKind::Detonate,
                "target={target} modifier={modifier:?}"
            );
        }
    }

    // A player-controlled healer vehicle over itself answers Select instead of Detonate.
    let fixv_hover = HoverTargetKindWithId {
        stable_id: fixv,
        kind: HoverTargetKind::FriendlyUnit,
    };
    assert_eq!(
        capability_cursor_for_hover(
            &sim,
            &[fixv],
            Some(fixv),
            &fixv_hover,
            Some(&rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ),
        CursorFeedbackKind::FriendlyUnit
    );
}

#[test]
fn infantry_garrison_precedes_entry_and_stock_vehicle_thief_and_rank_c4_work() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::command::Command;

    let _stock = crate::rules::ares_switch::read_ares_way(false);
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nHarvesterUnit=HARV\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=GI\n1=THIEF\n2=VETMAN\n\
         [VehicleTypes]\n0=TANK\n1=TRAIN\n2=HARV\n\
         [BuildingTypes]\n0=BUNKGRIND\n1=TARGETBLDG\n\
         [GI]\nStrength=100\nSpeed=4\nOccupier=yes\n\
         [THIEF]\nStrength=100\nSpeed=5\nVehicleThief=yes\n\
         [VETMAN]\nStrength=100\nSpeed=5\nVeteranAbilities=C4\n\
         [TANK]\nStrength=300\nSpeed=6\n\
         [TRAIN]\nStrength=300\nSpeed=6\nIsTrain=yes\n\
         [HARV]\nStrength=400\nSpeed=5\nHarvester=yes\n\
         [BUNKGRIND]\nStrength=500\nCanBeOccupied=yes\nMaxNumberOccupants=4\nGrinding=yes\n\
         [TARGETBLDG]\nStrength=500\nCanC4=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[BUNKGRIND]\nFoundation=2x2\n[TARGETBLDG]\nFoundation=2x2\n"),
    )
    .unwrap();
    assert!(!rules.ares());
    let mut sim = arena(&rules);
    sim.session_mut_for_test().set_harvester_immune_for_test(true);

    let gi = sim.spawn_object("GI", "Americans", 10, 10, 0, &rules).unwrap();
    let thief = sim.spawn_object("THIEF", "Americans", 10, 12, 0, &rules).unwrap();
    let vetman = sim.spawn_object("VETMAN", "Americans", 10, 14, 0, &rules).unwrap();
    let tank = sim.spawn_object("TANK", "Russians", 14, 12, 0, &rules).unwrap();
    let train = sim.spawn_object("TRAIN", "Russians", 16, 12, 0, &rules).unwrap();
    let harv = sim.spawn_object("HARV", "Russians", 18, 12, 0, &rules).unwrap();
    let bunkgrind = sim
        .spawn_object("BUNKGRIND", "Americans", 14, 10, 0, &rules)
        .unwrap();
    let target_bldg = sim
        .spawn_object("TARGETBLDG", "Russians", 14, 14, 0, &rules)
        .unwrap();

    // 1. Infantry garrison beats Grinder/entry priority on a building with both flags.
    let bunk_hover = HoverTargetKindWithId {
        stable_id: bunkgrind,
        kind: HoverTargetKind::FriendlyStructure,
    };
    assert_eq!(
        capability_cursor_for_hover(
            &sim,
            &[gi],
            Some(gi),
            &bunk_hover,
            Some(&rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ),
        CursorFeedbackKind::Enter,
        "occupier hovering a garrisonable grinder must get garrison Enter before Grind"
    );

    // 2. Stock VehicleThief captures enemy tanks and answers Select for trains / truce harvesters.
    for (target, expected) in [
        (tank, CursorFeedbackKind::Enter),
        (train, CursorFeedbackKind::Select),
        (harv, CursorFeedbackKind::Select),
    ] {
        let hover = HoverTargetKindWithId {
            stable_id: target,
            kind: HoverTargetKind::EnemyUnit,
        };
        assert_eq!(
            capability_cursor_for_hover(
                &sim,
                &[thief],
                Some(thief),
                &hover,
                Some(&rules),
                None,
                OrderModifier::Normal,
                false,
                false,
                &mut Default::default(),
            ),
            expected,
            "stock VehicleThief cursor mismatch on target={target}"
        );
    }

    // 3. VeteranAbilities=C4 grants sabotage cursor and PlantC4 command only once promoted.
    let bldg_hover = HoverTargetKindWithId {
        stable_id: target_bldg,
        kind: HoverTargetKind::EnemyStructure,
    };
    assert_eq!(
        crate::app::input::context_order::infantry_c4_action(
            &sim,
            &rules,
            vetman,
            &bldg_hover,
            true,
        ),
        None
    );
    sim.entity_mut_for_test(vetman)
        .unwrap()
        .veterancy
        .set_rank_for_test(crate::sim::combat::veterancy::RANK_VETERAN_U16);
    assert_eq!(
        crate::app::input::context_order::infantry_c4_action(
            &sim,
            &rules,
            vetman,
            &bldg_hover,
            true,
        ),
        Some(crate::app::input::context_order::InfantryC4Action::Sabotage)
    );
    assert!(sim.apply_command(
        "Americans",
        &Command::PlantC4 {
            attacker_id: vetman,
            target_building_id: target_bldg,
        },
        Some(&rules),
    ));
}

fn radar_release(
    sim: Simulation,
    rules: &RuleSet,
    selected: Vec<u64>,
    target: u64,
    cell: (u16, u16),
    modifier: Option<winit::keyboard::KeyCode>,
    select_friendly: bool,
) -> (
    crate::app::input::context_order::ContextClick,
    Vec<crate::sim::command::Command>,
) {
    use crate::app::input::commands::CommandBus;
    use crate::app::input::context_order::{ContextOrderTarget, try_queue_context_order};
    use crate::app::input::messages::MessageEnv;
    use crate::app::input::state::MatchInputState;
    use crate::app::match_runtime::sim_host::SimHost;
    use crate::app::presentation::sidebar_surface::MessageLaneView;
    use crate::app::shell_rules::{RulesSource, ShellRules};
    use crate::render::radar::NativeRadarInputTarget;
    use crate::sim::runtime::SimRuntime;

    let mut runtime = SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = rules.clone();
    let mut host = SimHost::without_drivers_for_test();
    host.install(Some(runtime));
    let mut input = MatchInputState::new(Default::default());
    if let Some(key) = modifier {
        let mut tracker = crate::app::state::platform::KeyboardModifiers::default();
        input.record_modifier_key(&mut tracker, key, None, true, false);
    }
    input.replace_selection_order(selected, true);
    let mut bus = CommandBus {
        sim_runtime: &mut host,
        match_diagnostics: &Default::default(),
        live_network: None,
        messages: &mut Default::default(),
        message_env: MessageEnv {
            bit_font: &crate::render::bit_font::tests::make_test_font(&[], 4),
            rules_source: RulesSource::MatchThenShell,
            shell_rules: &ShellRules::new(None),
            house_colors: &Default::default(),
            now_ms: 0,
            replay_playback: false,
            lane: MessageLaneView {
                x: 0,
                y: 0,
                width: 640,
                typing: false,
            },
            detailed_eva_text: false,
            campaign_faction_colors: false,
            chat_box: None,
            chat_box_top_left: Default::default(),
        },
    };
    let click = try_queue_context_order(
        &crate::app::config::Config::new(None),
        &mut input,
        &Default::default(),
        false,
        &mut bus,
        &mut Default::default(),
        &mut Default::default(),
        &crate::app::strings::Strings::new(None),
        &mut Default::default(),
        ContextOrderTarget::Radar(NativeRadarInputTarget {
            cell,
            tracker_hit: Some(target),
        }),
        select_friendly,
    );
    let cmds = host
        .runtime()
        .unwrap()
        .simulation
        .pending_command_snapshot()
        .into_iter()
        .map(|env| env.payload)
        .collect();
    (click, cmds)
}

#[test]
fn ctrl_click_on_a_sinking_transport_still_dispatches_the_passenger_action() {
    use crate::app::input::context_order::ContextClick;
    use crate::sim::combat::TargetKind;
    use crate::sim::command::Command;
    use crate::sim::world::FrameEffects;
    crate::test_fixture::on_game_stack(|| {
        let _stock = crate::rules::ares_switch::read_ares_way(false);
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = arena(rules);
        crate::sim::arena_fixture::flood(
            &mut sim,
            rules,
            32,
            (20..31).flat_map(|x| (1..31).map(move |y| (x, y))),
        );
        let gi = sim
            .spawn_object("E1", "Americans", 18, 16, 64, rules)
            .unwrap();
        let tank = sim
            .spawn_object("MTNK", "Americans", 17, 16, 64, rules)
            .unwrap();
        let carrier = sim
            .spawn_object("FV", "Americans", 12, 16, 0, rules)
            .unwrap();
        let cell = (21, 16);
        assert!(
            sim.chrono_warp_to_cell(
                carrier,
                (21, 16),
                false,
                rules,
                Some(rules.overlay_registry()),
                &mut FrameEffects::default()
            )
            .unwrap()
        );
        let grid = sim.path_grid_snapshot().unwrap();
        for _ in 0..180 {
            let body = sim.entities().get(carrier).unwrap();
            if body.sinking().is_active() && body.position.exact_z_leptons() == Some(-20) {
                break;
            }
            sim.advance_tick(
                &[],
                Some(rules),
                Some(&grid),
                Some(rules.overlay_registry()),
                33,
            );
        }
        let body = sim.entities().get(carrier).unwrap();
        assert!(body.sinking().is_active());
        assert_eq!(body.position.exact_z_leptons(), Some(-20));
        let enter = Command::MegaMission {
            entity_id: gi,
            mission: crate::sim::mission::MissionType::Enter,
            target: None,
            destination: Some(TargetKind::Entity(carrier)),
        };
        for (selected, expected) in [
            (vec![gi], vec![enter.clone()]),
            (vec![tank], vec![]),
            (vec![tank, gi], vec![enter]),
        ] {
            let mut scene = sim.clone();
            for &actor in &selected {
                scene
                    .entities_mut_for_test()
                    .set_selected_for_test(actor, true);
            }
            let (click, commands) = radar_release(
                scene,
                rules,
                selected,
                carrier,
                cell,
                Some(winit::keyboard::KeyCode::ControlLeft),
                true,
            );
            assert_eq!(click, ContextClick::Consumed);
            assert_eq!(commands, expected);
        }
    });
}

#[test]
fn bomb_self_click_and_garrison_vs_thief_dispatch_match_cursor() {
    use crate::app::input::context_order::ContextClick;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::command::{Command, DetonateRecord};
    use winit::keyboard::KeyCode;

    let _stock = crate::rules::ares_switch::read_ares_way(false);
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[CombatDamage]\nCanDetonateTimeBomb=yes\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=HYBRID\n\
         [AircraftTypes]\n0=ORCA\n\
         [VehicleTypes]\n0=FIXV\n\
         [BuildingTypes]\n0=POWR\n1=STRANGEGARR\n\
         [Warheads]\n0=HealWH\n\
         [HealWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [RepairGun]\nDamage=-10\nROF=10\nRange=4\nWarhead=HealWH\n\
         [HYBRID]\nStrength=100\nSpeed=4\nOccupier=yes\nVehicleThief=yes\n\
         [ORCA]\nStrength=150\nSpeed=12\n\
         [FIXV]\nStrength=200\nSpeed=6\nPrimary=RepairGun\n\
         [POWR]\nStrength=500\n\
         [STRANGEGARR]\nStrength=500\nCanBeOccupied=yes\nMaxNumberOccupants=4\nUndeploysInto=FIXV\nIsTrain=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[POWR]\nFoundation=2x2\n[STRANGEGARR]\nFoundation=1x1\n"),
    )
    .unwrap();

    let dispatch_click = |sim, selected, target, cell, shift: bool| {
        radar_release(
            sim,
            &rules,
            selected,
            target,
            cell,
            shift.then_some(KeyCode::ShiftLeft),
            false,
        )
    };

    // 1. Clicking a selected enemy Aircraft or Building carrying the player's bomb
    //    emits DetonateRecord under both Normal and Shift modifiers.
    for (kind, cell) in [("ORCA", (12, 12)), ("POWR", (16, 12))] {
        for shift in [false, true] {
            let mut sim = arena(&rules);
            let player = sim.session().current_house().unwrap();
            let target = sim
                .spawn_object(kind, "Russians", cell.0, cell.1, 0, &rules)
                .unwrap();
            sim.plant_bomb_for_test(target, player, 0, 120, false);
            sim.entities_mut_for_test().set_selected_for_test(target, true);
            let (click, cmds) = dispatch_click(sim, vec![target], target, cell, shift);
            assert_eq!(click, ContextClick::Consumed, "kind={kind} shift={shift}");
            assert!(
                cmds.iter().any(|cmd| matches!(
                    cmd,
                    Command::SynchronizedRecord { record }
                        if DetonateRecord::decode(record)
                            .is_some_and(|rec| rec.entity_id as u64 == target)
                )),
                "clicking bombed {kind} (shift={shift}) must emit DetonateRecord, got {cmds:?}"
            );
        }
    }

    // 2. Clicking a selected player healer vehicle carrying a bomb does NOT detonate it.
    {
        let mut sim = arena(&rules);
        let player = sim.session().current_house().unwrap();
        let fixv = sim.spawn_object("FIXV", "Americans", 12, 16, 0, &rules).unwrap();
        sim.plant_bomb_for_test(fixv, player, 0, 120, false);
        sim.entities_mut_for_test().set_selected_for_test(fixv, true);
        let (_, cmds) = dispatch_click(sim, vec![fixv], fixv, (12, 16), false);
        assert!(
            !cmds.iter().any(|cmd| matches!(
                cmd,
                Command::SynchronizedRecord { record } if DetonateRecord::decode(record).is_some()
            )),
            "player healer vehicle self-click must not emit DetonateRecord, got {cmds:?}"
        );
    }

    // 3. Occupier + VehicleThief infantry clicking a garrisonable 1x1 undeployable
    //    building (even one where stock VehicleThief would answer Select, e.g. IsTrain=yes)
    //    dispatches Garrison (Capture) instead of falling back to Select.
    {
        let mut sim = arena(&rules);
        let hybrid = sim
            .spawn_object("HYBRID", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let bldg = sim
            .spawn_object("STRANGEGARR", "Americans", 14, 10, 0, &rules)
            .unwrap();
        sim.entities_mut_for_test().set_selected_for_test(hybrid, true);
        let (click, cmds) = dispatch_click(sim, vec![hybrid], bldg, (14, 10), false);
        assert_eq!(
            click,
            ContextClick::Consumed,
            "garrison must take priority over VehicleThief Select on garrisonable 1x1 structures"
        );
        assert_eq!(
            cmds,
            vec![Command::MegaMission {
                entity_id: hybrid,
                mission: crate::sim::mission::MissionType::Capture,
                target: None,
                destination: Some(crate::sim::combat::TargetKind::Entity(bldg)),
            }],
            "garrison must dispatch Capture on garrisonable 1x1 structures ahead of VehicleThief"
        );
    }
}
