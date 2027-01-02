//! Team-script tests moved from `sim/scenario_tests/team_script_vm/actions_tests.rs`.
//!
//! Rust regression tests for script actions that act on every member, for
//! the building actions 46 and 47, and for a member leaving its team inside
//! an object-placement scope.

use crate::rules::ini_parser::IniFile;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::team_script_vm::TeamTaskForceDefinition;
use crate::sim::team_script_vm::TeamTaskForceEntry;
use crate::sim::team_script_vm::TeamTypeDefinition;
use crate::sim::team_script_vm::actions::{action_is_ported, team_phobos_attack_mission};
use crate::sim::team_script_vm::member_type_identity;
use crate::sim::team_script_vm::passes::SimTeamActions;
use crate::sim::team_script_vm::passes::SimTeamCoordinateMove;
use crate::sim::team_script_vm::passes::SimTeamMembership;
use crate::sim::team_script_vm::passes::SimTeamPhobosAttack;
use crate::sim::team_script_vm::passes::SimTeamPhobosMove;
use crate::sim::team_script_vm::passes::SimTeamTransport;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::team_script_vm::team_ai::due_patrol_leaders;
use crate::sim::team_script_vm::{TeamScriptAction, TeamScriptDefinition, TeamScriptVm};
use crate::sim::teams::TeamTarget;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::save_codec;

#[test]
fn tesla_charger_team_recalls_an_automatic_target_but_keeps_an_explicit_attack() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    for automatic in [true, false] {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x7E51A);
        crate::sim::team_script_vm::attach(&mut sim);
        let coil = sim
            .spawn_object("TESLA", "Americans", 12, 12, 0, &rules)
            .unwrap();
        let source = sim
            .spawn_object("SHK", "Americans", 11, 12, 0, &rules)
            .unwrap();
        assert!(sim.acquire_adjacent_tesla_coil_for_test(source, &rules));
        sim.apply_call_follow_ups_for_test(&rules);
        if !automatic {
            sim.assign_target_represented(
                source,
                Some(TargetKind::Entity(coil)),
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        }
        let owner = sim.entities().get(source).unwrap().owner();
        let script = sim.interner_mut_for_test().intern("TESLA-RECALL-SCRIPT");
        let type_id = sim.interner_mut_for_test().intern("TESLA-RECALL-TYPE");
        let force = sim.interner_mut_for_test().intern("TESLA-RECALL-FORCE");
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::FixedAimd,
                actions: vec![TeamScriptAction {
                    action_id: 3,
                    argument: 0,
                }],
            });
        let member_type = member_type_identity(sim.entities().get(source).unwrap());
        sim.team_script_vm_mut()
            .vm_mut()
            .register_task_force(TeamTaskForceDefinition {
                id: force,
                group: -1,
                source: TeamAiDefinitionSource::FixedAimd,
                entries: vec![TeamTaskForceEntry {
                    count: 1,
                    member_type,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_team_type(TeamTypeDefinition {
                id: type_id,
                script_id: script,
                task_force_id: force,
                priority: 0,
                is_base_defense: false,
                suicide: false,
                aggressive: true,
                combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                base_zone_relation_enforced: true,
                transport_crossing_required: false,
            });
        let team = sim
            .team_script_vm_mut()
            .vm_mut()
            .create_team(owner, script, vec![source], 0);
        let state = sim
            .team_script_vm_mut()
            .vm_mut()
            .team_mut_for_test(team)
            .unwrap();
        state.set_team_type_id_for_test(Some(type_id));
        state.set_mission_target_for_test(Some(TeamTarget::Cell { x: 25, y: 25 }));
        state.set_focus_for_test(state.mission_target_for_test());
        sim.team_coordinate_move(team, &rules, None, &mut FrameEffects::default());
        let (actor, actor_hot) = sim.entities().get_with_hot(source).unwrap();
        if automatic {
            assert_eq!(actor_hot.attack_target().target(), None);
            assert!(!actor.tesla_charger_for_test().is_active());
            assert_eq!(
                actor_hot.mission().effective(),
                MissionId::from_known(MissionType::Move)
            );
            assert!(actor.navigation.nav_com().is_some());
        } else {
            assert_eq!(
                sim.entities().attack_target_of(source),
                Some(TargetKind::Entity(coil))
            );
            assert!(actor.navigation.nav_com().is_none());
        }
    }
}

fn patrol_team_fixture(armed: bool, waypoint: i32) -> (Simulation, RuleSet, u64, Vec<u64>) {
    let text = if armed {
        let base = RULES.replace(
            "Strength=125\n",
            "Strength=125\nLeadershipRating=5\nPrimary=Rifle\n",
        );
        format!(
            "{base}\n\
          [Rifle]\nDamage=20\nROF=15\nRange=8\nProjectile=Invisible\nWarhead=SA\n\
          [Invisible]\nInvisible=yes\nAG=yes\n[SA]\nVerses=100%\n\
          [AI]\nPatrolScan=1%\n"
        )
    } else {
        format!("{RULES}\n[AI]\nPatrolScan=1%\n")
    };
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&text),
        &IniFile::from_str("[GAPOWR]\nFoundation=2x2\n"),
    )
    .unwrap();
    let mut sim = Simulation::with_seed(0x6ECCE0);
    crate::sim::team_script_vm::attach(&mut sim);
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let (team, members, _) = building_team(&mut sim, &rules, &[(16, waypoint), (2, 0)], &[]);
    let index = waypoint as u32;
    sim.session_mut_for_test().install_waypoints(
        &[(
            index,
            crate::map::waypoints::Waypoint {
                index,
                rx: 30,
                ry: 20,
            },
        )]
        .into(),
    );
    for &member in &members {
        sim.team_script_vm_mut()
            .vm_mut()
            .team_set_member_initiated(team, member);
    }
    let state = sim
        .team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap();
    state.set_cursor_for_test(-1);
    state.set_advance_pending_for_test(true);
    (sim, rules, team, members)
}

/// `teams` armed patrol teams on Script16, the fixture's and three-E1 copies
/// four rows apart, each with an American E1 at (14, its row) that its scan
/// finds. Answers the teams.
fn patrol_scene(teams: u16) -> (Simulation, RuleSet, Vec<u64>) {
    let (mut sim, rules, first, _) = patrol_team_fixture(true, 11);
    let russians = sim.interner().get("Russians").unwrap();
    let script = sim.interner().get("BUILDING SCRIPT").unwrap();
    let rows: Vec<u16> = (0..teams).map(|index| 10 + 4 * index).collect();
    let mut ids = vec![first];
    for &row in &rows[1..] {
        let members = (10..=12)
            .map(|rx| {
                sim.spawn_object_at_height("E1", "Russians", rx, row, 0, 0, &rules)
                    .unwrap()
            })
            .collect();
        ids.push(
            sim.team_script_vm_mut()
                .vm_mut()
                .create_team(russians, script, members, 0),
        );
    }
    for &row in &rows {
        crate::sim::vision::reveal_radius(sim.fog_mut_for_test(), russians, 14, row, 8);
        sim.spawn_object_at_height("E1", "Americans", 14, row, 0, 0, &rules)
            .unwrap();
    }
    for team in &ids {
        let state = sim
            .team_script_vm_mut()
            .vm_mut()
            .team_mut_for_test(*team)
            .unwrap();
        state.set_cursor_for_test(0);
        state.set_advance_pending_for_test(false);
    }
    (sim, rules, ids)
}

/// Four patrol teams through the team step for two periods: each frame's
/// state hash, and the batched answers their scans took, are the same on one
/// worker thread as on four, and every answer made is taken.
#[test]
fn batched_patrol_answers_do_not_depend_on_the_thread_count() {
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let (mut sim, rules, _) = patrol_scene(4);
            crate::sim::team_script_vm::attach(&mut sim);
            sim.batch_target_scans();
            let period = rules.general.patrol_scan_frames() as u32;
            let mut due = 0;
            let hashes: Vec<u64> = (100..100 + 2 * period)
                .map(|frame| {
                    sim.session_mut_for_test().set_binary_frame_for_test(frame);
                    due += due_patrol_leaders(
                        sim.object_placement_scope_depth(),
                        sim.entities(),
                        sim.interner(),
                        sim.team_script_vm().vm(),
                        sim.target_scans_batched(),
                        sim.session().binary_frame(),
                        rules.general.patrol_scan_frames(),
                        &rules,
                    )
                    .len();
                    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
                    sim.state_hash()
                })
                .collect();
            (hashes, sim.batched_scans_used_for_test(), due)
        })
    };
    let four = run(4);
    assert!(four.2 >= 4, "each team's scan is due at least once");
    assert_eq!(four.1, four.2, "each due scan takes its answer");
    assert_eq!(run(1), four);
}

const RULES: &str = "\
[InfantryTypes]
0=E1
[BuildingTypes]
0=GAPOWR
[E1]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[GAPOWR]
Strength=750
";

fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &IniFile::from_str("[GAPOWR]\nFoundation=2x2\n"),
    )
    .expect("team action rules")
}

