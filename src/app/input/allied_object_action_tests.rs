//! Ordinary allied-House MTNK object actions through the shared production
//! query, real hover picker and existing clicked-Move owner. Native:
//! DetermineAction692610 -> Unit73FD50 -> Foot4DDED0 -> Techno6FFEC0;
//! ally rejection700391..70040E, identity tail70058D..70059B and
//! Unit7403EB..740419. Display maps NoMove2 to row19 and dispatches it.
//! The supplied flat arena is not a native destination or movement golden.

use super::*;
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::app::types::CursorId;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;

fn object_pair(rules: &RuleSet, actor_kind: &str, relation: &str) -> (Simulation, u64, u64) {
    let mut sim = Simulation::with_seed(0xC9_0001);
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    for (index, (name, human)) in [("Americans", true), ("Russians", false)]
        .into_iter()
        .enumerate()
    {
        let owner = sim.intern(name);
        sim.houses_mut_for_test().register(HouseState::new(
            owner,
            index as u8,
            None,
            human,
            10_000,
            10,
        ));
    }
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    if relation == "ally" || relation == "reverse-ally" {
        let (asker, other) = if relation == "ally" {
            ("AMERICANS", "RUSSIANS")
        } else {
            ("RUSSIANS", "AMERICANS")
        };
        // An admitted directional alliance is an input to this component
        // scene; production House diplomacy owns installing/mutating it.
        sim.house_alliances_mut_for_test()
            .entry(asker.into())
            .or_default()
            .insert(other.into());
    }
    let actor = sim
        .spawn_object(actor_kind, "Americans", 10, 10, 0, rules)
        .unwrap();
    let target = sim
        .spawn_object(
            "MTNK",
            if relation == "own" {
                "Americans"
            } else {
                "Russians"
            },
            14,
            10,
            0,
            rules,
        )
        .unwrap();
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    sim.entity_mut_for_test(actor)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    (sim, actor, target)
}

fn picked_target(sim: &Simulation, target: u64) -> HoverTargetKindWithId {
    let (x, y) = crate::render::locomotor_visual::screen_position(
        sim.entities().get(target).unwrap(),
        crate::render::locomotor_visual::HighTerrainLift::Native,
    );
    let hover =
        crate::app::input::entity_pick::hover_target_at_point(sim, x, y, "Americans", false)
            .expect("revealed ordinary tank is picked");
    assert_eq!(hover.stable_id, target);
    hover
}

#[test]
#[ignore = "slow; CI runs it"]
fn ares_no_manual_fire_object_click_keeps_native_movement_fallback() {
    no_manual_fire_object_click(false);
}

