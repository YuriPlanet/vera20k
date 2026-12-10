//! Focused native-contract tests for the House base-defence responder.

use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::{test_intern, test_interner};
use crate::sim::rng::SimRng;
use crate::sim::team_script_vm::{
    TeamMemberTypeIdentity, TeamScriptAction, TeamScriptDefinition, TeamScriptMember,
    TeamTaskForceDefinition, TeamTaskForceEntry, TeamTypeDefinition,
};
use crate::sim::timer::CdTimer;

#[test]
fn gsi_04_05_response_delay_is_the_native_ftol() {
    assert_eq!(response_delay_frames(0.25), 225);
    assert_eq!(response_delay_frames(-0.25), -225);
}

/// A game-mode-nonzero world at `frame` whose Victim and Enemy houses are
/// computer players, with the victim building (1) and the attacking unit (2).
/// Fixture names go through the thread-local test interner; [`respond`]
/// hands the world a copy of it.
fn response_world(frame: u32, attacker_at: (u16, u16)) -> Simulation {
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(frame);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (name, side) in [("Victim", 0), ("Enemy", 1)] {
        let id = test_intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, false, 0, 10));
    }
    let victim = GameEntity::test_default_of_category(
        1,
        "VICTIM",
        "Victim",
        4,
        attacker_at.1,
        EntityCategory::Structure,
    );
    sim.substrate.entities.insert(victim);
    let mut attacker =
        GameEntity::test_default(2, "ATTACKER", "Enemy", attacker_at.0, attacker_at.1);
    attacker.lifecycle.set_in_limbo_for_test(false);
    attacker.lifecycle.set_cell_marked_for_test(true);
    sim.substrate.entities.insert(attacker);
    sim
}

/// The victim building (1) calls for help against the attacker (2).
fn respond(sim: &mut Simulation, rules: &RuleSet) {
    sim.interner = test_interner();
    respond_to_base_attack(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.bombs,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &mut *sim.team_script_vm,
        &sim.houses,
        &sim.map,
        &sim.power_states,
        &mut sim.trigger_runtime,
        rules,
        1,
        2,
    );
    sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
}

#[test]
fn native_response_uses_the_paid_foot_head_instead_of_navcom() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/foot_navigation_coordinate.json",
    ))
    .unwrap();
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["input"]["family"] == "drive" && row["input"]["name"] == "retained_without_selector"
        })
        .unwrap();
    let mut candidate = GameEntity::test_default(3, "DEFENDER", "Victim", 5, 5);
    candidate.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        ),
    );
    let head = &row["input"]["stored_head"];
    assert!(
        candidate
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default().with_head_to_for_test(
                    Some(crate::sim::components::DriveCoord {
                        x: head[0].as_i64().unwrap() as i32,
                        y: head[1].as_i64().unwrap() as i32,
                        z: head[2].as_i64().unwrap() as i32,
                    })
                )
            ))
    );
    candidate
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::Cell {
            rx: 7,
            ry: 7,
        }));
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate.entities.insert(candidate.clone());
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=DEFENDER\n[DEFENDER]\nStrength=100\n",
    ))
    .unwrap();
    let native = &row["coordinate"];
    assert_eq!(
        destination_cell(
            &candidate,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            None,
            &rules,
            &test_interner()
        )
        .unwrap(),
        (
            native[0].as_i64().unwrap() as i32 / 256,
            native[1].as_i64().unwrap() as i32 / 256
        ),
        "RespondToBaseAttack 708533 calls Foot4DBDF0, not the NavCom target",
    );
}