#[test]
fn script17_replacement_and_next_visit_match_original_controls() {
    let native: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/team_change_script.json")).unwrap();
    for row in native.as_array().unwrap() {
        // A live Rust Team always owns a Script attachment; TeamAI clears
        // StepCompleted before dispatch. The extra native controls establish
        // the NULL old-Script gate and lack of a completion write separately.
        if !row["old_script"].as_bool().unwrap() || row["advance_before"].as_bool().unwrap() {
            continue;
        }
        let rules = rules();
        let mut sim = Simulation::with_seed(0x6E972C);
        crate::sim::team_script_vm::attach(&mut sim);
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let ordinal = row["ordinal"].as_u64().unwrap() as usize;
        let (team, members, _) = building_team(&mut sim, &rules, &[(17, ordinal as i32)], &[]);
        while sim.team_script_vm().vm().script_order_for_test().len() <= ordinal {
            let script_count = sim.team_script_vm().vm().script_order_for_test().len();
            let id = sim
                .interner_mut_for_test()
                .intern(&format!("SCRIPT_{}", script_count));
            sim.team_script_vm_mut()
                .vm_mut()
                .register_script(TeamScriptDefinition {
                    id,
                    actions: vec![TeamScriptAction {
                        action_id: 2,
                        argument: 0,
                    }],
                    source: TeamAiDefinitionSource::Scenario,
                });
        }
        let target = TeamTarget::Cell { x: 20, y: 21 };
        let expected_script = sim.team_script_vm().vm().script_order_for_test()[ordinal];
        let state = sim
            .team_script_vm_mut()
            .vm_mut()
            .team_mut_for_test(team)
            .unwrap();
        state.set_cursor_for_test(0);
        state.set_advance_pending_for_test(row["advance_before"].as_bool().unwrap());
        state.set_mission_target_for_test(Some(target));
        state.set_focus_for_test(Some(target));
        let old_timer = state.guard_timer_for_test();
        let rng_before = sim.scenario_rng().native_state_hex();
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        let state = sim.team_script_vm().vm().team(team).unwrap();
        assert_eq!(state.script_id(), expected_script, "{row}");
        assert_eq!(i64::from(state.cursor()), row["cursor"].as_i64().unwrap());
        assert_eq!(
            state.advance_pending(),
            row["advance_after"].as_bool().unwrap()
        );
        assert_eq!(state.mission_target_for_test(), Some(target), "{row}");
        assert_eq!(state.focus_for_test(), Some(target), "{row}");
        assert_eq!(state.guard_timer_for_test(), old_timer, "{row}");
        assert_eq!(state.members().collect::<Vec<_>>(), members, "{row}");
        if !state.advance_pending() {
            sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
            let state = sim.team_script_vm().vm().team(team).unwrap();
            assert_eq!(
                i64::from(state.cursor()),
                row["next_cursor"].as_i64().unwrap()
            );
            assert_eq!(
                state.advance_pending(),
                row["next_advance"].as_bool().unwrap()
            );
            assert!(state.refusal().is_none());
        }
        assert_eq!(sim.scenario_rng().native_state_hex(), rng_before);
        let restored: TeamScriptVm =
            save_codec::deserialize(&save_codec::serialize(sim.team_script_vm()).unwrap()).unwrap();
        assert_eq!(restored.team(team), sim.team_script_vm().vm().team(team));
    }
    for ares_way in [false, true] {
        assert!(action_is_ported(17, ares_way));
    }
}

/// Script actions 25 (`0x006E9901`), 26 (`0x006E9921`) and 27
/// (`0x006E993E`) play the argument's sound, movie and song, then move on,
/// instead of leaving the team stalled on an unported action.
#[test]
fn sound_movie_and_music_actions_play_and_advance() {
    let rules = rules();
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    let owner = sim.interner_mut_for_test().intern("Russians");
    sim.houses_mut_for_test()
        .register(HouseState::new(owner, 1, None, false, 0, 10));
    let script = sim.interner_mut_for_test().intern("SOUND SCRIPT");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: [(25, 7), (26, 4), (27, 3), (25, 7)]
                .map(|(action_id, argument)| TeamScriptAction {
                    action_id,
                    argument,
                })
                .to_vec(),
        });
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, Vec::new(), 0);
    {
        let state = sim
            .team_script_vm_mut()
            .vm_mut()
            .team_mut_for_test(team)
            .unwrap();
        state.set_cursor_for_test(-1);
        state.set_advance_pending_for_test(true);
    }
    for _ in 0..3 {
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
    }
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(state.cursor(), 2);
    assert!(state.advance_pending());
    assert!(state.refusal().is_none());
    assert!(matches!(
        sim.sound_events_mut_for_test().take_for_test().as_slice(),
        [crate::sim::world::SimSoundEvent::VocCenteredIndex { index: 7 }]
    ));
    assert!(matches!(
        sim.drain_trigger_effects().as_slice(),
        [
            crate::sim::trigger_runtime::TriggerEffect::FullscreenMovie { index: 4 },
            crate::sim::trigger_runtime::TriggerEffect::MusicTheme {
                request: crate::sim::trigger_runtime::ThemeRequest::Index(3),
            }
        ]
    ));
}

/// Script34 uses Zone GetCoords, then the same ground/deck owners as the
/// original camera-coordinate controls. An object Zone keeps its subcell XY.
#[test]
fn script34_focuses_the_zone_at_ground_or_bridge_height_and_finishes_immediately() {
    use crate::sim::components::DriveCoord;
    use crate::sim::trigger_runtime::TriggerEffect;

    let controls: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_action_values.json",
    ))
    .unwrap();
    let controls = controls
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["case_kind"] == "waypoint_coord")
        .unwrap();
    for (name, object_zone, offset) in [
        ("bridge_400", false, [0, 0]),
        ("both_bridge_flags", true, [17, -19]),
    ] {
        let row = controls["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| {
                row["input"]["name"] == name
                    && row["calls"].as_array().unwrap().last().unwrap()["call"] == "focus"
            })
            .unwrap();
        let input = &row["input"];
        let sink = row["calls"].as_array().unwrap().last().unwrap();
        let point = DriveCoord {
            x: sink["coord"][0].as_i64().unwrap() as i32 + offset[0],
            y: sink["coord"][1].as_i64().unwrap() as i32 + offset[1],
            z: 999,
        };
        let cell = (
            input["cell"][0].as_i64().unwrap() as i16,
            input["cell"][1].as_i64().unwrap() as i16,
        );
        let rules = rules();
        let mut sim = Simulation::with_seed(0x6E9ACF);
        crate::sim::team_script_vm::attach(&mut sim);
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let (team, members, _) = building_team(&mut sim, &rules, &[(34, 4), (5, 1)], &[]);
        sim.entities_mut_for_test()
            .get_mut(members[0])
            .unwrap()
            .position
            .put_location(point);
        let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
        let identity = terrain.native_cell_identity(cell);
        terrain.write_native_cell_level(identity, input["level"].as_i64().unwrap_or(0) as u8);
        terrain
            .cell_mut_for_test(cell.0 as u16, cell.1 as u16)
            .unwrap()
            .slope_type = input["slope"].as_u64().unwrap_or(0) as u8;
        terrain.write_native_cell_flags(identity, input["flags"].as_u64().unwrap() as u32);
        let state = sim
            .team_script_vm_mut()
            .vm_mut()
            .team_mut_for_test(team)
            .unwrap();
        state.set_cursor_for_test(0);
        state.set_advance_pending_for_test(false); // The native handler has no first-only gate.
        state.set_zone_for_test(Some(if object_zone {
            TeamTarget::Object(members[0])
        } else {
            TeamTarget::Cell {
                x: cell.0,
                y: cell.1,
            }
        }));
        let rng = rng_state(sim.scenario_rng(), sim.main_rng(), sim.mapgen_rng());
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        assert_eq!(
            sim.drain_trigger_effects(),
            [TriggerEffect::CameraAtCoord {
                coord: [point.x, point.y, sink["coord"][2].as_i64().unwrap() as i32],
                velocity: Some(4),
            }]
        );
        assert_eq!(
            rng_state(sim.scenario_rng(), sim.main_rng(), sim.mapgen_rng()),
            rng
        );
        let state = sim.team_script_vm().vm().team(team).unwrap();
        assert_eq!(state.cursor(), 0);
        assert!(state.advance_pending());
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        assert_eq!(sim.team_script_vm().vm().team(team).unwrap().cursor(), 1);
        assert!(sim.drain_trigger_effects().is_empty());
    }
}

/// The building tests' power plants: the Russians' own, the Americans' near
/// and far ones, and the Germans'.
const PLANTS: [(&str, u16, u16); 4] = [
    ("Russians", 13, 13),
    ("Americans", 20, 10),
    ("Americans", 30, 10),
    ("Germans", 16, 14),
];

/// A Russian team of three E1 at (10..=12, 10) running `actions`, with the
/// Americans as the Russians' enemy and power plants of the given owners at
/// the given cells. Answers the team, its members and the plants in order.
fn building_team(
    sim: &mut Simulation,
    rules: &RuleSet,
    actions: &[(i32, i32)],
    plants: &[(&str, u16, u16)],
) -> (u64, Vec<u64>, Vec<u64>) {
    let mut house = |name: &str, side| {
        let id = sim.interner_mut_for_test().intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(id, side, None, false, 0, 10));
        id
    };
    let russians = house("Russians", 1);
    let americans = house("Americans", 0);
    house("Germans", 0);
    sim.houses_mut_for_test()
        .get_mut(&russians)
        .unwrap()
        .set_enemy_house_for_test(Some(americans));
    let plants = plants
        .iter()
        .map(|&(owner, rx, ry)| {
            sim.spawn_object_at_height("GAPOWR", owner, rx, ry, 0, 0, rules)
                .expect("GAPOWR spawns")
        })
        .collect();
    let members: Vec<u64> = (10..=12)
        .map(|rx| {
            sim.spawn_object_at_height("E1", "Russians", rx, 10, 0, 0, rules)
                .expect("E1 spawns")
        })
        .collect();
    let script = sim.interner_mut_for_test().intern("BUILDING SCRIPT");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: actions
                .iter()
                .map(|&(action_id, argument)| TeamScriptAction {
                    action_id,
                    argument,
                })
                .collect(),
        });
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(russians, script, members.clone(), 0);
    (team, members, plants)
}