fn no_manual_fire_object_click(ares_way: bool) {
    let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
    let corpus = crate::test_fixture::json("tools/spatial_oracle/no_manual_fire.json");
    let rows = corpus["rows"].as_array().unwrap();
    for setting in [false, true] {
        let patch = crate::rules::ini_parser::IniFile::from_str(&format!(
            "[MTNK]\nNoManualFire={}\n",
            if setting { "yes" } else { "no" },
        ));
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "XMP03T4.MAP",
            &patch,
        ) else {
            return;
        };
        let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
            &battle.processed_rules,
            Some(&battle.fixed_art),
        );
        for row in rows.iter().filter(|row| {
            let case = &row["input"];
            case["route"] == "object"
                && case["shift"] == false
                && case["alt"] == false
                && row["no_manual_fire_native_reader_value"] == u64::from(setting)
        }) {
            let expected = if ares_way {
                row
            } else {
                rows.iter()
                    .find(|other| {
                        other["input"] == row["input"]
                            && other["no_manual_fire_native_reader_value"] == 0
                    })
                    .unwrap()
            };
            let (sim, actor, target) = object_pair(&battle.rules, "MTNK", "enemy");
            let owner = sim.entities().get(actor).unwrap().owner();
            let ctrl = row["input"]["ctrl"].as_bool().unwrap();
            assert_eq!(
                object_click_release(
                    &sim,
                    &battle.rules,
                    &[actor],
                    &[actor],
                    target,
                    &overlays,
                    ctrl,
                ),
                LeftRelease::Dispatch
            );
            let command = object_attack_click_command(
                &sim,
                &battle.rules,
                &overlays,
                owner,
                OrderMode::Move,
                resolve_order_modifiers(ctrl, false, false),
                false,
                actor,
                target,
            );
            match expected["action"].as_u64().unwrap() {
                5 => assert!(
                    matches!(command, Some(Command::Attack { attacker_id, target_id }) if attacker_id == actor && target_id == target)
                ),
                // Native UnitClicked reaches Foot's navigation boundary.
                // The Rust flat arena tests integration, not exact native
                // destination coordinates or later movement scheduling.
                2 => assert!(
                    matches!(command, Some(Command::Move { entity_id, .. } | Command::MoveToObject { entity_id, .. }) if entity_id == actor)
                ),
                other => panic!("unexpected native object action {other}"),
            }
        }
        let (sim, actor, _) = object_pair(&battle.rules, "MTNK", "enemy");
        let effective = setting && ares_way;
        let native_cell = rows
            .iter()
            .find(|row| {
                let case = &row["input"];
                case["route"] == "cell"
                    && case["ctrl"] == true
                    && case["shift"] == false
                    && case["alt"] == false
                    && row["no_manual_fire_native_reader_value"] == u64::from(effective)
            })
            .unwrap();
        let dispatch = attack_branch_orders(
            &sim,
            &battle.rules,
            &[actor],
            TargetKind::Cell(12, 10),
            true,
            OrderMode::Move,
            &overlays,
        );
        if native_cell["action"] == 5 {
            assert!(
                matches!(dispatch.commands.as_slice(), [Command::ForceAttackCell { attacker_id, .. }] if *attacker_id == actor)
            );
        } else {
            assert!(dispatch.commands.is_empty());
            assert!(
                !dispatch.receivers.contains(&actor),
                "rejected attack keeps the ordinary Cell-move receiver"
            );
            let owner = sim.entities().get(actor).unwrap().owner();
            assert_eq!(
                crate::app::input::commands::ordinary_cell_move_goal(
                    &sim,
                    &battle.rules,
                    owner,
                    actor,
                    (12, 10),
                    false,
                ),
                Some((12, 10)),
                "the production clicked-Cell resolver supplies the ordinary Move destination"
            );
        }
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn allied_object_ivan_bomb_refusal_matches_native_consumer() {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/allied_object_action.json");
    let mut compared = 0;
    for row in corpus["infantry_bomb_controls"].as_array().unwrap() {
        if row["output"]["boundary"] != "returned" {
            continue;
        }
        let input = &row["input"];
        let patch = crate::rules::ini_parser::IniFile::from_str(&format!(
            "[IVAN]\nAttackFriendlies=yes\nAttackCursorOnFriendlies=no\n[MTNK]\nBombable={}\n",
            if input["bombable"] == true {
                "yes"
            } else {
                "no"
            },
        ));
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "XMP03T4.MAP",
            &patch,
        ) else {
            return;
        };
        let (mut sim, actor, target) = object_pair(&battle.rules, "IVAN", "ally");
        if input["has_bomb"] == true {
            sim.bomb_attach_for_test(actor, Some(target), &battle.rules);
        }
        let entity = sim.entities().get(target).unwrap();
        // Compare this shared refusal leaf only: a previously attached bomb
        // can make GetFireError leave Attack before the native53/54 consumer.
        assert_eq!(
            ivan_bomb_refused(
                entity,
                sim.interner().object_type(entity.type_ref(), &battle.rules),
                sim.has_bomb(target)
            ),
            row["output"]["action"] == 54,
            "{}",
            row["name"],
        );
        compared += 1;
    }
    assert_eq!(compared, 3);
}