#[test]
fn gsi_04_05_zero_budget_still_suspends_low_priority_teams_before_scan_exit() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nSuspendPriority=1\nSuspendDelay=2\n\
         [AI]\nComputerBaseDefenseResponse=0\n\
         [VehicleTypes]\n0=ATTACKER\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=100\n\
         [VICTIM]\nStrength=100\nArmor=wood\n",
    ))
    .expect("zero-budget response fixture");
    let mut sim = response_world(9, (6, 4));
    crate::sim::team_script_vm::attach(&mut sim);
    let victim_owner = test_intern("Victim");
    let member_type = test_intern("DEFENDER");
    let script_id = test_intern("LOW_SCRIPT");
    let task_force_id = test_intern("LOW_TASK_FORCE");
    let team_type_id = test_intern("LOW_TEAM");
    let teams = &mut sim.team_script_vm;
    let member_identity = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: member_type,
    };
    teams.vm_mut().register_script(TeamScriptDefinition {
        id: script_id,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: vec![TeamScriptAction {
            action_id: 2,
            argument: 0,
        }],
    });
    teams.vm_mut().register_task_force(TeamTaskForceDefinition {
        id: task_force_id,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: vec![TeamTaskForceEntry {
            member_type: member_identity,
            count: 1,
        }],
    });
    teams.vm_mut().register_team_type(TeamTypeDefinition {
        id: team_type_id,
        script_id,
        task_force_id,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: crate::rules::locomotor_type::MovementZone::Fly,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let team_id = teams.vm_mut().create_team_from_type(
        victim_owner,
        team_type_id,
        &[TeamScriptMember {
            entity_id: 99,
            member_type: member_identity,
        }],
        0,
    );
    sim.scenario_rng = SimRng::new(0x0405);
    let rng_before = sim.scenario_rng.logical_state();

    respond(&mut sim, &rules);

    assert!(
        sim.team_script_vm
            .vm()
            .team(team_id)
            .unwrap()
            .member_count()
            == 0
    );
    assert_eq!(
        sim.team_script_vm
            .vm()
            .team(team_id)
            .unwrap()
            .response_suspension_state(),
        (true, true, true, 9, 1800)
    );
    assert_eq!(sim.scenario_rng.logical_state(), rng_before);
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .base_defense_response
            .cooldown,
        CdTimer::from_raw(-1, 0)
    );
}

#[test]
fn gsi_04_05_draw_boundary_and_strict_budget_overshoot_are_literal() {
    assert_eq!(response_mission(65, false), ResponseMission::Rescue);
    assert_eq!(response_mission(66, false), ResponseMission::AreaGuard);
    assert_eq!(response_mission(0, true), ResponseMission::AreaGuard);

    assert_eq!(add_assigned_threat(0, 100, 100), (100, false));
    assert_eq!(add_assigned_threat(100, 1, 100), (101, true));
    assert_eq!(add_assigned_threat(i32::MAX, 1, -1), (i32::MIN, false));
}

/// Supplied zone groups/labels are the original consumer-seam inputs. The
/// complete Rust response transaction must recruit exactly when original
/// response708080 admits this source layer, and consume one dispatch draw.
#[test]
fn native_bridge_response_recruits_from_all_28_original_zone_seams() {
    run_native_bridge_response_seams(false);
}

/// Original7085A4/7085A9 precede the Unit-only victim+2DC gate at7085AD.
/// The supplied slave state is a control-flow witness; the existing native
/// corpus establishes the earlier coordinate/layer/reach queries and Dummy.
/// This does not establish a stock SLAV ToProtect trigger.
#[test]
fn native_bridge_response_queries_precede_the_unit_slave_victim_gate() {
    run_native_bridge_response_seams(true);
}