#[test]
fn script59_building_gate_and_retained_ammo_route_match_original_controls() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/team_attack_waypoint_building.json",
    ))
    .unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 6);
    for row in rows.as_array().unwrap() {
        let input = &row["input"];
        let type_ammo = input["type_ammo"].as_i64().unwrap();
        // One physical E1 section must carry the corpus's Type+684 prior.
        // Appending a second [E1] body leaves the first body's default Ammo.
        let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
        ini.merge(&IniFile::from_str(&format!("[E1]\nAmmo={type_ammo}\n")));
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str("[GAPOWR]\nFoundation=2x2\n"),
        )
        .unwrap();
        assert_eq!(
            i64::from(rules.object("E1").unwrap().ammo),
            type_ammo,
            "{input}: supplied native type ammo"
        );
        let mut sim = Simulation::new();
        crate::sim::team_script_vm::attach(&mut sim);
        sim.session_mut_for_test().set_binary_frame_for_test(1);
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let first = input["first"].as_bool().unwrap();
        let has_building = input["blocker"] == "building" || !first;
        let plants = if has_building {
            vec![("Americans", 20, 10)]
        } else {
            vec![]
        };
        let (team, members, buildings) = building_team(&mut sim, &rules, &[(59, 11)], &plants);
        if input["blocker"] == "other" {
            sim.spawn_object_at_height("E1", "Americans", 20, 10, 0, 0, &rules)
                .unwrap();
        }
        sim.session_mut_for_test().install_waypoints(
            &[(
                11,
                crate::map::waypoints::Waypoint {
                    index: 11,
                    rx: 20,
                    ry: 10,
                },
            )]
            .into(),
        );
        for &member in &members {
            sim.team_script_vm_mut()
                .vm_mut()
                .team_set_member_initiated(team, member);
            // Supplied native raw+2FC prior for this control. Production
            // non-Aircraft ammunition writers remain the documented owner
            // residual; this fixture does not invent a working reload loop.
            sim.entities_mut_for_test()
                .get_mut(member)
                .unwrap()
                .install_ammo_for_test(Some(crate::sim::ammo::TechnoAmmo::new(
                    input["ammo"].as_i64().unwrap() as i32,
                )));
        }
        if input["count"] == 0 {
            for &member in &members {
                sim.team_remove_member_for_test(team, member, false, &rules);
            }
        }
        if !first {
            sim.team_assign_mission_target(team, Some(TargetKind::Entity(buildings[0])), &rules);
            // Changed waypoint now contains no building. A repeated visit
            // must retain the old target without running the first query.
            sim.session_mut_for_test().install_waypoints(
                &[(
                    11,
                    crate::map::waypoints::Waypoint {
                        index: 11,
                        rx: 30,
                        ry: 20,
                    },
                )]
                .into(),
            );
        }
        let state = sim
            .team_script_vm_mut()
            .vm_mut()
            .team_mut_for_test(team)
            .unwrap();
        state.set_cursor_for_test(if first { -1 } else { 0 });
        state.set_advance_pending_for_test(first);
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        let state = sim.team_script_vm().vm().team(team).unwrap();
        assert_eq!(
            state.mission_target_for_test().is_some(),
            row["target_present"].as_bool().unwrap(),
            "{input}"
        );
        assert_eq!(
            state.advance_pending(),
            row["advance"].as_bool().unwrap(),
            "{input}"
        );
        assert!(state.refusal().is_none(), "{input}");
        if row["coordinate_attack"].as_bool().unwrap() {
            assert_eq!(
                state.mission_target_for_test(),
                Some(TeamTarget::Object(buildings[0])),
                "{input}"
            );
            for &member in &members {
                assert_eq!(
                    sim.entities().attack_target_of(member),
                    Some(crate::sim::combat::TargetKind::Entity(buildings[0])),
                    "{input}: existing CoordinateAttack consumer"
                );
            }
        }
        // The native corpus establishes selector/ammo control routing. This
        // real Rust consumer check does not claim whole joined native scene
        // parity for its separately tested mission/blocker/attack owners.
    }
}

/// Advance until `done` holds for the team, at most `frames` frames.
fn run_team(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &crate::sim::pathfinding::PathGrid,
    team: u64,
    frames: usize,
    done: impl Fn(&crate::sim::team_script_vm::TeamScriptState) -> bool,
) {
    for _ in 0..frames {
        if sim.team_script_vm().vm().team(team).is_none_or(&done) {
            return;
        }
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
    }
}

/// Action 21 (`0x006E9650`): every member scatters from the null coordinate,
/// forced, so each takes a neighbouring cell to walk to, and the action is
/// finished at once.
#[test]
fn scatter_sends_every_member_to_a_neighbouring_cell() {
    let rules = rules();
    let mut sim = Simulation::with_seed(0x6E9650);
    crate::sim::team_script_vm::attach(&mut sim);
    let owner = sim.interner_mut_for_test().intern("Russians");
    sim.houses_mut_for_test()
        .register(HouseState::new(owner, 1, None, false, 0, 10));
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let starts = [(10, 10), (11, 10), (12, 10)];
    let members: Vec<u64> = starts
        .iter()
        .map(|&(rx, ry)| {
            sim.spawn_object_at_height("E1", "Russians", rx, ry, 0, 0, &rules)
                .expect("E1 spawns")
        })
        .collect();
    let script = sim.interner_mut_for_test().intern("SCATTER SCRIPT");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![
                TeamScriptAction {
                    action_id: 21,
                    argument: 0,
                },
                TeamScriptAction {
                    action_id: 49,
                    argument: 0,
                },
            ],
        });
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, members.clone(), 0);

    for _ in 0..30 {
        if sim
            .team_script_vm()
            .vm()
            .team(team)
            .is_some_and(|team| team.cursor() >= 1)
        {
            break;
        }
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
    }

    let state = sim
        .team_script_vm()
        .vm()
        .team(team)
        .expect("the team lives");
    assert!(state.cursor() >= 1, "action 21 finished");
    assert!(state.refusal().is_none());
    for (member, start) in members.iter().zip(starts) {
        match sim.entities().get(*member).unwrap().navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => assert!(
                rx.abs_diff(start.0) <= 1 && ry.abs_diff(start.1) <= 1 && (rx, ry) != start,
                "member {member} heads for ({rx}, {ry}) from {start:?}"
            ),
            other => panic!("member {member} did not scatter: {other:?}"),
        }
    }
}

/// Action 46 (`0x006EE310`): entered with `first` (after action 24), the team
/// takes the power plant its first member's search picks, skipping its own
/// house's: by mode 2 the nearest, the Germans' (a house it is not allied
/// with); by mode 3 the farthest, the Americans' far one. Its members are
/// sent at it. Mode 4 picks none and the action finishes at once.
#[test]
fn the_team_attacks_the_building_its_first_member_finds() {
    let rules = rules();
    for (mode, pick) in [(2, Some(3)), (3, Some(2)), (4, None)] {
        let mut sim = Simulation::with_seed(0x6EE310);
        crate::sim::team_script_vm::attach(&mut sim);
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let (team, members, plants) = building_team(
            &mut sim,
            &rules,
            &[(24, 0), (46, mode << 16), (5, 100)],
            &PLANTS,
        );
        run_team(&mut sim, &rules, &grid, team, 4, |team| {
            team.cursor() >= 2 || team.mission_target_for_test().is_some()
        });
        let state = sim
            .team_script_vm()
            .vm()
            .team(team)
            .expect("the team lives");
        assert!(state.refusal().is_none(), "mode {mode}");
        let Some(pick) = pick else {
            assert_eq!(state.cursor(), 2, "mode {mode}: the action finished");
            assert_eq!(state.mission_target_for_test(), None, "mode {mode}");
            continue;
        };
        assert_eq!(state.cursor(), 1, "mode {mode}");
        assert_eq!(
            state.mission_target_for_test(),
            Some(TeamTarget::Object(plants[pick])),
            "mode {mode}"
        );
        let first = sim.entities().get(members[0]).unwrap();
        // The fixture's E1 carries no weapon, and Foot4D5690 has no unarmed
        // exit: GetWeaponRange answers 0 (`0x007012C0`), CanFireAt is false
        // (`0x006F7237`), the Attack mission passes the drop arms
        // (`0x004D5716..0x004D57E4`), the search runs no ring and the
        // exhausted arm drops the Target (`0x004D69FB`) while setting the
        // passable cell nearest the plant as its destination
        // (`0x004D68E7..0x004D6A58`).
        assert_eq!(
            sim.entities().attack_target_of(members[0]),
            None,
            "mode {mode}: the unarmed first member drops its target"
        );
        assert!(
            first.navigation.nav_com().is_some(),
            "mode {mode}: the first member walks toward the plant"
        );
    }
}

/// Action 47 (`0x006EE3F0`): the team's mission target becomes a cell by the
/// nearest power plant not its own (mode 2: the Germans' at (16, 14)), and
/// its members move. Mode 4 finds none, and the action finishes at once.
#[test]
fn the_team_moves_to_the_building_its_first_member_finds() {
    let rules = rules();
    for mode in [2, 4] {
        let mut sim = Simulation::with_seed(0x6EE3F0);
        crate::sim::team_script_vm::attach(&mut sim);
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let (team, members, _) = building_team(
            &mut sim,
            &rules,
            &[(24, 0), (47, mode << 16), (5, 100)],
            &PLANTS,
        );
        run_team(&mut sim, &rules, &grid, team, 4, |team| team.cursor() >= 2);
        let state = sim
            .team_script_vm()
            .vm()
            .team(team)
            .expect("the team lives");
        assert!(state.refusal().is_none(), "mode {mode}");
        if mode == 4 {
            assert_eq!(state.cursor(), 2, "the action finished");
            continue;
        }
        let Some(TeamTarget::Cell { x, y }) = state.mission_target_for_test() else {
            panic!("mode {mode}: {:?}", state.mission_target_for_test());
        };
        assert!(
            x.abs_diff(16) <= 2 && y.abs_diff(14) <= 2,
            "the cell ({x}, {y}) lies by the Germans' plant"
        );
        assert_eq!(state.cursor(), 1, "the team is on its way");
        assert!(
            members.iter().any(|&member| sim
                .entities()
                .get(member)
                .unwrap()
                .navigation
                .nav_com()
                .is_some()),
            "the members move"
        );
    }
}