#[test]
#[ignore = "slow; CI runs it"]
fn allied_object_action_uses_the_asking_house_and_real_owner_identity() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let kind = battle.rules.object("MTNK").unwrap();
    assert!(!kind.attacks_friendlies());
    assert!(!kind.attack_cursor_on_friendlies);
    let corpus = crate::test_fixture::json("tools/spatial_oracle/allied_object_action.json");
    let names = [
        "own_unselected",
        "other_ally",
        "actor_only_ally",
        "target_only_ally",
        "enemy",
        "ctrl_ally",
        "ctrl_own",
        "ctrl_enemy",
    ];
    let mut compared = 0;
    for row in corpus["action_controls"].as_array().unwrap() {
        let input = &row["input"];
        if !names.contains(&input["name"].as_str().unwrap()) {
            continue;
        }
        let relation = if input["relation"] == "own" {
            "own"
        } else if input["actor_alliance_mask"].as_u64().unwrap() & 2 != 0 {
            "ally"
        } else if input["target_alliance_mask"].as_u64().unwrap() & 1 != 0 {
            "reverse-ally"
        } else {
            "enemy"
        };
        let expected = match row["action"].as_u64().unwrap() {
            2 => AttackAction::NoMove,
            5 => AttackAction::Attack,
            7 => AttackAction::Select,
            other => panic!("unexpected original action {other}"),
        };
        let (sim, actor, target) = object_pair(&battle.rules, "MTNK", relation);
        let before = sim.state_hash();
        assert_eq!(
            attack_action(
                &sim,
                &battle.rules,
                actor,
                &TargetKind::Entity(target),
                input["ctrl"].as_bool().unwrap(),
                Some(&overlays),
            ),
            expected,
            "{relation}"
        );
        assert_eq!(sim.state_hash(), before, "query must not mutate the world");
        compared += 1;
    }
    assert_eq!(compared, names.len());
}

#[test]
#[ignore = "slow; CI runs it"]
fn allied_object_shared_grants_match_original_without_forking_weapon_selection() {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/allied_object_action.json");
    let ordinary_grants = [
        "attack_friendlies",
        "attack_cursor_friendlies",
        "ivan_empty_keeps_cursor_grant",
        "sonic_infested_ally",
        "sonic_uninfested_ally",
        "ordinary_infested_ally",
    ];
    let rows = corpus["action_controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| ordinary_grants.contains(&row["input"]["name"].as_str().unwrap()))
        .chain(corpus["grant_controls"].as_array().unwrap());
    let mut compared = 0;
    for row in rows {
        let input = &row["input"];
        let yes_no = |key: &str| if input[key] == true { "yes" } else { "no" };
        // Explicit scenario inputs recreate native consumer priors through the
        // actual layered readers. They do not claim retail MTNK authors these
        // grants, or that an infestation/transport lifecycle has run.
        let patch = crate::rules::ini_parser::IniFile::from_str(&format!(
            "[MTNK]\nAttackFriendlies={}\nAttackCursorOnFriendlies={}\nPassengers={}\n\
             [AP]\nIvanBomb={}\nSonic={}\n",
            yes_no("attack_friendlies"),
            yes_no("attack_cursor_on_friendlies"),
            input["target_passengers"].as_u64().unwrap(),
            yes_no("ivan_bomb"),
            yes_no("sonic"),
        ));
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "XMP03T4.MAP",
            &patch,
        ) else {
            return;
        };
        let (mut sim, actor, target) = object_pair(&battle.rules, "MTNK", "ally");
        if input["infested"] == true {
            crate::sim::arena_fixture::install_action_infestation(
                sim.entity_mut_for_test(target).unwrap(),
                actor,
            );
        }
        let before = sim.state_hash();
        assert_eq!(
            object_attack_is_admitted(&sim, &battle.rules, actor, target),
            row["action"] == 5,
            "{}: Techno admission boundary only",
            input["name"]
        );
        assert_eq!(sim.state_hash(), before);
        compared += 1;
    }
    assert_eq!(compared, ordinary_grants.len() + 2);
}

#[test]
fn allied_object_cursor_does_not_offer_selection_for_another_allied_house() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let (sim, actor, target) = object_pair(&battle.rules, "MTNK", "ally");
    let hover = picked_target(&sim, target);
    assert_eq!(hover.kind, HoverTargetKind::FriendlyUnit);
    let feedback = crate::app::input::cursor::capability_cursor_for_hover(
        &sim,
        &[actor],
        Some(actor),
        &hover,
        Some(&battle.rules),
        Some(&overlays),
        crate::app::input::context_order::OrderModifier::Normal,
        false,
        false,
        &mut Default::default(),
    );
    let corpus = crate::test_fixture::json("tools/spatial_oracle/allied_object_action.json");
    let native = corpus["action_controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "other_ally")
        .unwrap();
    let expected = match native["cursor"]["output"]["cursor_row"].as_u64().unwrap() {
        19 => CursorId::NoMove,
        other => panic!("unexpected original cursor row {other}"),
    };
    assert_eq!(
        crate::app::input::cursor::cursor_id_for_feedback(feedback),
        Some(expected)
    );
}