fn run_native_bridge_response_seams(victim_is_slave: bool) {
    use crate::sim::movement::bridge_layer_oracle_tests as native;
    let corpus = native::corpus();
    let rows = corpus["response_seams"].as_array().unwrap();
    assert_eq!(rows.len(), 28);
    for row in rows {
        let input = &row["input"];
        let infantry = input["family"] == "walk";
        let zone = match row["movement_zone"].as_i64().unwrap() {
            0 => "Normal",
            3 => "AmphibiousDestroyer",
            4 => "AmphibiousCrusher",
            10 => "Water",
            other => panic!("movement zone {other}"),
        };
        let types = if infantry {
            "[InfantryTypes]\n0=DEFENDER\n[VehicleTypes]\n0=ATTACKER\n1=VICTIM\n"
        } else {
            "[VehicleTypes]\n0=ATTACKER\n1=VICTIM\n2=DEFENDER\n"
        };
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=3\n{types}\
             [ATTACKER]\nStrength=100\nCost=50\nThreatPosed=50\n\
             [VICTIM]\nStrength=100\n\
             [DEFENDER]\nStrength=100\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone={zone}\nPrimary=GUN\n\
             [GUN]\nDamage=10\nRange=5\nWarhead=WH\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )))
        .unwrap();
        let mut sim = response_world(41, (5, 5));
        let terrain = native::terrain(input);
        sim.map.zone_grid = Some(native::zones(&terrain, row).into());
        sim.map.resolved_terrain = Some(terrain);
        sim.set_playfield_bounds_for_test(Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(8, 0, 0, 8, 8),
        ));
        sim.set_playfield_size_height_for_test(Some(8));
        sim.substrate
            .entities
            .insert(native::candidate(&row["victim"], 1, "VICTIM"));
        if victim_is_slave {
            *sim.substrate.entities.get_mut(1).unwrap().seldom.slave =
                crate::sim::slave_manager::SlaveLink::for_test(Some(99), Vec::new());
        }
        sim.substrate
            .entities
            .insert(native::candidate(input, 3, "DEFENDER"));
        let seed = 0x708080;
        sim.scenario_rng = SimRng::new(seed);
        let mut expected_rng = SimRng::new(seed);
        let reachable = row["output"]["reachable"].as_bool().unwrap();
        let recruits = reachable && (infantry || !victim_is_slave);
        if recruits {
            expected_rng.next_range_u32_inclusive(0, 99);
        }
        respond(&mut sim, &rules);
        let selected = sim
            .substrate
            .entities
            .get(3)
            .unwrap()
            .attack_target
            .target();
        assert_eq!(
            selected,
            recruits.then_some(TargetKind::Entity(2)),
            "{}:{}",
            input["family"],
            input["name"]
        );
        assert_eq!(
            sim.scenario_rng.logical_state(),
            expected_rng.logical_state(),
            "{}:{} dispatch draws",
            input["family"],
            input["name"]
        );
        native::assert_dummy(
            sim.map.resolved_terrain.as_ref().unwrap(),
            &row["output"]["final_dummy"],
            input["name"].as_str().unwrap(),
        );
    }
}