/// Run action 46 with `argument` (after action 24) until the team takes a
/// mission target or finishes the action; answers the team's state.
fn attack_building_target(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &crate::sim::pathfinding::PathGrid,
    team: u64,
) -> (i32, Option<TeamTarget>) {
    run_team(sim, rules, grid, team, 4, |team| {
        team.cursor() >= 2 || team.mission_target_for_test().is_some()
    });
    let state = sim
        .team_script_vm()
        .vm()
        .team(team)
        .expect("the team lives");
    assert!(state.refusal().is_none());
    (state.cursor(), state.mission_target_for_test())
}

/// The threat modes read the threat the Russians hold at each plant's
/// GetCoords cell, one cell south-east of a 2x2 plant's Location
/// (`0x006EEC83..0x006EECDB`), in 4x4 blocks: plant A at (11, 20) reads
/// block (3, 5), plant B at (23, 20) block (6, 5). Without threat the first
/// plant wins either mode, a tie keeping the first. Threat 1000 at block
/// (1, 5) and 400 at (7, 5) spill 500 onto A's Location block and 200 onto
/// B's GetCoords block, so mode 1 (most threat) takes B and mode 0 (least)
/// takes A, where Location reads would pick the other.
///
/// Stock only: Ares 3.0 ThreatPosedEstimates_GetIndex `1005D4A0` (hook
/// `0x0056BC54`) moves the row 21 writes away from the blocks these reads
/// take ([`ares_threat_index_moves_a_pillbox_s_threat_off_its_cell`]).
#[test]
fn the_threat_modes_read_each_building_s_getcoords_cell() {
    let rules = rules();
    for (threat, mode, pick) in [(false, 0, 0), (false, 1, 0), (true, 0, 0), (true, 1, 1)] {
        let mut sim = Simulation::with_seed(0x6EEBD0);
        crate::sim::team_script_vm::attach(&mut sim);
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let plants = [("Americans", 11, 20), ("Americans", 23, 20)];
        let (team, _, plants) = building_team(
            &mut sim,
            &rules,
            &[(24, 0), (46, mode << 16), (5, 100)],
            &plants,
        );
        let russians = sim.interner_mut_for_test().intern("Russians");
        let house = sim.houses_mut_for_test().get_mut(&russians).unwrap();
        house.clear_spatial_threat();
        if threat {
            house.adjust_spatial_threat((5, 21), 1000, rules.ares_form());
            house.adjust_spatial_threat((29, 21), 400, rules.ares_form());
        }
        let (_, target) = attack_building_target(&mut sim, &rules, &grid, team);
        assert_eq!(
            target,
            Some(TeamTarget::Object(plants[pick])),
            "threat {threat}, mode {mode}"
        );
    }
}

/// The search's admission inputs (`0x006EEC27..0x006EEC6A`, `0x006EE32B`):
/// a house the Russians are allied with is skipped unless it is
/// `MultiplayPassive=`, and with `OnlyTargetHouseEnemy=` only the current
/// enemy's count, none without an enemy. Mode 2 takes the nearest admitted:
/// the Germans' plant at (16, 14), else the Americans' at (20, 10).
#[test]
fn the_building_search_admits_by_alliance_passivity_and_enemy() {
    use crate::sim::team_script_vm::{TeamTaskForceDefinition, TeamTypeDefinition};
    let rules = rules();
    // (allied with the Germans, Germans passive, only the enemy, an enemy)
    let cases = [
        ((false, false, false, true), Some(3)),
        ((true, false, false, true), Some(1)),
        ((true, true, false, true), Some(3)),
        ((false, false, true, true), Some(1)),
        ((false, false, true, false), None),
    ];
    for ((allied, passive, only_enemy, enemy), pick) in cases {
        let case = (allied, passive, only_enemy, enemy);
        let mut sim = Simulation::with_seed(0x6EE310);
        crate::sim::team_script_vm::attach(&mut sim);
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let (team, _, plants) = building_team(
            &mut sim,
            &rules,
            &[(24, 0), (46, 2 << 16), (5, 100)],
            &PLANTS,
        );
        let russians = sim.interner_mut_for_test().intern("Russians");
        let germans = sim.interner_mut_for_test().intern("Germans");
        if allied {
            sim.house_alliances_mut_for_test()
                .entry("RUSSIANS".into())
                .or_default()
                .insert("GERMANS".into());
        }
        sim.houses_mut_for_test()
            .get_mut(&germans)
            .unwrap()
            .set_multiplay_passive_for_test(passive);
        if !enemy {
            sim.houses_mut_for_test()
                .get_mut(&russians)
                .unwrap()
                .set_enemy_house_for_test(None);
        }
        if only_enemy {
            let team_type = sim.interner_mut_for_test().intern("BUILDING TEAMTYPE");
            let task_force = sim.interner_mut_for_test().intern("BUILDING TASKFORCE");
            let vm = sim.team_script_vm_mut();
            let script_id = vm.team(team).unwrap().script_id();
            vm.vm_mut().register_task_force(TeamTaskForceDefinition {
                id: task_force,
                source: TeamAiDefinitionSource::FixedAimd,
                group: -1,
                entries: Vec::new(),
            });
            vm.vm_mut().register_team_type(TeamTypeDefinition {
                id: team_type,
                script_id,
                task_force_id: task_force,
                priority: 0,
                is_base_defense: false,
                suicide: false,
                aggressive: false,
                combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                base_zone_relation_enforced: true,
                transport_crossing_required: false,
            });
            vm.vm_mut()
                .team_type_ini_mut_for_test(team_type)
                .unwrap()
                .only_target_house_enemy = true;
            vm.vm_mut()
                .team_mut_for_test(team)
                .unwrap()
                .set_team_type_id_for_test(Some(team_type));
        }
        let (cursor, target) = attack_building_target(&mut sim, &rules, &grid, team);
        match pick {
            Some(pick) => assert_eq!(target, Some(TeamTarget::Object(plants[pick])), "{case:?}"),
            None => assert_eq!((cursor, target), (2, None), "{case:?}"),
        }
    }
}