/// Ctrl+Alt on a member of the group: Techno's guard rung has no identity
/// test (`0x00700191`, `Is_Ally_ByObject @ 0x004F9A90`), so the tank guards
/// itself, and Foot's AreaGuard case asks IsActive first (`0x004D7543`), so
/// the unarmed MCV beside it orders nothing.
#[test]
fn ctrl_alt_on_a_member_guards_it_and_skips_an_unarmed_receiver() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let (mut sim, tank, other) = object_pair(&battle.rules, "MTNK", "own");
    let mcv = sim
        .spawn_object("AMCV", "Americans", 10, 12, 0, &battle.rules)
        .unwrap();
    let owner = sim.entities().get(tank).unwrap().owner();
    let guard = |actor, target| {
        object_attack_click_command(
            &sim,
            &battle.rules,
            &overlays,
            owner,
            OrderMode::Move,
            OrderModifier::GuardArea,
            true,
            actor,
            target,
        )
    };
    let guards = |actor, target| {
        Some(Command::Guard {
            entity_id: actor,
            target: Some(TargetKind::Entity(target)),
        })
    };
    assert_eq!(guard(tank, other), guards(tank, other));
    assert_eq!(guard(tank, tank), guards(tank, tank));
    assert_eq!(guard(mcv, other), None);
}

/// NPatch (NPExt bug-fix changelog item 28, issue #2979): a chrono
/// legionnaire still warping in takes the warp rung over an entity target
/// too — native's warp-in arm is Cell-only, so the pure weapon-range
/// alternative showed a force-attack cursor over a friendly.
#[test]
fn npatch_a_warping_in_legionnaire_takes_no_attack_cursor_over_a_friendly() {
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n0=CLEG\n1=GI\n[CLEG]\nStrength=200\nArmor=none\nPrimary=Tor\n[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nArmor=heavy\n\
         [GI]\nStrength=100\nArmor=none\n\n\
         [Tor]\nDamage=120\nROF=50\nRange=6\nWarhead=WH\nOmniFire=yes\n\
         [WH]\nCellSpread=0\nVersus.none=100%\nVersus.none=100%\n",
    ))
    .unwrap();
    rules.set_npatch_for_test(true);
    let (mut sim, actor, target) = object_pair(&rules, "CLEG", "own");
    sim.entity_mut_for_test(actor)
        .unwrap()
        .install_teleport_state_for_test(Some(TeleportState::for_test(
            TeleportPhase::ChronoDelay,
            8,
            8,
            1,
        )));
    assert!(
        sim.entities().get(actor).unwrap().is_warping_in(),
        "the fixture actor is still warping in"
    );
    let forced = attack_action(&sim, &rules, actor, &TargetKind::Entity(target), true, None);
    assert_ne!(
        forced,
        AttackAction::Attack,
        "a warping-in actor takes the warp rung over an entity"
    );
}
/// NPATCH (NPExt bug-fix item 92, issue #2952): an unforced attack on a
/// target the selected warhead cannot affect through ReceiveDamage's vanilla
/// receiver-side immunity gets no Attack action; stock keeps the cursor, a
/// forced order stays the player override. The Infiltrate/C4 arm keeps its
/// building order through [`shot_is_illegal`]'s infiltrate test.
#[test]
fn npatch_the_attack_cursor_refuses_a_type_immune_target() {
    for (warhead, target_flag) in [
        ("Radiation=yes", "ImmuneToRadiation=yes"),
        ("PsychicDamage=yes", "ImmuneToPsionicWeapons=yes"),
        ("Poison=yes", "ImmuneToPoison=yes"),
    ] {
        let rules = RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(&format!(
                "[InfantryTypes]\n0=DESO\n[DESO]\nStrength=200\nArmor=none\nPrimary=TestWeapon\n\
                 [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nArmor=heavy\n{target_flag}\n\
                 [TestWeapon]\nDamage=100\nROF=100\nRange=8\nProjectile=Inviso\nWarhead=TestWarhead\nReport=NONE\n\
                 [Inviso]\nInviso=yes\nAG=yes\nAA=no\n\
                 [TestWarhead]\n{warhead}\nVerses.heavy=100%\n"
            )),
        )
        .unwrap();
        let (sim, actor, target) = object_pair(&rules, "DESO", "enemy");
        let target = TargetKind::Entity(target);
        assert_eq!(
            attack_action(&sim, &rules, actor, &target, false, None),
            AttackAction::Attack,
            "stock keeps the attack cursor for {warhead}"
        );
        let mut rules = rules;
        rules.set_npatch_fixes_for_test(true);
        assert_ne!(
            attack_action(&sim, &rules, actor, &target, false, None),
            AttackAction::Attack,
            "an immune target takes no attack cursor for {warhead}"
        );
        assert_eq!(
            attack_action(&sim, &rules, actor, &target, true, None),
            AttackAction::Attack,
            "a forced order stays the override for {warhead}"
        );
    }
}