/// The suspension (`0x00708198`) frees a low-priority team's member, whose
/// idle entry (`Remove_Member`, `0x006EAA1E`) applies before the responder
/// scan (`0x007081A9`) reads its mission and orders it: the freed defender
/// keeps the response's Rescue and target.
#[test]
fn a_member_freed_by_the_suspension_answers_after_its_idle_entry() {
    use crate::sim::movement::bridge_layer_oracle_tests as native;
    let corpus = native::corpus();
    let row = corpus["response_seams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["input"]["family"] == "drive"
                && row["movement_zone"] == 0
                && row["output"]["reachable"] == true
        })
        .unwrap();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseDefenseDelay=.25\nSuspendPriority=1\nSuspendDelay=2\n\
         [AI]\nComputerBaseDefenseResponse=3\n\
         [VehicleTypes]\n0=ATTACKER\n1=VICTIM\n2=DEFENDER\n\
         [ATTACKER]\nStrength=100\nCost=50\nThreatPosed=50\n\
         [VICTIM]\nStrength=100\n\
         [DEFENDER]\nStrength=100\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=GUN\n\
         [GUN]\nDamage=10\nRange=5\nWarhead=WH\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = response_world(41, (5, 5));
    crate::sim::team_script_vm::attach(&mut sim);
    let input = &row["input"];
    let terrain = native::terrain(input);
    sim.map.zone_grid = Some(native::zones(&terrain, row).into());
    sim.map.resolved_terrain = Some(terrain);
    sim.set_playfield_bounds_for_test(Some(
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(8, 0, 0, 8, 8),
    ));
    sim.set_playfield_size_height_for_test(Some(8));
    sim.substrate
        .entities
        .insert(native::candidate(&row["victim"], 1, "VICTIM"));
    let mut defender = native::candidate(input, 3, "DEFENDER");
    defender.lifecycle.set_in_limbo_for_test(false);
    sim.substrate.entities.insert(defender);
    let member_identity = TeamMemberTypeIdentity {
        category: ObjectCategory::Vehicle,
        id: test_intern("DEFENDER"),
    };
    let (script_id, task_force_id, team_type_id) = (
        test_intern("LOW_SCRIPT"),
        test_intern("LOW_TASK_FORCE"),
        test_intern("LOW_TEAM"),
    );
    let teams = &mut sim.team_script_vm;
    teams.vm_mut().register_script(TeamScriptDefinition {
        id: script_id,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: vec![TeamScriptAction {
            action_id: 2,
            argument: 0,
        }],
    });
    teams.vm_mut().register_task_force(TeamTaskForceDefinition {
        id: task_force_id,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: vec![TeamTaskForceEntry {
            member_type: member_identity,
            count: 1,
        }],
    });
    teams.vm_mut().register_team_type(TeamTypeDefinition {
        id: team_type_id,
        script_id,
        task_force_id,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let team_id = teams.vm_mut().create_team_from_type(
        test_intern("Victim"),
        team_type_id,
        &[TeamScriptMember {
            entity_id: 3,
            member_type: member_identity,
        }],
        0,
    );
    sim.scenario_rng = SimRng::new(0x708080);

    respond(&mut sim, &rules);

    assert_eq!(
        sim.team_script_vm
            .vm()
            .team(team_id)
            .unwrap()
            .member_count(),
        0
    );
    let defender = sim.substrate.entities.get(3).unwrap();
    assert_eq!(defender.attack_target.target(), Some(TargetKind::Entity(2)));
    assert_eq!(
        defender.mission.queued().known(),
        Some(crate::sim::mission::MissionType::Rescue)
    );
}

/// Production retail ToProtect ReceiveDamage reaches the response scan with
/// live spawned Unit/Drive state. Terrain and zone scalars are supplied; this
/// regression does not claim native map-loader or full damage parity.
#[test]
fn retail_bridge_base_response_runs_through_the_protected_damage_receiver() {
    use crate::sim::movement::bridge_layer_oracle_tests as native;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    assert!(
        rules.object("HARV").unwrap().to_protect,
        "retail protected War Miner"
    );
    assert_eq!(
        rules.object("MTNK").unwrap().movement_zone,
        crate::rules::locomotor_type::MovementZone::Normal
    );
    let corpus = native::corpus();
    for name in [
        "response_paid_head_split",
        "response_paid_head_split_equal_labels",
    ] {
        let row = corpus["response_seams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["family"] == "drive" && row["input"]["name"] == name)
            .unwrap();
        let mut sim = Simulation::with_seed(0x708080);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session.set_binary_frame_for_test(41);
        for (name, side) in [("Americans", 0), ("Russians", 1)] {
            let owner = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(owner, side, None, false, 0, 10));
        }
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let victim = sim
            .spawn_object("HARV", "Americans", 1, 5, 0, &rules)
            .unwrap();
        let attacker = sim
            .spawn_object("HTNK", "Russians", 10, 5, 0, &rules)
            .unwrap();
        let defender = sim
            .spawn_object("MTNK", "Americans", 5, 5, 0, &rules)
            .unwrap();
        sim.resolve_type_handles(&rules);
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        for supplied in row["input"]["cells"].as_array().unwrap() {
            let x = supplied["xy"][0].as_u64().unwrap() as u16;
            let y = supplied["xy"][1].as_u64().unwrap() as u16;
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            cell.level = supplied["level"].as_i64().unwrap() as u8;
            cell.slope_type = supplied["slope"].as_u64().unwrap() as u8;
            cell.bridge_facts.raw_flags = supplied["flags"].as_u64().unwrap() as u32;
        }
        sim.map.zone_grid = Some(native::zones(terrain, row).into());
        sim.set_playfield_bounds_for_test(Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(8, 0, 0, 8, 8),
        ));
        sim.set_playfield_size_height_for_test(Some(8));
        for (id, input) in [(victim, &row["victim"]), (defender, &row["input"])] {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            let xyz = native::coord(&input["current"]);
            entity.position.set_rx_for_test((xyz.x / 256) as u16);
            entity.position.set_ry_for_test((xyz.y / 256) as u16);
            entity
                .position
                .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(xyz.x % 256));
            entity
                .position
                .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(xyz.y % 256));
            entity.position.set_exact_z_leptons_for_test(Some(xyz.z));
            {
                let loco = entity.locomotor.as_mut().unwrap();
                assert!(loco.ensure_installed_track_state());
                assert!(loco.store_track_head(
                    crate::sim::movement::track_process::TrackFamily::Drive,
                    Some(native::coord(&input["stored_head"]))
                ));
            };
        }
        sim.substrate
            .entities
            .get_mut(defender)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::Cell {
                rx: 9,
                ry: 5,
            }));
        let health = sim.substrate.entities.get(victim).unwrap().health.current();
        let warhead = sim.interner.intern("AP");
        let source_house = Some(sim.substrate.entities.get(attacker).unwrap().owner());
        sim.commit_direct_damage_receiver(
            &rules,
            None,
            super::super::EntityDamageEvent::direct_receiver(
                victim,
                5,
                0,
                attacker,
                source_house,
                warhead,
                super::super::ReceiverCallFlags {
                    ignore_defenses: false,
                    arg6: false,
                },
            ),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            sim.substrate.entities.get(victim).unwrap().health.current() < health,
            "{name}: real damage commit"
        );
        let selected = sim
            .substrate
            .entities
            .get(defender)
            .unwrap()
            .attack_target
            .target();
        assert_eq!(
            selected,
            row["output"]["reachable"]
                .as_bool()
                .unwrap()
                .then_some(TargetKind::Entity(attacker)),
            "{name}: retail responder choice"
        );
    }
}

