//! Rust regression tests for script actions that act on every member, for
//! the building actions 46 and 47, and for a member leaving its team inside
//! an object-placement scope.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::house_state::HouseState;
use crate::sim::team_script_vm::team_ai::due_patrol_leaders;
use crate::sim::team_script_vm::{TeamScriptAction, TeamScriptDefinition, TeamScriptVm};
use crate::sim::world::batch_target_scans;
#[cfg(test)]
use crate::sim::world::batched_scans_used;
use crate::sim::world::rng_state;
use crate::util::save_codec;

fn patrol_corpus() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/team_patrol.json")
}

/// The expected retained bits and periods are executed native outputs, including
/// the decimal-float/percentage distinction. This also exercises the production
/// process reader, rather than independently parsing a scalar for the test.
#[test]
fn patrol_scan_production_reader_and_period_match_original() {
    use crate::rules::native_processing::{
        NativeRulesRegistryState, RulesLayerKind, RulesLayerStack,
    };
    use crate::util::native_x87::NativeF64Bits;
    let native = patrol_corpus();
    let default_bits = u64::from_str_radix(native["default_bits"].as_str().unwrap(), 16).unwrap();
    assert_eq!(
        crate::rules::ruleset::GeneralRules::default()
            .patrol_scan_minutes
            .bits(),
        default_bits
    );
    for row in native["rules"].as_array().unwrap() {
        // The oracle supplies this prior directly. Its 0.1 bits are not the
        // original ReadDouble("10%") result (which is one ulp lower).
        let initial = NativeF64Bits::from_bits(
            u64::from_str_radix(row["initial_bits"].as_str().unwrap(), 16).unwrap(),
        );
        let registry =
            NativeRulesRegistryState::default().with_patrol_scan_minutes_for_test(initial);
        let mut layers = RulesLayerStack::new(IniFile::empty());
        let pass = row["raw"].as_str().map_or_else(
            || "[AI]\nFixtureOnly=1\n".to_owned(),
            |raw| format!("[AI]\nPatrolScan={raw}\n"),
        );
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(&pass));
        let processed = layers
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), registry)
            .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.general.patrol_scan_minutes.bits(),
            u64::from_str_radix(row["output_bits"].as_str().unwrap(), 16).unwrap(),
            "{row}"
        );
        assert_eq!(
            i64::from(rules.general.patrol_scan_frames()),
            row["ticks"].as_i64().unwrap(),
            "{row}"
        );
    }
    // A General-only spelling must not enter the independently gated AI read.
    let misplaced = RuleSet::from_ini(&IniFile::from_str("[General]\nPatrolScan=10%\n")).unwrap();
    assert_eq!(misplaced.general.patrol_scan_minutes.bits(), default_bits);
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
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let (team, members, _) = building_team(&mut sim, &rules, &[(16, waypoint), (2, 0)], &[]);
    let index = waypoint as u32;
    sim.session.install_waypoints(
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
        sim.team_script_vm.team_set_member_initiated(team, member);
    }
    let state = sim.team_script_vm.teams.get_mut(&team).unwrap();
    state.cursor = -1;
    state.advance_pending = true;
    (sim, rules, team, members)
}