/// A scene with a player tank and an allied service depot, for the RA2
/// identity-tail test below. The alliance is an input to this query, just as
/// in `object_pair`.
fn allied_depot_action_scene(rules: &RuleSet) -> (Simulation, u64, u64) {
    let mut sim = Simulation::with_seed(0xC9_0002);
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    for (index, (name, human)) in [("Americans", true), ("Russians", false)]
        .into_iter()
        .enumerate()
    {
        let owner = sim.intern(name);
        sim.houses_mut_for_test().register(HouseState::new(
            owner,
            index as u8,
            None,
            human,
            10_000,
            10,
        ));
    }
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test().set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
    );
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    // The patched gate asks IsAlliedWith(target.House, actor.House), so the
    // depot's House (Russians) must name the actor's (Americans), one-way.
    sim.house_alliances_mut_for_test()
        .entry("RUSSIANS".into())
        .or_default()
        .insert("AMERICANS".into());
    let actor = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, rules)
        .unwrap();
    let depot = sim
        .spawn_object("GADEPT", "Russians", 14, 10, 0, rules)
        .unwrap();
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    sim.entity_mut_for_test(actor)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    (sim, actor, depot)
}

/// yr-patches `hack 0x00700594`: RA2 mode's `What_Action_OnObject` tail admits
/// an allied BuildingClass whose House has the actor's House in its ally mask
/// (`IsAlliedWith @ 0x004F9A50`), so the Enter/Repair action is offered for an
/// ally's service depot. YR keeps the original same-House refusal.
#[test]
fn ra2_admits_an_allied_depot_in_the_action_tail_but_yr_refuses() {
    let Some(battle) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let base_rules = battle.rules;
    let (yr_sim, yr_actor, yr_depot) = allied_depot_action_scene(&base_rules);
    assert_eq!(
        attack_action(
            &yr_sim,
            &base_rules,
            yr_actor,
            &TargetKind::Entity(yr_depot),
            false,
            None,
        ),
        AttackAction::None,
        "YR must refuse the tail over an allied depot"
    );

    let mut ra2_rules = base_rules;
    ra2_rules.set_ra2_for_test(true);
    let (ra2_sim, ra2_actor, ra2_depot) = allied_depot_action_scene(&ra2_rules);
    // Prove the fixture matches the patch's one-way direction: depot house
    // (Russians) names the actor's (Americans), not the other way round.
    let american = ra2_sim.interner().get("Americans").unwrap();
    let russian = ra2_sim.interner().get("Russians").unwrap();
    assert!(
        ra2_sim
            .house_alliances
            .is_allied(ra2_sim.interner(), russian, american),
        "depot house must name the actor's house"
    );
    assert!(
        !ra2_sim
            .house_alliances
            .is_allied(ra2_sim.interner(), american, russian),
        "the reverse must stay false; the gate is one-way"
    );
    assert_eq!(
        attack_action(
            &ra2_sim,
            &ra2_rules,
            ra2_actor,
            &TargetKind::Entity(ra2_depot),
            false,
            None,
        ),
        AttackAction::Select,
        "RA2 must reach the Select tail over an allied depot"
    );
}