/// Through the production readers: the retail tech-capture scripts' building
/// arguments name the Tech Oil Derrick (`131143` = mode 2, index 71) and the
/// Tech Airport (`131142`, index 70), and the TeamTypes that run them reach
/// only ported actions.
#[test]
fn the_retail_tech_capture_scripts_run_ported_actions() {
    use crate::rules::retail_ini_fixture::retail_ini;
    use crate::rules::team_ai_ini::TeamAiIniRegistry;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    for (name, index) in [("CAOILD", 71), ("CAAIRP", 70)] {
        assert_eq!(rules.object(name).unwrap().base_plan_type_index, index);
    }
    let aimd = retail_ini("aimd.ini").expect("retail AIMD");
    let registry = TeamAiIniRegistry::from_sources(
        &aimd,
        &IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    sim.install_team_ai_registry(&registry, &rules);
    let vm = sim.team_script_vm();
    let capture: Vec<_> = vm
        .vm()
        .scripts_values_for_test()
        .filter(|script| {
            script
                .actions
                .first()
                .is_some_and(|action| action.action_id == 46)
                && matches!(script.actions[0].argument, 131142 | 131143)
        })
        .collect();
    assert!(!capture.is_empty());
    for script in &capture {
        for ares_way in [false, true] {
            assert!(
                script
                    .actions
                    .iter()
                    .all(|action| action_is_ported(action.action_id, ares_way))
            );
        }
    }
    let running = vm
        .vm()
        .team_types_values_for_test()
        .filter(|team_type| {
            capture
                .iter()
                .any(|script| script.id == team_type.script_id)
        })
        .count();
    assert_eq!(running, 6);
}

/// Action 9's types: an MCV that deploys into a 4x4 yard (as retail's), a simple
/// deployer, a `Deployer=` infantryman and a plain one, on buildable ground.
const DEPLOY_RULES: &str = "\
[InfantryTypes]
0=E1
1=GI
[VehicleTypes]
0=AMCV
1=SIEGE
[BuildingTypes]
0=YARD
[Clear]
Buildable=yes
[E1]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[GI]
Strength=125
Speed=4
Deployer=yes
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[AMCV]
Strength=1000
Speed=5
ROT=5
DeploysInto=YARD
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[SIEGE]
Strength=300
Speed=6
IsSimpleDeployer=yes
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[YARD]
Strength=1000
ConstructionYard=yes
[Guard]
Rate=0.016
[Unload]
Rate=0.016
";

struct DeployTeam {
    sim: Simulation,
    rules: RuleSet,
    grid: crate::sim::pathfinding::PathGrid,
    team: u64,
    members: Vec<u64>,
}

/// Action 9 (`0x006ED4D0`) on a team's MCV standing on clear ground: the
/// yard may stand from the MCV's cell, so the MCV drops its destination and
/// queues Unload, and its Mission_Unload deploys it (the yard one cell up
/// and left of it, as Deploy places). The action holds while the MCV is in
/// the team; the MCV leaves it as it becomes the yard, and the team moves on.
#[test]
fn script_action_9_deploys_the_team_s_mcv() {
    let mut team = DeployTeam::new(&[("AMCV", 20, 22)]);
    let mcv = team.members[0];
    team.tick();
    assert!(team.unloading(mcv), "the MCV was ordered to Unload");
    assert!(!team.past_deploy(), "the MCV holds the action");
    for _ in 0..120 {
        if !team.yards().is_empty() && team.past_deploy() {
            break;
        }
        team.tick();
    }
    assert_eq!(team.yards(), [(19, 21)]);
    assert!(team.past_deploy(), "the team moved on");
}

/// A Russian E1 on the yard's origin cell, which only Deploy's (-1, -1)
/// offset reaches, passes action 9's own-cell test, so the MCV is ordered to
/// Unload and Deploy refuses. For an owner no human controls, the refusal
/// clears the site (`Flush_For_Placement`, `0x0073950F..0x00739536`): the E1
/// is told to leave, and the MCV deploys on a later try. A human owner's
/// refusal leaves the E1 where it stands, and the MCV never deploys.
#[test]
fn deploy_refused_for_a_computer_owner_clears_the_site() {
    for human in [false, true] {
        let mut team = DeployTeam::new(&[("AMCV", 20, 22)]);
        let owner = team.sim.interner_mut_for_test().intern("Russians");
        team.sim
            .houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(human);
        let e1 = team
            .sim
            .spawn_object_at_height("E1", "Russians", 19, 21, 0, 0, &team.rules)
            .expect("E1 spawns");
        team.deploy_action();
        assert!(team.unloading(team.members[0]), "human {human}");
        let mut told_to_leave = false;
        for _ in 0..300 {
            team.tick();
            told_to_leave |= team.sim.entities().get(e1).is_some_and(|entity| {
                entity.navigation.nav_com().is_some()
                    || crate::sim::movement::motion_query::is_moving(&entity) == Some(true)
            });
            if !team.yards().is_empty() {
                break;
            }
        }
        assert_eq!(told_to_leave, !human, "human {human}");
        let yards = if human { vec![] } else { vec![(19, 21)] };
        assert_eq!(team.yards(), yards, "human {human}");
    }
}

impl DeployTeam {
    /// The Russians, a computer house that does not build its own base, on
    /// a flat arena, with one object per `(type, cell)` as a team running
    /// action 9, then action 2 (stay).
    fn new(spawns: &[(&str, u16, u16)]) -> Self {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(DEPLOY_RULES),
            &IniFile::from_str("[YARD]\nFoundation=4x4\n"),
        )
        .expect("deploy rules");
        let mut sim = Simulation::with_seed(0x6ED4D0);
        crate::sim::team_script_vm::attach(&mut sim);
        let owner = sim.interner_mut_for_test().intern("Russians");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 1, None, false, 0, 10));
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let members: Vec<u64> = spawns
            .iter()
            .map(|&(name, rx, ry)| {
                sim.spawn_object_at_height(name, "Russians", rx, ry, 0, 0, &rules)
                    .expect("member spawns")
            })
            .collect();
        let script = sim.interner_mut_for_test().intern("DEPLOY SCRIPT");
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::FixedAimd,
                actions: [(9, 0), (2, 0)]
                    .into_iter()
                    .map(|(action_id, argument)| TeamScriptAction {
                        action_id,
                        argument,
                    })
                    .collect(),
            });
        let team = sim
            .team_script_vm_mut()
            .vm_mut()
            .create_team(owner, script, members.clone(), 0);
        Self {
            sim,
            rules,
            grid,
            team,
            members,
        }
    }

    fn tick(&mut self) {
        let commands = self.sim.take_due_commands();
        self.sim
            .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 33);
    }

    /// Runs action 9 for the team once, outside a frame.
    fn deploy_action(&mut self) {
        self.sim
            .team_action_deploy(self.team, &self.rules, None, &mut FrameEffects::default());
    }

    /// Whether `id` was ordered to Unload: queued, or already its mission.
    fn unloading(&self, id: u64) -> bool {
        let unload = MissionId::from_known(MissionType::Unload);
        self.sim
            .entities()
            .mission(id)
            .is_some_and(|mission| mission.queued() == unload || mission.current() == unload)
    }

    /// The cells of the yards standing.
    fn yards(&self) -> Vec<(u16, u16)> {
        self.sim
            .entities()
            .values_with_status()
            .filter(|(entity, status)| {
                !status.is_dying() && self.sim.interner().resolve(entity.type_ref()) == "YARD"
            })
            .map(|(entity, _)| (entity.position.rx(), entity.position.ry()))
            .collect()
    }

    /// The team is gone or past action 9.
    fn past_deploy(&self) -> bool {
        self.sim
            .team_script_vm()
            .vm()
            .team(self.team)
            .is_none_or(|team| team.cursor() >= 1)
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn script_action_51_plays_an_animation_and_finishes_the_step() {
    // TeamClass action 51 (`0x006EF610`): a team that reaches it must not be
    // refused; without the port the whole script froze on an unported action.
    // The argument's high 16 bits are the AnimClass constructor's loop count,
    // which multiplies ELECTRO's retail LoopCount.
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let index = retail
        .rules
        .anim_type_art_read_states()
        .iter()
        .position(|(name, _)| name == "ELECTRO")
        .unwrap() as i32;
    let script = format!("0=51,{}\n1=51,{index}\n2=5,300", (3 << 16) | index);
    let Some((mut scene, team, member)) =
        super::packed_cell_tests::scene(&script, "E2", false, |_| {})
    else {
        return;
    };
    super::packed_cell_tests::frame(&mut scene);
    let sim = scene.sim();
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert!(state.cursor() >= 1, "action 51 advances the cursor");
    assert!(
        state.refusal().is_none(),
        "action 51 is ported, got {:?}",
        state.refusal()
    );
    let mut loops: Vec<_> = sim
        .anims()
        .filter(|(_, anim)| {
            anim.owner_entity() == Some(member)
                && sim.interner().resolve(anim.type_id()) == "ELECTRO"
        })
        .map(|(_, anim)| (anim.native_unique_id(), anim.runtime().loop_remaining))
        .collect();
    loops.sort_unstable();
    let loops: Vec<u8> = loops.into_iter().map(|(_, loops)| loops).collect();
    assert_eq!(loops.len(), 2, "one Anim per visit, attached to the member");
    assert!(loops[1] > 1);
    assert_eq!(u16::from(loops[0]), u16::from(loops[1]) * 3);
}

/// Phobos' `WaitIfNoTarget` (12000) stores retries for the next attack
/// action; its timer never starts, so the action never waits.
#[test]
fn phobos_wait_if_no_target_never_starts_a_never_started_timer() {
    use crate::rules::retail_ini_fixture::retail_battle_rules;

    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    rules.set_phobos_for_test(true);
    assert!(rules.phobos());
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x12000, 48);
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, &rules)
        .expect("tank on land");
    let owner = sim.entities().get(hunter).unwrap().owner();
    let script = sim.interner_mut_for_test().intern("PHOBOS-WAIT-SCRIPT");
    let type_id = sim.interner_mut_for_test().intern("PHOBOS-WAIT-TYPE");
    let force = sim.interner_mut_for_test().intern("PHOBOS-WAIT-FORCE");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![
                TeamScriptAction {
                    action_id: 12000,
                    argument: 2,
                },
                TeamScriptAction {
                    action_id: 10010,
                    argument: 0,
                },
                TeamScriptAction {
                    action_id: 0,
                    argument: 0,
                },
            ],
        });
    let member_type_0 = member_type_identity(sim.entities().get(hunter).unwrap());
    sim.team_script_vm_mut()
        .vm_mut()
        .register_task_force(TeamTaskForceDefinition {
            id: force,
            group: -1,
            source: TeamAiDefinitionSource::FixedAimd,
            entries: vec![TeamTaskForceEntry {
                count: 1,
                member_type: member_type_0,
            }],
        });
    sim.team_script_vm_mut()
        .vm_mut()
        .register_team_type(TeamTypeDefinition {
            id: type_id,
            script_id: script,
            task_force_id: force,
            priority: 0,
            is_base_defense: false,
            suicide: false,
            aggressive: true,
            combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
            base_zone_relation_enforced: true,
            transport_crossing_required: false,
        });
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, vec![hunter], 0);
    sim.team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap()
        .set_team_type_id_for_test(Some(type_id));
    let mut effects = FrameEffects::default();
    sim.session_mut_for_test().set_binary_frame_for_test(0);
    // Phobos 12000 writes only `WaitNoTargetAttempts`. Its `CDTimerClass`
    // starts never started, and `Completed()` is false for that state, so
    // both no-target arms that would set the 30-frame counter are skipped.
    // VERA reproduces that Phobos bug rather than inventing a wait.
    sim.team_step_script(team, &rules, None, &mut effects);
    sim.team_step_script(team, &rules, None, &mut effects);
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(state.phobos_wait_no_target_attempts_for_test(), 2);
    assert_eq!(state.phobos_wait_no_target_counter_for_test(), 0);
    assert!(state.advance_pending());

    sim.session_mut_for_test().set_binary_frame_for_test(30);
    sim.team_step_script(team, &rules, None, &mut effects);
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(state.phobos_wait_no_target_attempts_for_test(), 2);
    assert_eq!(state.phobos_wait_no_target_counter_for_test(), 0);
}