/// `teams` armed patrol teams on Script16, the fixture's and three-E1 copies
/// four rows apart, each with an American E1 at (14, its row) that its scan
/// finds. Answers the teams.
fn patrol_scene(teams: u16) -> (Simulation, RuleSet, Vec<u64>) {
    let (mut sim, rules, first, _) = patrol_team_fixture(true, 11);
    let russians = sim.interner.get("Russians").unwrap();
    let script = sim.interner.get("BUILDING SCRIPT").unwrap();
    let rows: Vec<u16> = (0..teams).map(|index| 10 + 4 * index).collect();
    let mut ids = vec![first];
    for &row in &rows[1..] {
        let members = (10..=12)
            .map(|rx| {
                sim.spawn_object_at_height("E1", "Russians", rx, row, 0, 0, &rules)
                    .unwrap()
            })
            .collect();
        ids.push(sim.team_script_vm.create_team(russians, script, members, 0));
    }
    for &row in &rows {
        crate::sim::vision::reveal_radius(&mut sim.fog, russians, 14, row, 8);
        sim.spawn_object_at_height("E1", "Americans", 14, row, 0, 0, &rules)
            .unwrap();
    }
    for team in &ids {
        let state = sim.team_script_vm.teams.get_mut(team).unwrap();
        state.cursor = 0;
        state.advance_pending = false;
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
            batch_target_scans(&mut sim.scan_batch);
            let period = rules.general.patrol_scan_frames() as u32;
            let mut due = 0;
            let hashes: Vec<u64> = (100..100 + 2 * period)
                .map(|frame| {
                    sim.session.set_binary_frame_for_test(frame);
                    due += due_patrol_leaders(
                        sim.object_placement_scope_depth(),
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.team_script_vm,
                        &sim.scan_batch,
                        sim.session.binary_frame(),
                        &rules,
                    )
                    .len();
                    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
                    sim.state_hash()
                })
                .collect();
            (hashes, batched_scans_used(sim.scan_batch.as_ref()), due)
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
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let ordinal = row["ordinal"].as_u64().unwrap() as usize;
        let (team, members, _) = building_team(&mut sim, &rules, &[(17, ordinal as i32)], &[]);
        while sim.team_script_vm.script_order.len() <= ordinal {
            let id = sim
                .interner
                .intern(&format!("SCRIPT_{}", sim.team_script_vm.script_order.len()));
            sim.team_script_vm.register_script(TeamScriptDefinition {
                id,
                actions: vec![TeamScriptAction {
                    action_id: 2,
                    argument: 0,
                }],
                source: TeamAiDefinitionSource::Scenario,
            });
        }
        let target = TeamTarget::Cell { x: 20, y: 21 };
        let expected_script = sim.team_script_vm.script_order[ordinal];
        let state = sim.team_script_vm.teams.get_mut(&team).unwrap();
        state.cursor = 0;
        state.advance_pending = row["advance_before"].as_bool().unwrap();
        state.mission_target = Some(target);
        state.focus = Some(target);
        let old_timer = state.guard_timer;
        let rng_before = sim.scenario_rng.native_state_hex();
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        let state = sim.team_script_vm.team(team).unwrap();
        assert_eq!(state.script_id(), expected_script, "{row}");
        assert_eq!(i64::from(state.cursor()), row["cursor"].as_i64().unwrap());
        assert_eq!(
            state.advance_pending(),
            row["advance_after"].as_bool().unwrap()
        );
        assert_eq!(state.mission_target, Some(target), "{row}");
        assert_eq!(state.focus, Some(target), "{row}");
        assert_eq!(state.guard_timer, old_timer, "{row}");
        assert_eq!(state.members().collect::<Vec<_>>(), members, "{row}");
        if !state.advance_pending() {
            sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
            let state = sim.team_script_vm.team(team).unwrap();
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
        assert_eq!(sim.scenario_rng.native_state_hex(), rng_before);
        let restored: TeamScriptVm =
            save_codec::deserialize(&save_codec::serialize(&sim.team_script_vm).unwrap()).unwrap();
        assert_eq!(restored.team(team), sim.team_script_vm.team(team));
    }
    for ares_way in [false, true] {
        assert!(action_is_ported(17, ares_way));
    }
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
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let (team, members, _) = building_team(&mut sim, &rules, &[(34, 4), (5, 1)], &[]);
        sim.substrate
            .entities
            .get_mut(members[0])
            .unwrap()
            .position
            .put_location(point);
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        let identity = terrain.native_cell_identity(cell);
        terrain.write_native_cell_level(identity, input["level"].as_i64().unwrap_or(0) as u8);
        terrain
            .cell_mut_for_test(cell.0 as u16, cell.1 as u16)
            .unwrap()
            .slope_type = input["slope"].as_u64().unwrap_or(0) as u8;
        terrain.write_native_cell_flags(identity, input["flags"].as_u64().unwrap() as u32);
        let state = sim.team_script_vm.teams.get_mut(&team).unwrap();
        state.cursor = 0;
        state.advance_pending = false; // The native handler has no first-only gate.
        state.zone = Some(if object_zone {
            TeamTarget::Object(members[0])
        } else {
            TeamTarget::Cell {
                x: cell.0,
                y: cell.1,
            }
        });
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        assert_eq!(
            sim.drain_trigger_effects(),
            [TriggerEffect::CameraAtCoord {
                coord: [point.x, point.y, sink["coord"][2].as_i64().unwrap() as i32],
                velocity: Some(4),
            }]
        );
        assert_eq!(
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng
        );
        let state = sim.team_script_vm.team(team).unwrap();
        assert_eq!(state.cursor(), 0);
        assert!(state.advance_pending());
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        assert_eq!(sim.team_script_vm.team(team).unwrap().cursor(), 1);
        assert!(sim.drain_trigger_effects().is_empty());
    }
}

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
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, false, 0, 10));
        id
    };
    let russians = house("Russians", 1);
    let americans = house("Americans", 0);
    house("Germans", 0);
    sim.houses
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
    let script = sim.interner.intern("BUILDING SCRIPT");
    sim.team_script_vm.register_script(TeamScriptDefinition {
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
        .team_script_vm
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
        sim.session.set_binary_frame_for_test(1);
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
        sim.session.install_waypoints(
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
            sim.team_script_vm.team_set_member_initiated(team, member);
            // Supplied native raw+2FC prior for this control. Production
            // non-Aircraft ammunition writers remain the documented owner
            // residual; this fixture does not invent a working reload loop.
            sim.substrate
                .entities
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
            team_assign_mission_target(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &mut sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                team,
                Some(TeamTarget::Object(buildings[0])),
                &rules,
            );
            // Changed waypoint now contains no building. A repeated visit
            // must retain the old target without running the first query.
            sim.session.install_waypoints(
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
        let state = sim.team_script_vm.teams.get_mut(&team).unwrap();
        state.cursor = if first { -1 } else { 0 };
        state.advance_pending = first;
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        let state = sim.team_script_vm.team(team).unwrap();
        assert_eq!(
            state.mission_target.is_some(),
            row["target_present"].as_bool().unwrap(),
            "{input}"
        );
        assert_eq!(
            state.advance_pending,
            row["advance"].as_bool().unwrap(),
            "{input}"
        );
        assert!(state.refusal().is_none(), "{input}");
        if row["coordinate_attack"].as_bool().unwrap() {
            assert_eq!(
                state.mission_target,
                Some(TeamTarget::Object(buildings[0])),
                "{input}"
            );
            for &member in &members {
                assert_eq!(
                    sim.substrate
                        .entities
                        .get(member)
                        .unwrap()
                        .attack_target
                        .target(),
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

/// Action 21 (`0x006E9650`): every member scatters from the null coordinate,
/// forced, so each takes a neighbouring cell to walk to, and the action is
/// finished at once.
#[test]
fn scatter_sends_every_member_to_a_neighbouring_cell() {
    let rules = rules();
    let mut sim = Simulation::with_seed(0x6E9650);
    let owner = sim.interner.intern("Russians");
    sim.houses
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
    let script = sim.interner.intern("SCATTER SCRIPT");
    sim.team_script_vm.register_script(TeamScriptDefinition {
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
        .team_script_vm
        .create_team(owner, script, members.clone(), 0);

    for _ in 0..30 {
        if sim
            .team_script_vm
            .team(team)
            .is_some_and(|team| team.cursor() >= 1)
        {
            break;
        }
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
    }

    let state = sim.team_script_vm.team(team).expect("the team lives");
    assert!(state.cursor() >= 1, "action 21 finished");
    assert!(state.refusal().is_none());
    for (member, start) in members.iter().zip(starts) {
        match sim
            .substrate
            .entities
            .get(*member)
            .unwrap()
            .navigation
            .nav_com()
        {
            Some(NavTargetRef::Cell { rx, ry }) => assert!(
                rx.abs_diff(start.0) <= 1 && ry.abs_diff(start.1) <= 1 && (rx, ry) != start,
                "member {member} heads for ({rx}, {ry}) from {start:?}"
            ),
            other => panic!("member {member} did not scatter: {other:?}"),
        }
    }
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
        let owner = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(owner, 1, None, false, 0, 10));
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let members: Vec<u64> = spawns
            .iter()
            .map(|&(name, rx, ry)| {
                sim.spawn_object_at_height(name, "Russians", rx, ry, 0, 0, &rules)
                    .expect("member spawns")
            })
            .collect();
        let script = sim.interner.intern("DEPLOY SCRIPT");
        sim.team_script_vm.register_script(TeamScriptDefinition {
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
            .team_script_vm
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

    /// Whether `id` was ordered to Unload: queued, or already its mission.
    fn unloading(&self, id: u64) -> bool {
        let unload = MissionId::from_known(MissionType::Unload);
        self.sim.substrate.entities.get(id).is_some_and(|entity| {
            entity.mission.queued() == unload || entity.mission.current() == unload
        })
    }

    /// The cells of the yards standing.
    fn yards(&self) -> Vec<(u16, u16)> {
        self.sim
            .substrate
            .entities
            .values()
            .filter(|entity| {
                !entity.death.is_dying() && self.sim.interner.resolve(entity.type_ref()) == "YARD"
            })
            .map(|entity| (entity.position.rx(), entity.position.ry()))
            .collect()
    }

    /// The team is gone or past action 9.
    fn past_deploy(&self) -> bool {
        self.sim
            .team_script_vm
            .team(self.team)
            .is_none_or(|team| team.cursor() >= 1)
    }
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