/// Whether a lone `DEFENDER` with `defender` lines answers the victim's call
/// against the attacker (`Armor=none`), in RA2 Mode or not.
fn defender_answers(ra2: bool, defender: &str) -> bool {
    use crate::sim::movement::bridge_layer_oracle_tests as native;
    let corpus = native::corpus();
    let row = corpus["response_seams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["input"]["family"] == "drive"
                && row["movement_zone"] == 0
                && row["output"]["reachable"] == true
        })
        .unwrap();
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nBaseDefenseDelay=.25\n\
         [AI]\nComputerBaseDefenseResponse=3\n\
         [VehicleTypes]\n0=ATTACKER\n1=VICTIM\n2=DEFENDER\n\
         [ATTACKER]\nStrength=100\nCost=50\nThreatPosed=50\n\
         [VICTIM]\nStrength=100\n\
         [DEFENDER]\nStrength=100\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\n{defender}\
         [GUN]\nDamage=10\nRange=5\nWarhead=WH\n\
         [NUMB]\nDamage=10\nRange=5\nWarhead=ZERO\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [ZERO]\nVerses=0%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )))
    .unwrap();
    rules.set_ra2_for_test(ra2);
    let mut sim = response_world(41, (5, 5));
    let input = &row["input"];
    let terrain = native::terrain(input);
    sim.map.zone_grid = Some(native::zones(&terrain, row).into());
    sim.map.resolved_terrain = Some(terrain);
    sim.set_playfield_bounds_for_test(Some(
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(8, 0, 0, 8, 8),
    ));
    sim.set_playfield_size_height_for_test(Some(8));
    sim.substrate
        .entities
        .insert(native::candidate(&row["victim"], 1, "VICTIM"));
    let mut candidate = native::candidate(input, 3, "DEFENDER");
    candidate.lifecycle.set_in_limbo_for_test(false);
    sim.substrate.entities.insert(candidate);
    sim.scenario_rng = SimRng::new(0x708080);
    respond(&mut sim, &rules);
    sim.substrate
        .entities
        .get(3)
        .unwrap()
        .attack_target
        .target()
        == Some(TargetKind::Entity(2))
}