#[test]
fn phobos_14004_writes_the_house_wide_only_target_house_enemy() {
    use crate::rules::retail_ini_fixture::retail_battle_rules;

    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    rules.set_phobos_for_test(true);
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x14004, 48);
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, &rules)
        .expect("tank on land");
    let owner = sim.entities().get(hunter).unwrap().owner();
    let enemy = sim.intern("Americans");
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_enemy_house_for_test(Some(enemy));
    let script = sim.interner_mut_for_test().intern("PHOBOS-FORCE-SCRIPT");
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, vec![hunter], 0);

    sim.team_action_phobos_force_only_target_house_enemy(team, 1);
    let house = sim.houses().get(&owner).unwrap();
    assert_eq!(house.force_only_target_house_enemy_mode(), Some(1));
    assert!(house.force_only_target_house_enemy());
    assert_eq!(
        team_phobos_attack_mission(
            sim.team_script_vm().vm(),
            team,
            Some(crate::sim::combat::PhobosTargetType::Anything),
            None,
            crate::sim::combat::ThreatOrder::Greatest,
            false,
            owner,
            sim.houses(),
        ),
        crate::sim::combat::ScanMission::PhobosAttack {
            target: Some(crate::sim::combat::PhobosTargetType::Anything),
            list: None,
            only_target_house_enemy: Some(enemy),
            order: crate::sim::combat::ThreatOrder::Greatest,
            agent_mode: false,
        }
    );

    sim.team_action_phobos_force_only_target_house_enemy(team, 0);
    let house = sim.houses().get(&owner).unwrap();
    assert_eq!(house.force_only_target_house_enemy_mode(), Some(0));
    assert!(!house.force_only_target_house_enemy());
    assert_eq!(
        team_phobos_attack_mission(
            sim.team_script_vm().vm(),
            team,
            Some(crate::sim::combat::PhobosTargetType::Anything),
            None,
            crate::sim::combat::ThreatOrder::Greatest,
            false,
            owner,
            sim.houses(),
        ),
        crate::sim::combat::ScanMission::PhobosAttack {
            target: Some(crate::sim::combat::PhobosTargetType::Anything),
            list: None,
            only_target_house_enemy: None,
            order: crate::sim::combat::ThreatOrder::Greatest,
            agent_mode: false,
        }
    );

    sim.team_action_phobos_force_only_target_house_enemy(team, 2);
    let house = sim.houses().get(&owner).unwrap();
    assert_eq!(house.force_only_target_house_enemy_mode(), Some(2));

    // Native `SetForceOnlyTargetHouseEnemy` clamps every other value to -1.
    sim.team_action_phobos_force_only_target_house_enemy(team, -1);
    assert_eq!(
        sim.houses()
            .get(&owner)
            .unwrap()
            .force_only_target_house_enemy_mode(),
        None
    );
    assert!(
        !sim.houses()
            .get(&owner)
            .unwrap()
            .force_only_target_house_enemy()
    );
}

#[test]
fn phobos_random_attack_keeps_its_picked_list_item_across_a_target_loss() {
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;

    let patch = IniFile::from_str("[AITargetTypes]\n0=DEST\n[HTNK]\nTargetZoneScanType=any\n");
    let Some(retail) = retail_battle_rules_with_map_patch(&patch) else {
        return;
    };
    let rules = retail.rules;
    assert!(rules.phobos());
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x10004, 48);
    crate::sim::team_script_vm::attach(&mut sim);
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, &rules)
        .expect("tank on land");
    let near = sim
        .spawn_object("DEST", "Americans", 24, 24, 64, &rules)
        .expect("near destroyer");
    let far = sim
        .spawn_object("DEST", "Americans", 24, 32, 64, &rules)
        .expect("far destroyer");
    let owner = sim.entities().get(hunter).unwrap().owner();
    let script = sim.interner_mut_for_test().intern("PHOBOS-RANDOM-SCRIPT");
    let type_id = sim.interner_mut_for_test().intern("PHOBOS-RANDOM-TYPE");
    let force = sim.interner_mut_for_test().intern("PHOBOS-RANDOM-FORCE");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![TeamScriptAction {
                action_id: 10004,
                argument: 0,
            }],
        });
    let member_type_0 = member_type_identity(sim.entities().get(hunter).unwrap());
    sim.team_script_vm_mut()
        .vm_mut()
        .register_task_force(TeamTaskForceDefinition {
            id: force,
            group: -1,
            source: TeamAiDefinitionSource::FixedAimd,
            entries: vec![TeamTaskForceEntry {
                count: 1,
                member_type: member_type_0,
            }],
        });
    sim.team_script_vm_mut()
        .vm_mut()
        .register_team_type(TeamTypeDefinition {
            id: type_id,
            script_id: script,
            task_force_id: force,
            priority: 0,
            is_base_defense: false,
            suicide: false,
            aggressive: true,
            combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
            base_zone_relation_enforced: true,
            transport_crossing_required: false,
        });
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, vec![hunter], 0);
    sim.team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap()
        .set_team_type_id_for_test(Some(type_id));
    let mut effects = FrameEffects::default();
    sim.team_step_script(team, &rules, None, &mut effects);
    let first_target = match sim
        .team_script_vm()
        .vm()
        .team(team)
        .unwrap()
        .mission_target_for_test()
    {
        Some(TeamTarget::Object(id)) => id,
        other => panic!("random attack target: {other:?}"),
    };
    assert!(first_target == near || first_target == far);
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .phobos_attack_item_for_test(),
        Some(0)
    );

    // A dead target is normally cleared by the damage path; clear the
    // team's pointer here and let the repeat action look again.
    let state = sim
        .team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap();
    state.set_mission_target_for_test(None);
    state.set_focus_for_test(None);
    sim.team_step_script(team, &rules, None, &mut effects);
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(
        state.phobos_attack_item_for_test(),
        Some(0),
        "the repeat action keeps its random pick while looking again"
    );
    assert!(state.mission_target_for_test().is_some());
    assert!(
        matches!(
            state.mission_target_for_test(),
            Some(TeamTarget::Object(id)) if id == near || id == far
        ),
        "the action still selects from the list: {:?}",
        state.mission_target_for_test()
    );
}

/// Phobos' list wrappers differ when their list is unusable:
/// `Mission_Attack_List` leaves the line alone, while
/// `Mission_Attack_List1Random` could not draw an entry and steps at once.
#[test]
fn phobos_list_actions_separate_a_missing_list_from_an_empty_random_draw() {
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;

    fn run(rules: crate::rules::ruleset::RuleSet, action_id: i32, seed: u64) -> (bool, i32, i32) {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, seed, 48);
        crate::sim::team_script_vm::attach(&mut sim);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let hunter = sim
            .spawn_object("HTNK", "Russians", 20, 24, 64, &rules)
            .expect("tank on land");
        let owner = sim.entities().get(hunter).unwrap().owner();
        let script = sim.interner_mut_for_test().intern("PHOBOS-LIST-SCRIPT");
        let type_id = sim.interner_mut_for_test().intern("PHOBOS-LIST-TYPE");
        let force = sim.interner_mut_for_test().intern("PHOBOS-LIST-FORCE");
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::FixedAimd,
                actions: vec![TeamScriptAction {
                    action_id,
                    argument: 0,
                }],
            });
        let member_type_0 = member_type_identity(sim.entities().get(hunter).unwrap());
        sim.team_script_vm_mut()
            .vm_mut()
            .register_task_force(TeamTaskForceDefinition {
                id: force,
                group: -1,
                source: TeamAiDefinitionSource::FixedAimd,
                entries: vec![TeamTaskForceEntry {
                    count: 1,
                    member_type: member_type_0,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_team_type(TeamTypeDefinition {
                id: type_id,
                script_id: script,
                task_force_id: force,
                priority: 0,
                is_base_defense: false,
                suicide: false,
                aggressive: true,
                combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                base_zone_relation_enforced: true,
                transport_crossing_required: false,
            });
        let team = sim
            .team_script_vm_mut()
            .vm_mut()
            .create_team(owner, script, vec![hunter], 0);
        sim.team_script_vm_mut()
            .vm_mut()
            .team_mut_for_test(team)
            .unwrap()
            .set_team_type_id_for_test(Some(type_id));
        let mut effects = FrameEffects::default();
        sim.team_step_script(team, &rules, None, &mut effects);
        let state = sim.team_script_vm().vm().team(team).unwrap();
        (
            state.advance_pending(),
            state
                .phobos_attack_item_for_test()
                .map_or(-1, |item| item as i32),
            state.phobos_wait_no_target_counter_for_test(),
        )
    }

    // `Mission_Attack_List` returns without calling `Mission_Attack` when the
    // list index does not exist, so the line stays put with no wait.
    let empty_list = IniFile::from_str("[AITargetTypes]\n0=\n");
    let Some(retail) = retail_battle_rules_with_map_patch(&empty_list) else {
        return;
    };
    let rules = retail.rules;
    assert!(rules.ai_target_types().is_empty());
    assert_eq!(run(rules, 10002, 0x10002), (false, -1, 0));

    // `Mission_Attack_List1Random` finds no live destroyer and completes the
    // action immediately instead of starting a no-target wait.
    let no_destroyer =
        IniFile::from_str("[AITargetTypes]\n0=DEST\n[HTNK]\nTargetZoneScanType=any\n");
    let Some(retail) = retail_battle_rules_with_map_patch(&no_destroyer) else {
        return;
    };
    let rules = retail.rules;
    assert_eq!(rules.ai_target_types(), &[vec!["DEST".to_owned()]]);
    assert_eq!(run(rules, 10004, 0x10004), (true, -1, 0));
}

/// Phobos target type 33 through the real attack action: the team scan must
/// receive the live bridge records, not only the lower-level scan helper.
#[test]
fn phobos_attack_action_10000_target_type_33_reads_the_linked_bridge() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;
    use crate::sim::bridge_state::BridgeRuntimeState;
    use crate::sim::overlay_grid::OverlayGrid;

    let Some(retail) = retail_battle_rules_with_map_patch(&IniFile::from_str(
        "[HTNK]\nTargetZoneScanType=any\n\
         [CABHUT]\nImmune=no\nCapturable=no\n",
    )) else {
        return;
    };
    let rules = retail.rules;
    assert!(rules.phobos());
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x10000, 32);
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    *sim.overlay_grid_mut_for_test() = Some(OverlayGrid::new(32, 32));
    sim.resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .test_set_high_bridge_set_starts(Some(1000), Some(1001));
    *sim.bridge_state_mut_for_test() = Some(BridgeRuntimeState::default());
    let hunter = sim
        .spawn_object("HTNK", "Russians", 10, 16, 64, &rules)
        .expect("tank on land");
    let hut = sim
        .spawn_object("CABHUT", "Americans", 16, 16, 0, &rules)
        .expect("bridge repair hut");
    let owner = sim.entities().get(hunter).unwrap().owner();
    let script = sim.interner_mut_for_test().intern("PHOBOS-33-SCRIPT");
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, vec![hunter], 0);
    let set_cap = |sim: &mut crate::sim::world::Simulation, overlay| {
        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .cell_mut_for_test(16, 16)
            .overlay_id = Some(overlay);
    };

    set_cap(&mut sim, 100);
    sim.team_action_phobos_attack(team, 10000, 33, &rules, None, &mut FrameEffects::default());
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .mission_target_for_test(),
        Some(TeamTarget::Object(hut)),
        "a destroyed linked bridge must admit CABHUT for target type 33"
    );

    set_cap(&mut sim, 74);
    if let Some(team) = sim.team_script_vm_mut().vm_mut().team_mut_for_test(team) {
        team.set_focus_for_test(None);
        team.set_mission_target_for_test(None);
    }
    sim.team_action_phobos_attack(team, 10000, 33, &rules, None, &mut FrameEffects::default());
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .mission_target_for_test(),
        None,
        "a standing linked bridge must reject CABHUT for target type 33"
    );
}

#[test]
fn phobos_attack_team_action_obeys_mind_control_threat_delay() {
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;

    let Some(retail) =
        retail_battle_rules_with_map_patch(&IniFile::from_str("[HTNK]\nTargetZoneScanType=any\n"))
    else {
        return;
    };
    let mut rules = retail.rules;
    rules.set_phobos_for_test(true);
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x10000, 32);
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test().set_binary_frame_for_test(100);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 10, 16, 64, &rules)
        .expect("tank on land");
    let victim = sim
        .spawn_object("MTNK", "Russians", 12, 16, 0, &rules)
        .expect("future mind-controlled victim");
    let controller = sim
        .spawn_object("YURI", "Americans", 30, 30, 0, &rules)
        .expect("enemy mind-control controller");
    assert!(sim.capture_unit_with_threat_delay_for_test(
        controller,
        victim,
        120,
        &rules,
        None,
        &mut FrameEffects::default(),
    ));
    assert_eq!(
        sim.entities().get(victim).unwrap().owner(),
        sim.intern("Americans"),
        "the victim is now an enemy of the team's house"
    );
    let owner = sim.entities().get(hunter).unwrap().owner();
    let script = sim
        .interner_mut_for_test()
        .intern("PHOBOS-THREAT-DELAY-SCRIPT");
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, vec![hunter], 0);
    let target = |sim: &mut Simulation| {
        sim.team_action_phobos_attack(team, 10000, 17, &rules, None, &mut FrameEffects::default());
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .mission_target_for_test()
    };
    assert_eq!(
        target(&mut sim),
        None,
        "the AI attack team skips the victim during MindControl.ThreatDelay"
    );
    sim.session_mut_for_test().set_binary_frame_for_test(220);
    assert_eq!(
        target(&mut sim),
        Some(TeamTarget::Object(victim)),
        "once the threat frame arrives the AI attack team may select the victim"
    );
}

/// Phobos' `RepeatAttackCloserThreat` (10010) is one of its own attack
/// missions. Its `GreatestThreat` walk must apply `TargetZoneScanType=`: the
/// `any` tank takes the Destroyer across the water, while the default `same`
/// tank has no target there.
#[test]
fn phobos_attack_action_10010_follows_the_target_zone() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;

    for (zone, expected_ship) in [("any", true), ("same", false)] {
        let patch = format!("[HTNK]\nTargetZoneScanType={zone}\n");
        let Some(retail) = retail_battle_rules_with_map_patch(&IniFile::from_str(&patch)) else {
            return;
        };
        let rules = retail.rules;
        assert!(rules.phobos());
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x10010, 48);
        crate::sim::team_script_vm::attach(&mut sim);
        crate::sim::arena_fixture::flood(
            &mut sim,
            &rules,
            48,
            (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
        );
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let hunter = sim
            .spawn_object("HTNK", "Russians", 20, 24, 64, &rules)
            .expect("tank on land");
        let ship = sim
            .spawn_object("DEST", "Americans", 26, 24, 64, &rules)
            .expect("destroyer on water");
        let owner = sim.entities().get(hunter).unwrap().owner();
        let script = sim.interner_mut_for_test().intern("PHOBOS-ATTACK-SCRIPT");
        let type_id = sim.interner_mut_for_test().intern("PHOBOS-ATTACK-TYPE");
        let force = sim.interner_mut_for_test().intern("PHOBOS-ATTACK-FORCE");
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::FixedAimd,
                actions: vec![TeamScriptAction {
                    action_id: 10010,
                    argument: 15,
                }],
            });
        let member_type_0 = member_type_identity(sim.entities().get(hunter).unwrap());
        sim.team_script_vm_mut()
            .vm_mut()
            .register_task_force(TeamTaskForceDefinition {
                id: force,
                group: -1,
                source: TeamAiDefinitionSource::FixedAimd,
                entries: vec![TeamTaskForceEntry {
                    count: 1,
                    member_type: member_type_0,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_team_type(TeamTypeDefinition {
                id: type_id,
                script_id: script,
                task_force_id: force,
                priority: 0,
                is_base_defense: false,
                suicide: false,
                aggressive: true,
                combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                base_zone_relation_enforced: true,
                transport_crossing_required: false,
            });
        let team = sim
            .team_script_vm_mut()
            .vm_mut()
            .create_team(owner, script, vec![hunter], 0);
        sim.team_script_vm_mut()
            .vm_mut()
            .team_mut_for_test(team)
            .unwrap()
            .set_team_type_id_for_test(Some(type_id));
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        let target = sim
            .team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .mission_target_for_test();
        assert_eq!(
            target == Some(TeamTarget::Object(ship)),
            expected_ship,
            "TargetZoneScanType={zone} produced {target:?}"
        );
    }
}

#[test]
fn phobos_move_nearest_farthest_and_allies_follow_find_best_object() {
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;

    let Some(retail) =
        retail_battle_rules_with_map_patch(&IniFile::from_str("[HTNK]\nTargetZoneScanType=any\n"))
    else {
        return;
    };
    let rules = retail.rules;
    assert!(rules.phobos());
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x10050, 48);
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, &rules)
        .expect("tank on land");
    let enemy_near = sim
        .spawn_object("HTNK", "Americans", 22, 24, 64, &rules)
        .expect("near enemy tank");
    let enemy_far = sim
        .spawn_object("HTNK", "Americans", 20, 32, 64, &rules)
        .expect("far enemy tank");
    let ally = sim
        .spawn_object("HTNK", "Russians", 24, 24, 64, &rules)
        .expect("allied tank");
    let owner = sim.entities().get(hunter).unwrap().owner();
    let hoisted_0 = sim.interner_mut_for_test().intern("PHOBOS-MOVE-DISTANCE");
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, hoisted_0, vec![hunter], 0);
    let mut effects = FrameEffects::default();
    let prior = crate::sim::components::NavTargetRef::cell(30, 30);
    sim.entities_mut_for_test()
        .get_mut(hunter)
        .unwrap()
        .navigation
        .push_nav_queue_for_test(prior);

    sim.team_action_phobos_move(team, 10050, 1, &rules, None, &mut effects);
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .focus_for_test(),
        Some(TeamTarget::Object(enemy_near)),
        "enemy-closer must keep the closest enemy object"
    );
    let (hunter_entity, hunter_hot) = sim.entities().get_with_hot(hunter).unwrap();
    assert_eq!(
        hunter_hot.mission().queued(),
        crate::sim::mission::MissionId::from_known(MissionType::Move),
        "SetDestination(cell, true) keeps the queued Move"
    );
    assert!(
        matches!(
            hunter_entity.navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::Cell { .. })
        ),
        "the member receives a concrete destination cell"
    );
    assert_eq!(
        hunter_entity.navigation.nav_queue().first(),
        Some(&prior),
        "SetDestination(cell, true) keeps the existing NavQueue"
    );

    sim.team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap()
        .set_focus_for_test(None);
    sim.team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap()
        .set_mission_target_for_test(None);
    sim.team_action_phobos_move(team, 10056, 1, &rules, None, &mut effects);
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .focus_for_test(),
        Some(TeamTarget::Object(enemy_far)),
        "enemy-farther must keep the farthest enemy object"
    );

    sim.team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap()
        .set_focus_for_test(None);
    sim.team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap()
        .set_mission_target_for_test(None);
    sim.team_action_phobos_move(team, 10053, 1, &rules, None, &mut effects);
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .focus_for_test(),
        Some(TeamTarget::Object(ally)),
        "allies-closer must consider the scanning house's allies"
    );
}