/// game.exe's RespondToBaseAttack (`0x006D3400`) admits a candidate whose
/// current weapon's warhead does not have `Verses=` 0 against the attacker's
/// armor (`0x006D35F5..0x006D3627`): no GetFireError, no ResourceGatherer=
/// gate. gamemd refuses a gatherer.
#[test]
fn ra2_base_response_admits_by_the_warhead_verses() {
    for (defender, gamemd, game) in [
        ("Primary=GUN\n", true, true),
        ("Primary=GUN\nResourceGatherer=yes\n", false, true),
        ("Primary=NUMB\n", false, false),
    ] {
        assert_eq!(
            [
                defender_answers(false, defender),
                defender_answers(true, defender)
            ],
            [gamemd, game],
            "{defender}"
        );
    }
}

#[test]
fn commander_control_suppresses_native_base_defense_response() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::mission::MissionType;
    use crate::sim::combat::BaseDefenseResponseCallSite;

    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]\nComputerBaseDefenseResponse=3\nBaseDefenseDelay=0.25\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=POWR\n\
         [InfantryTypes]\n0=E1\n[Warheads]\n0=SA\n\
         [POWR]\nStrength=500\nCost=800\n\
         [E1]\nStrength=125\nSpeed=4\nSight=5\nThreatPosed=10\nPrimary=M60\n\
         [M60]\nDamage=15\nROF=20\nRange=4\nWarhead=SA\nProjectile=BULLET\n\
         [BULLET]\nAG=yes\n[SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 7);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let computer = sim.interner.get("Russians").unwrap();
    let victim = sim
        .spawn_object("POWR", "Russians", 8, 8, 0, &rules)
        .unwrap();
    let defender = sim
        .spawn_object("E1", "Russians", 14, 14, 0, &rules)
        .unwrap();
    let attacker = sim
        .spawn_object("E1", "Americans", 10, 8, 0, &rules)
        .unwrap();

    // Brutal VERA commander house suppresses native RespondToBaseAttack.
    {
        let house = sim.houses.get_mut(&computer).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        assert!(house.commander_controls_units(&rules));
    }
    sim.respond_to_base_attack(
        &rules,
        BaseDefenseResponseCallSite::BuildingPrelude,
        victim,
        attacker,
    );
    sim.apply_call_follow_ups(&rules, &mut crate::sim::world::FrameEffects::default());
    assert_eq!(
        sim.entities().get(defender).unwrap().attack_target.target(),
        None,
        "Brutal VERA commander suppresses native RespondToBaseAttack target assignment"
    );

    // Original AI computer house still triggers native RespondToBaseAttack.
    {
        let house = sim.houses.get_mut(&computer).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Original, &rules, 0, 0);
        assert!(!house.commander_controls_units(&rules));
    }
    sim.respond_to_base_attack(
        &rules,
        BaseDefenseResponseCallSite::BuildingPrelude,
        victim,
        attacker,
    );
    sim.apply_call_follow_ups(&rules, &mut crate::sim::world::FrameEffects::default());
    assert_eq!(
        sim.entities().get(defender).unwrap().attack_target.target(),
        Some(crate::sim::combat::TargetKind::Entity(attacker)),
        "Original AI keeps native RespondToBaseAttack target assignment"
    );
    let defender_mission = &sim.entities().get(defender).unwrap().mission;
    assert!(matches!(
        defender_mission
            .current()
            .known()
            .or(defender_mission.queued().known()),
        Some(MissionType::Rescue | MissionType::AreaGuard)
    ));
}