#[test]
fn phobos_move_random_list_without_a_live_match_clears_the_one_shot_close() {
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;

    let Some(retail) = retail_battle_rules_with_map_patch(&IniFile::from_str(
        "[AITargetTypes]\n0=HTNK\n[HTNK]\nTargetZoneScanType=any\n",
    )) else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x10052, 48);
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, &rules)
        .expect("tank on land");
    let owner = sim.entities().get(hunter).unwrap().owner();
    let hoisted_0 = sim
        .interner_mut_for_test()
        .intern("PHOBOS-MOVE-EMPTY-RANDOM");
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, hoisted_0, vec![hunter], 0);
    let mut effects = FrameEffects::default();

    // The list exists, but its only live object is the scanning team's own
    // tank, which a non-ally move action rejects. `Mission_Move_List1Random`
    // still calls `Mission_Move`; its no-target arm drops the stored distance.
    sim.team_action_phobos_modify_target_distance(team, 5, &rules);
    sim.team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap()
        .set_advance_pending_for_test(false);
    sim.team_action_phobos_move(team, 10052, 0, &rules, None, &mut effects);
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert!(state.advance_pending());
    assert_eq!(state.phobos_move_close_enough(), None);
    assert_eq!(state.focus_for_test(), None);
}

#[test]
fn phobos_move_random_list_keeps_a_saved_pick_without_a_usable_list() {
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;

    let Some(retail) = retail_battle_rules_with_map_patch(&IniFile::from_str(
        "[AITargetTypes]\n0=HTNK\n[HTNK]\nTargetZoneScanType=any\n",
    )) else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x10052, 48);
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, &rules)
        .expect("tank on land");
    let enemy_a = sim
        .spawn_object("HTNK", "Americans", 22, 24, 64, &rules)
        .expect("enemy tank a");
    let enemy_b = sim
        .spawn_object("HTNK", "Americans", 20, 32, 64, &rules)
        .expect("enemy tank b");
    let owner = sim.entities().get(hunter).unwrap().owner();
    let hoisted_0 = sim.interner_mut_for_test().intern("PHOBOS-MOVE-RANDOM");
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, hoisted_0, vec![hunter], 0);
    let mut effects = FrameEffects::default();

    sim.team_action_phobos_move(team, 10052, 0, &rules, None, &mut effects);
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(state.phobos_attack_item_for_test(), Some(0));
    assert!(
        matches!(
            state.focus_for_test(),
            Some(TeamTarget::Object(id)) if id == enemy_a || id == enemy_b
        ),
        "the random list still selects a live listed object: {:?}",
        state.focus_for_test()
    );

    // A saved pick with a list index that no longer exists does not call
    // `Mission_Move` and must not complete the line.
    let state = sim
        .team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap();
    state.set_focus_for_test(None);
    state.set_mission_target_for_test(None);
    state.set_advance_pending_for_test(false);
    sim.team_action_phobos_move(team, 10052, 99, &rules, None, &mut effects);
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(state.phobos_attack_item_for_test(), Some(0));
    assert!(!state.advance_pending());
    assert_eq!(state.focus_for_test(), None);
}

#[test]
fn phobos_move_tuners_store_cells_and_restore_the_rule_distance() {
    use crate::rules::retail_ini_fixture::retail_battle_rules;

    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x12001, 32);
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 10, 16, 64, &rules)
        .expect("tank on land");
    let owner = sim.entities().get(hunter).unwrap().owner();
    let hoisted_0 = sim.interner_mut_for_test().intern("PHOBOS-MOVE-TUNERS");
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, hoisted_0, vec![hunter], 0);

    sim.team_action_phobos_modify_target_distance(team, 3, &rules);
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(
        f64::from_bits(
            state
                .phobos_move_close_enough()
                .expect("stored distance")
                .bits()
        ),
        3.0
    );
    assert!(state.advance_pending());

    sim.team_script_vm_mut()
        .vm_mut()
        .team_mut_for_test(team)
        .unwrap()
        .set_advance_pending_for_test(false);
    sim.team_action_phobos_modify_target_distance(team, 0, &rules);
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(
        f64::from_bits(
            state
                .phobos_move_close_enough()
                .expect("restored distance")
                .bits()
        ),
        f64::from(rules.general.close_enough) / 256.0
    );

    sim.team_action_phobos_set_move_mission_end_mode(team, 2);
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .phobos_move_mission_end_mode_for_test(),
        2
    );
    sim.team_action_phobos_set_move_mission_end_mode(team, 5);
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .phobos_move_mission_end_mode_for_test(),
        2,
        "an invalid end mode leaves the previous value"
    );
}
#[test]
fn phobos_move_aircraft_without_ammo_requires_alive_not_sinking_aircraft() {
    const MOVE_RULES: &str = "\
        [General]\nPhobos=yes\nFlightLevel=1500\n\
        [VehicleTypes]\n0=TANK\n[AircraftTypes]\n0=ORCA\n\
        [TANK]\nStrength=1000\nSpeed=6\nPrimary=Gun\n\
        Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
        [ORCA]\nStrength=150\nSpeed=14\nAmmo=1\nAirportBound=yes\nFighter=yes\n\
        Primary=Gun\nLocomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
        [Gun]\nDamage=10\nRange=5\nROF=60\nProjectile=Shot\nWarhead=WH\n\
        [Shot]\nROT=1\n[WH]\nVerses=100%\n";
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(MOVE_RULES),
        &IniFile::from_str("[Clear]\nBuildable=yes\n"),
    )
    .expect("move rules");
    for (case, expect_advance) in [("live", true), ("dead", false), ("sinking", false)] {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x10051, 32);
        crate::sim::team_script_vm::attach(&mut sim);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let tank = sim
            .spawn_object("TANK", "Russians", 8, 12, 0, &rules)
            .expect("leader tank");
        let plane = sim
            .spawn_object_at_height("ORCA", "Russians", 8, 10, 0, 0, &rules)
            .expect("landed aircraft");
        let target = sim
            .spawn_object("TANK", "Americans", 16, 12, 0, &rules)
            .expect("enemy target");
        sim.entities_mut_for_test()
            .get_mut(plane)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .set_current_for_test(0);
        match case {
            "dead" => {
                sim.entities_mut_for_test()
                    .status_mut_for_test(plane)
                    .unwrap()
                    .lifecycle_mut_for_test()
                    .set_object_alive_for_test(false);
            }
            "sinking" => {
                sim.entities_mut_for_test()
                    .get_mut(plane)
                    .unwrap()
                    .sinking_mut()
                    .set_active_for_test(true);
            }
            _ => {}
        }
        let owner = sim.entities().get(tank).unwrap().owner();
        let hoisted = sim.interner_mut_for_test().intern("PHOBOS-MOVE-AMMO");
        let team =
            sim.team_script_vm_mut()
                .vm_mut()
                .create_team(owner, hoisted, vec![tank, plane], 0);
        sim.team_action_phobos_move(team, 10050, 1, &rules, None, &mut FrameEffects::default());
        let state = sim.team_script_vm().vm().team(team).unwrap();
        assert_eq!(
            state.advance_pending(),
            expect_advance,
            "{case}: Mission_Move's aircraft-without-ammo test requires IsAlive and !IsSinking"
        );
        if !expect_advance {
            assert_eq!(
                state.focus_for_test(),
                Some(TeamTarget::Object(target)),
                "{case}: the team goes on to acquire its target"
            );
        }
    }
}

#[test]
fn phobos_move_end_status_reads_all_three_arrival_modes() {
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;
    use crate::util::native_x87::NativeF64Bits;

    let Some(retail) =
        retail_battle_rules_with_map_patch(&IniFile::from_str("[HTNK]\nTargetZoneScanType=any\n"))
    else {
        return;
    };
    let rules = retail.rules;
    assert!(rules.phobos());
    let cases: [(i32, f64, u16, bool, bool); 6] = [
        // mode, close cells, target x, initiated, completed. The in-range
        // rows sit exactly on closeEnough so the native `>` keeps them.
        (2, 2.0, 12, true, true),
        (2, 1.0, 12, true, false),
        (1, 2.0, 12, true, true),
        (1, 1.0, 12, true, false),
        (0, 2.0, 12, false, false),
        (0, 2.0, 12, true, true),
    ];
    for (mode, close, target_x, initiated, completed) in cases {
        let mut sim =
            crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x12002 + mode as u64, 32);
        crate::sim::team_script_vm::attach(&mut sim);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let hunter = sim
            .spawn_object("HTNK", "Russians", 10, 16, 64, &rules)
            .expect("tank on land");
        let target = sim
            .spawn_object("HTNK", "Americans", target_x, 16, 64, &rules)
            .expect("target tank");
        let owner = sim.entities().get(hunter).unwrap().owner();
        let hoisted_0 = sim.interner_mut_for_test().intern("PHOBOS-MOVE-END");
        let team = sim
            .team_script_vm_mut()
            .vm_mut()
            .create_team(owner, hoisted_0, vec![hunter], 0);
        let state = sim
            .team_script_vm_mut()
            .vm_mut()
            .team_mut_for_test(team)
            .unwrap();
        state.set_focus_for_test(Some(TeamTarget::Object(target)));
        state.set_phobos_move_mission_end_mode_for_test(mode);
        state
            .set_phobos_move_close_enough_for_test(Some(NativeF64Bits::from_bits(close.to_bits())));
        state.set_member_initiated_for_test(0, initiated);
        state.set_advance_pending_for_test(false);
        sim.team_action_phobos_move(team, 10050, 1, &rules, None, &mut FrameEffects::default());
        let state = sim.team_script_vm().vm().team(team).unwrap();
        assert_eq!(
            state.advance_pending(),
            completed,
            "mode {mode}, close {close}, initiated {initiated} should complete {completed}"
        );
        if completed {
            assert_eq!(state.phobos_move_mission_end_mode_for_test(), 0);
            assert_eq!(state.phobos_move_close_enough(), None);
        } else {
            assert_eq!(state.phobos_move_mission_end_mode_for_test(), mode);
            assert_eq!(
                f64::from_bits(
                    state
                        .phobos_move_close_enough()
                        .expect("unfinished move keeps its distance")
                        .bits()
                ),
                close
            );
        }
    }
}
