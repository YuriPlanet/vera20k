//! Original team_creation executions. Supplied prior state is explicit for
//! 6EC300/script50; action7 uses real Rust constructors, TaskForce admission,
//! class Unlimbo and scalar cleanup against the original composed executions.
//! Building-exit regressions additionally exercise instruction-derived rules
//! through production owners; they are not original whole-spawn goldens.

use crate::sim::team_script_vm::passes::SimTeamReinforcements;
use crate::sim::team_script_vm::passes::SimTeamActions;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use std::collections::HashMap;

use serde_json::Value;

use super::*;
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::{test_flat_cell, test_grid};
use crate::map::waypoints::Waypoint;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::retail_ini_fixture::retail_rules_and_art;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::rule_policy::TeamLimitScope;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::rules::terrain_rules::TerrainRules;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::rng::SimRng;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::save_codec;

fn rows(kind: &str, count: usize) -> Vec<Value> {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/team_creation.json",
    ))
    .unwrap();
    let selected: Vec<_> = corpus
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["case_kind"] == kind)
        .cloned()
        .collect();
    assert_eq!(selected.len(), count, "native {kind} controls");
    selected
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

#[test]
fn on_trans_only_retained_reader_matches_original_and_survives_save() {
    let control = rows("on_trans_only_reader", 1).remove(0);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
    ))
    .unwrap();
    assert_eq!(
        i32::from(TeamTypeIniMetadata::default().on_trans_only()),
        int(&control["constructor_B3"])
    );
    assert_eq!(control["key"], "OnTransOnly");
    assert_eq!(control["reader_rng_before"], control["reader_rng_after"]);
    let visits = control["rows"].as_array().unwrap();
    assert_eq!(visits.len(), 12);
    for visit in visits {
        // The native sequential reader supplies its retained prior byte.
        // Exercise that same byte across the production fixed AIMD/map passes,
        // including a missing, empty, malformed or wrong-case map key.
        let fixed = IniFile::from_str(&format!(
            "[TeamTypes]\n0=TT\n[TT]\nScript=S\nTaskForce=F\nOnTransOnly={}\n\
             [ScriptTypes]\n0=S\n[S]\n0=5,0\n[TaskForces]\n0=F\n[F]\n0=1,E1\n",
            if int(&visit["before"]) != 0 {
                "yes"
            } else {
                "no"
            }
        ));
        let mut map = "[TeamTypes]\n0=TT\n[TT]\nName=retained\n".to_string();
        if let Some(value) = visit["value"].as_str() {
            map.push_str(&format!("{}={value}\n", visit["key"].as_str().unwrap()));
        }
        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(&map),
            RulePolicy::stock_campaign(),
        );
        let mut interner = crate::sim::intern::StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let id = interner.get("TT").unwrap();
        assert_eq!(
            i32::from(vm.definitions.team_type_ini(id).unwrap().on_trans_only()),
            int(&visit["after"]),
            "{visit}"
        );
        let restored: TeamScriptVm =
            save_codec::deserialize(&save_codec::serialize(&vm).unwrap()).unwrap();
        assert_eq!(
            restored.definitions.team_type_ini(id).unwrap(),
            vm.definitions.team_type_ini(id).unwrap(),
            "{visit}"
        );
        if vm.definitions.team_type_ini(id).unwrap().on_trans_only() {
            use std::hash::Hasher;
            let hash = |vm: &TeamScriptVm| {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                vm.hash_state(0, &mut hasher);
                // A Rust consistency check, not a native CRC golden.
                hasher.finish()
            };
            let mut live = vm.clone();
            let owner = interner.intern("OWNER");
            live.construct_team(id, owner, TeamLimitScope::AllHouses, 0, false, None)
                .unwrap();
            let saved: TeamScriptVm =
                save_codec::deserialize(&save_codec::serialize(&live).unwrap()).unwrap();
            assert_eq!(hash(&saved), hash(&live));
            let mut unrestricted = live.clone();
            unrestricted
                .definitions
                .team_type_ini_mut_for_test(id)
                .unwrap()
                .set_on_trans_only_for_test(false);
            assert_ne!(
                hash(&unrestricted),
                hash(&live),
                "future admission changes authoritative Team state"
            );
        }
    }

    let Some(map_bytes) = crate::rules::retail_ini_fixture::retail_archive_bytes("SOV01UMD.MAP")
    else {
        return;
    };
    assert_eq!(
        crate::util::sha256::sha256_hex(&map_bytes),
        control["map_sha256"].as_str().unwrap()
    );
    let map = IniFile::from_bytes(&map_bytes).unwrap();
    // The selected retail Carrier Team is a map addition. An empty fixed pass
    // isolates its native B3 field without requiring unrelated AI definitions.
    let registry =
        TeamAiIniRegistry::from_sources(&IniFile::from_str(""), &map, RulePolicy::stock_campaign());
    let Some((retail, art)) = retail_rules_and_art() else {
        return;
    };
    let mut layers = crate::rules::native_processing::RulesLayerStack::new(retail);
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        map,
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let stock = &control["stock"];
    let id = interner.get(stock["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        i32::from(vm.definitions.team_type_ini(id).unwrap().on_trans_only()),
        int(&stock["B3"])
    );
}

fn waypoint(sim: &mut Simulation, index: u32, cell: (i16, i16)) {
    sim.session_mut_for_test()
        .install_waypoints(&HashMap::from([(
            index,
            Waypoint {
                index,
                rx: cell.0 as u16,
                ry: cell.1 as u16,
            },
        )]));
}

#[test]
fn shared_team_waypoint_predicate_matches_original_exits_and_dummy_writes() {
    for row in rows("waypoint", 14) {
        let input = &row["input"];
        let mut sim = Simulation::with_seed(31);
        crate::sim::team_script_vm::attach(&mut sim);
        let owner = sim.interner_mut_for_test().intern("OWNER");
        let script = sim.interner_mut_for_test().intern("SCRIPT");
        let index = input["index"].as_u64().unwrap_or(7) as u32;
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::Scenario,
                actions: vec![
                    TeamScriptAction {
                        action_id: input["action"].as_i64().unwrap_or(3) as i32,
                        argument: index as i32,
                    },
                    TeamScriptAction {
                        action_id: 2,
                        argument: 0,
                    },
                ],
            });
        // Original execution supplies precisely this prior formed Team and
        // member→Team reference; the predicate never reads the member object.
        let team = sim
            .team_script_vm_mut()
            .vm_mut()
            .create_team(owner, script, vec![99], 0);
        let state = sim
            .team_script_vm_mut()
            .vm_mut()
            .teams
            .get_mut(&team)
            .unwrap();
        state.formed = input["formed"].as_bool().unwrap_or(true);
        state.cursor = input["cursor"].as_i64().unwrap_or(0) as i32;
        let cell = (
            int(&input["waypoint"][0]) as i16,
            int(&input["waypoint"][1]) as i16,
        );
        waypoint(&mut sim, index, cell);
        let level = input["level"].as_i64().unwrap_or(0) as u8;
        let terrain = test_grid(128, 128, |x, y| {
            let mut result = test_flat_cell(x, y);
            if (x as i16, y as i16) == cell {
                result.level = level;
            }
            result
        });
        terrain.stamp_dummy_cell_requested_coord(-91, 77);
        sim.install_resolved_terrain_for_new_map(terrain);
        sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_normalized_local_size(
            64, 0, 0, 64, 64,
        )));
        assert_eq!(
            member_team_is_moving_outside_playfield(
                sim.playfield_bounds(),
                sim.session(),
                sim.team_script_vm().vm(),
                sim.resolved_terrain(),
                99
            ),
            row["result"].as_bool().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.resolved_terrain().unwrap().dummy_cell_requested_coord(),
            (int(&row["dummy"][0]), int(&row["dummy"][1])),
            "{input}"
        );
    }
}

#[test]
fn flash_team_type_matches_original_member_writes_across_houses() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_flash_team.json",
    ))
    .unwrap();
    let controls = corpus.as_array().unwrap();
    assert_eq!(controls.len(), 3);
    // Null TAction references belong to its dispatcher. This owner replays
    // the original nonnull TeamType calls, including an empty Team registry.
    for row in controls
        .iter()
        .filter(|row| row["input"]["type_present"] == true)
    {
        let input = &row["input"];
        let mut sim = Simulation::new();
        crate::sim::team_script_vm::attach(&mut sim);
        let owners = [
            sim.interner_mut_for_test().intern("OWNER0"),
            sim.interner_mut_for_test().intern("OWNER1"),
        ];
        let types = [
            sim.interner_mut_for_test().intern("088C1A4C"),
            sim.interner_mut_for_test().intern("OtherFlashTeam"),
        ];
        let script = sim.interner_mut_for_test().intern("SCRIPT");
        for (member, initial) in input["initial"].as_array().unwrap().iter().enumerate() {
            let mut entity = GameEntity::test_default(member as u64 + 1, "TANY", "OWNER0", 64, 64);
            entity.set_category_for_test(crate::map::entities::EntityCategory::Infantry);
            // The native member-write body reads none of these admission
            // fields; a retained member is still flashed before retirement.
            let id = entity.stable_id();
            sim.entities_mut_for_test().insert(entity);
            sim.entities_mut_for_test()
                .health_mut_for_test(id)
                .unwrap()
                .set_for_test(0);
            let status = sim.entities_mut_for_test().status_mut_for_test(id).unwrap();
            status.lifecycle_mut_for_test().set_object_alive_for_test(false);
            status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
            sim.entities_mut_for_test()
                .flashing_mut_for_test(id)
                .unwrap()
                .start(int(initial));
        }
        for definition in input["teams"].as_array().unwrap() {
            let members: Vec<_> = definition["members"]
                .as_array()
                .unwrap()
                .iter()
                .map(|member| member.as_u64().unwrap() + 1)
                .collect();
            let owner = owners[definition["owner"].as_u64().unwrap() as usize];
            let team = sim
                .team_script_vm_mut()
                .vm_mut()
                .create_team(owner, script, members, 0);
            sim.team_script_vm_mut()
                .vm_mut()
                .teams
                .get_mut(&team)
                .unwrap()
                .team_type_id = Some(types[usize::from(definition["type"] == "other")]);
        }
        let teams_before = serde_json::to_string(sim.team_script_vm().vm()).unwrap();
        let rng_before = [
            sim.scenario_rng().native_state_hex(),
            sim.main_rng().native_state_hex(),
            sim.mapgen_rng().native_state_hex(),
        ];
        sim.flash_teams_of_type(types[0], int(&row["read"]["value"]));
        let actual: Vec<_> = (0..input["initial"].as_array().unwrap().len())
            .map(|member| sim.entities().flashing(member as u64 + 1).unwrap().frames())
            .collect();
        assert_eq!(
            actual,
            row["stored"]
                .as_array()
                .unwrap()
                .iter()
                .map(int)
                .collect::<Vec<_>>(),
            "{row}"
        );
        assert_eq!(
            serde_json::to_string(sim.team_script_vm().vm()).unwrap(),
            teams_before
        );
        assert_eq!(
            [
                sim.scenario_rng().native_state_hex(),
                sim.main_rng().native_state_hex(),
                sim.mapgen_rng().native_state_hex(),
            ],
            rng_before
        );
        assert!(row["rng_calls"].as_array().unwrap().is_empty());
    }
}

#[test]
fn script50_uses_the_existing_signed_flash_owner_and_original_countdown() {
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    for row in rows("elite_flash", 21) {
        let input = &row["input"];
        let mut sim = Simulation::new();
        crate::sim::team_script_vm::attach(&mut sim);
        let owner = sim.interner_mut_for_test().intern("OWNER");
        let script = sim.interner_mut_for_test().intern("SCRIPT");
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::Scenario,
                actions: vec![TeamScriptAction {
                    action_id: 50,
                    argument: int(&input["argument"]),
                }],
            });
        let initial = row["initial"].as_array().unwrap();
        let members: Vec<_> = initial
            .iter()
            .enumerate()
            .map(|(index, count)| {
                let id = index as u64 + 1;
                let entity = GameEntity::test_default(id, "MTNK", "OWNER", 64, 64);
                sim.entities_mut_for_test().insert(entity);
                sim.entities_mut_for_test()
                    .flashing_mut_for_test(id)
                    .unwrap()
                    .start(int(count));
                id
            })
            .collect();
        let team = sim
            .team_script_vm_mut()
            .vm_mut()
            .create_team(owner, script, members.clone(), 0);
        if input["first"].as_bool().unwrap() {
            let state = sim
                .team_script_vm_mut()
                .vm_mut()
                .teams
                .get_mut(&team)
                .unwrap();
            state.cursor = -1;
            state.advance_pending = true;
        }
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        let counters = |sim: &Simulation| {
            members
                .iter()
                .map(|&id| sim.entities().flashing(id).unwrap().frames())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            counters(&sim),
            row["stored"]
                .as_array()
                .unwrap()
                .iter()
                .map(int)
                .collect::<Vec<_>>(),
            "{input}"
        );
        assert_eq!(
            sim.team_script_vm().vm().teams[&team].advance_pending,
            row["advance"].as_bool().unwrap(),
            "{input}"
        );
        for step in row["steps"].as_array().unwrap() {
            let active: Vec<_> = members
                .iter()
                .map(|&id| {
                    sim.entities_mut_for_test()
                        .flashing_mut_for_test(id)
                        .unwrap()
                        .tick_for_test()
                })
                .collect();
            assert_eq!(
                active,
                step["active"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|value| value.as_bool().unwrap())
                    .collect::<Vec<_>>(),
                "{input}"
            );
            assert_eq!(
                counters(&sim),
                step["counters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(int)
                    .collect::<Vec<_>>(),
                "{input}"
            );
        }
    }
}

pub(crate) fn reinforcement_world(
    rules: &RuleSet,
    terrain_rules: &TerrainRules,
    input: &Value,
) -> Simulation {
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(sim.interner_mut_for_test(), rules);
    sim.resolve_type_handles(rules);
    // Native crop's selected ordinary cells are level4/slope0/Road1.
    // Allocation/bounds are declared prior inputs, not a full map-load claim.
    let road = terrain_rules.semantics_for_land_type(1).unwrap();
    let mut terrain = test_grid(128, 128, |x, y| {
        let mut cell = test_flat_cell(x, y);
        cell.level = 4;
        cell.land_type = 1;
        cell.base_land_type = 1;
        cell.speed_costs = road.speed_costs.clone();
        cell.base_speed_costs = road.speed_costs.clone();
        cell
    });
    if input["droppod"].as_bool().unwrap_or(false) {
        // FootMissions inherits OriginalRim's sparse Anytown crop: y47..61,
        // x82..93; every other native table slot is NULL. Geometry corpus
        // anytown_geometry.json.gz payload e86df51f..1bb164 binds physical
        // XMP03T4.MAP 7a390de3..9e17e; this is not a whole-map load.
        // The House-edge origin therefore uses the unchanged Dummy level0,
        // while the transport waypoint's real crop cell retains level4.
        let allocated: Vec<_> = (47_u16..62)
            .flat_map(|y| (82_u16..94).map(move |x| (x, y)))
            .collect();
        terrain.test_set_native_allocated_cells(&allocated);
        assert_eq!(terrain.shared_cell_dummy().snapshot().level, 0);
    }
    let path = crate::sim::pathfinding::PathGrid::from_resolved_terrain(&terrain);
    sim.install_fixture_path_grid(Some(&path));
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.session_mut_for_test().set_map_width_for_test(80);
    sim.session_mut_for_test().set_map_height_for_test(85);
    sim.session_mut_for_test().set_binary_frame_for_test(1);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_normalized_local_size(
        80, 5, 5, 70, 73,
    )));
    sim.set_playfield_size_height_for_test(Some(85));
    let country = sim.interner_mut_for_test().intern("Americans");
    let owner = sim.interner_mut_for_test().intern("Americans");
    let enemy = sim.interner_mut_for_test().intern("ENEMY");
    let mut house = HouseState::new(owner, 0, Some(country), true, 0, 10);
    house.initialize_scenario_parameters_for_test(
        crate::map::houses::ScenarioHouseParameters {
            tech_level: 10,
            credits: 0,
            edge: input["edge"].as_i64().unwrap_or(0) as i32,
            ratio_team_aircraft: 75,
            ratio_team_infantry: 75,
            ratio_team_units: 75,
        },
        None,
        Some(&rules.general),
    );
    sim.houses_mut_for_test().register(house);
    sim.houses_mut_for_test()
        .register(HouseState::new(enemy, 0, Some(country), true, 0, 10));
    sim.session_mut_for_test().set_current_house_for_test(Some(
        if input["allied"].as_bool().unwrap_or(true) {
            owner
        } else {
            enemy
        },
    ));
    let definitions_inputs = input["definitions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(input));
    let mut definitions = "[TeamTypes]\n".to_string();
    for (index, definition) in definitions_inputs.iter().enumerate() {
        definitions.push_str(&format!(
            "{index}={}\n",
            definition["team_name"].as_str().unwrap_or("TT")
        ));
    }
    // Native INI keeps physical duplicate sections, rather than merging
    // their bodies. Emit each registry once before its definition sections.
    definitions.push_str("[ScriptTypes]\n");
    for index in 0..definitions_inputs.len() {
        definitions.push_str(&format!(
            "{index}={}\n",
            if definitions_inputs.len() == 1 {
                "S".to_string()
            } else {
                format!("S{index}")
            }
        ));
    }
    definitions.push_str("[TaskForces]\n");
    for index in 0..definitions_inputs.len() {
        definitions.push_str(&format!(
            "{index}={}\n",
            if definitions_inputs.len() == 1 {
                "F".to_string()
            } else {
                format!("F{index}")
            }
        ));
    }
    for (index, definition) in definitions_inputs.iter().enumerate() {
        let team_name = definition["team_name"].as_str().unwrap_or("TT");
        let script = if definitions_inputs.len() == 1 {
            "S".to_string()
        } else {
            format!("S{index}")
        };
        let task_force = if definitions_inputs.len() == 1 {
            "F".to_string()
        } else {
            format!("F{index}")
        };
        definitions.push_str(&format!(
            "[{team_name}]\nHouse=Americans\nScript={script}\nTaskForce={task_force}\nWaypoint=E\nVeteranLevel={}\nMax={}\n",
            definition["veteran"].as_i64().unwrap_or(1),
            definition["max"].as_i64().unwrap_or(-1)
        ));
        for (field, key) in [
            ("full", "Full"),
            ("transports_return_on_unload", "TransportsReturnOnUnload"),
            ("droppod", "Droppod"),
            ("use_transport_origin", "UseTransportOrigin"),
        ] {
            if let Some(value) = definition[field].as_bool() {
                definitions.push_str(&format!("{key}={}\n", if value { "yes" } else { "no" }));
            }
        }
        if let Some(letters) = definition["transport_waypoint_letters"].as_str() {
            definitions.push_str(&format!("TransportWaypoint={letters}\n"));
        }
        definitions.push_str(&format!("[{script}]\n"));
        if let Some(steps) = definition["script_steps"].as_array() {
            for (index, step) in steps.iter().enumerate() {
                definitions.push_str(&format!("{index}={},{}\n", int(&step[0]), int(&step[1])));
            }
        } else {
            definitions.push_str(&format!(
                "0={}\n",
                definition["script"].as_str().unwrap_or("3,4")
            ));
        }
        definitions.push_str(&format!("[{task_force}]\n"));
        for (index, entry) in definition["entries"].as_array().unwrap().iter().enumerate() {
            definitions.push_str(&format!(
                "{index}={},{}\n",
                int(&entry[1]),
                entry[0].as_str().unwrap()
            ));
        }
    }
    let registry = TeamAiIniRegistry::from_sources(
        &IniFile::from_str(&definitions),
        &IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    sim.install_team_ai_registry(&registry, rules);
    let mut waypoints = HashMap::from([(
        4,
        Waypoint {
            index: 4,
            rx: int(&input["origin"][0]) as u16,
            ry: int(&input["origin"][1]) as u16,
        },
    )]);
    if let Some(origin) = input["transport_origin"].as_array() {
        waypoints.insert(
            5,
            Waypoint {
                index: 5,
                rx: int(&origin[0]) as u16,
                ry: int(&origin[1]) as u16,
            },
        );
    }
    if let Some(origin) = input["override_cell"].as_array() {
        waypoints.insert(
            6,
            Waypoint {
                index: 6,
                rx: int(&origin[0]) as u16,
                ry: int(&origin[1]) as u16,
            },
        );
    }
    // Scenario installation replaces the whole waypoint table. The native
    // Droppod prior retains both requested and transport origins at once.
    sim.session_mut_for_test().install_waypoints(&waypoints);
    assert_eq!(
        sim.session().waypoint_cell(4),
        Some((
            int(&input["origin"][0]) as i16,
            int(&input["origin"][1]) as i16
        )),
        "{input}: supplied native reinforcement waypoint"
    );
    sim
}

#[test]
fn droppod_reinforcements_bypass_a_nearby_refinery() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/team_paradrop_transport.json",
    ))
    .unwrap();
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    for row in corpus
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["case_kind"] == "droppod_transport")
    {
        let input = &row["input"];
        let mut sim = reinforcement_world(&rules, &terrain_rules, input);
        let origin = (
            int(&input["origin"][0]) as u16,
            int(&input["origin"][1]) as u16,
        );
        sim.spawn_object_at_height("GAREFN", "Americans", origin.0 + 1, origin.1, 4, 0, &rules)
            .unwrap();
        let team_type = sim.interner().get("TT").unwrap();
        assert!(
            sim.spawn_team_reinforcements(
                team_type,
                -1,
                &rules,
                Some(&overlay),
                &mut FrameEffects::default(),
            )
            .0
        );
        assert_eq!(
            sim.entities()
                .values()
                .filter(|entity| entity.category().is_aircraft())
                .count(),
            1
        );
        let members: Vec<_> = sim
            .entities()
            .values_with_status()
            .filter(|(entity, _)| entity.category().is_infantry())
            .collect();
        assert_eq!(members.len(), 2);
        assert!(members.iter().all(|(_, status)| status.in_limbo()));
    }
}

/// Ares 3.0 TeamTypeClass_CreateInstance_Plane (1003A340, hook 0x65DBB3):
/// the carrier is the head owner's GetParadropPlane, here its Country's
/// `ParaDrop.Aircraft=`, not the PDPLANE literal.
#[test]
#[ignore = "slow; CI runs it"]
fn ares_droppod_reinforcement_carrier_is_the_countrys_paradrop_plane() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/team_paradrop_transport.json",
    ))
    .unwrap();
    let Some((mut ini, art)) = retail_rules_and_art() else {
        return;
    };
    ini.merge(&crate::rules::ini_parser::IniFile::from_str(
        "[Americans]\nParaDrop.Aircraft=CARGOPLANE\n",
    ));
    let mut rules = RuleSet::from_ini(&ini).expect("patched retail rules");
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let row = corpus
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["case_kind"] == "droppod_transport")
        .unwrap();
    let mut sim = reinforcement_world(&rules, &terrain_rules, &row["input"]);
    crate::sim::team_script_vm::attach(&mut sim);
    let team_type = sim.interner().get("TT").unwrap();
    assert!(
        sim.spawn_team_reinforcements(
            team_type,
            -1,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default(),
        )
        .0
    );
    let planes: Vec<_> = sim
        .entities()
        .values()
        .filter(|entity| entity.category().is_aircraft())
        .map(|entity| sim.interner().resolve(entity.type_ref()).to_owned())
        .collect();
    assert_eq!(planes, ["CARGOPLANE"]);
}

#[test]
fn droppod_reinforcement_carrier_matches_original_constructor_cargo_and_orders() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/team_paradrop_transport.json",
    ))
    .unwrap();
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let rows: Vec<_> = corpus
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["case_kind"] == "droppod_transport")
        .collect();
    assert_eq!(
        rows.len(),
        2,
        "selected original waypoint/House-edge controls"
    );
    for row in rows {
        let input = &row["input"];
        let mut sim = reinforcement_world(&rules, &terrain_rules, input);
        *sim.native_unique_ids_mut_for_test() = Some(NativeUniqueIdCursor::test_at_current_value(
            int(&row["id_before"]) as u32,
        ));
        *sim.scenario_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
        *sim.main_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
        *sim.mapgen_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["mapgen"].as_str().unwrap());
        let team_type = sim.interner().get("TT").unwrap();
        let (returned, review) = sim.spawn_team_reinforcements(
            team_type,
            -1,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default(),
        );
        assert_eq!(i32::from(returned), int(&row["returned"]), "{input}");
        let created: Vec<_> = sim
            .entities()
            .values()
            .map(|entity| entity.native_unique_id())
            .collect();
        let expected = |value: &Value| {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(int)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            created,
            expected(&row["created_ids"]),
            "{input}: members precede carrier"
        );
        let plane = sim
            .entities()
            .values()
            .find(|entity| entity.native_unique_id() == int(&row["plane"]["native_id"]))
            .unwrap();
        let xyz = crate::sim::movement::ground_pose::object_location(
            plane,
            sim.entities().on_bridge(plane.stable_id()),
            sim.resolved_terrain(),
        );
        assert_eq!(
            vec![xyz.x, xyz.y, xyz.z],
            expected(&row["plane"]["xyz"]),
            "{input}"
        );
        let plane_mission = sim.entities().mission(plane.stable_id()).unwrap();
        assert_eq!(
            plane_mission.current().raw(),
            int(&row["plane"]["mission"]),
            "{input}"
        );
        assert_eq!(
            plane_mission.queued().raw(),
            int(&row["plane"]["queued"]),
            "{input}"
        );
        assert_eq!(
            sim.entities().in_limbo(plane.stable_id()),
            row["plane"]["limbo"].as_bool().unwrap(),
            "{input}"
        );
        assert_eq!(
            plane.is_mission_only(),
            row["plane"]["mission_only"].as_bool().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.team_script_vm()
                .vm()
                .team_for_member(plane.stable_id())
                .is_some(),
            row["plane"]["team_present"].as_bool().unwrap(),
            "{input}"
        );
        assert_eq!(
            plane.navigation.nav_com().is_some(),
            row["plane"]["nav_present"].as_bool().unwrap(),
            "{input}"
        );
        let native_id = |id| sim.entities().get(id).unwrap().native_unique_id();
        assert_eq!(
            sim.entities().attack_target_of(plane.stable_id()).unwrap(),
            crate::sim::combat::TargetKind::Cell(
                int(&row["plane"]["target_cell"][0]) as u16,
                int(&row["plane"]["target_cell"][1]) as u16
            ),
            "{input}"
        );
        assert_eq!(
            plane
                .passenger_role()
                .cargo()
                .unwrap()
                .passengers()
                .iter()
                .copied()
                .map(native_id)
                .collect::<Vec<_>>(),
            expected(&row["plane"]["cargo"]),
            "{input}"
        );
        let team = sim.team_script_vm().vm().teams.values().next().unwrap();
        assert_eq!(
            team.members().map(native_id).collect::<Vec<_>>(),
            expected(&row["members"]),
            "{input}"
        );
        let limbo: Vec<_> = sim
            .entities()
            .values_with_status()
            .filter(|(entity, _)| entity.category().is_infantry())
            .map(|(_, status)| status.in_limbo())
            .collect();
        assert_eq!(
            limbo,
            row["member_limbo"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_bool().unwrap())
                .collect::<Vec<_>>(),
            "{input}"
        );
        assert_eq!(
            review,
            (int(&row["recent_counter"]) != 0).then(|| (
                int(&row["recent_cell"][0]) as i16,
                int(&row["recent_cell"][1]) as i16
            )),
            "{input}"
        );
        assert!(!sim.object_placement_scope_active(), "{input}");
        assert_eq!(
            native_identity_cursor(sim.native_unique_ids()),
            Some(int(&row["id_after"]) as u32),
            "{input}"
        );
        for stream in ["scenario", "main", "mapgen"] {
            let actual = match stream {
                "scenario" => sim.scenario_rng().native_state_hex(),
                "main" => sim.main_rng().native_state_hex(),
                _ => sim.mapgen_rng().native_state_hex(),
            };
            assert_eq!(
                actual,
                row["rng_after"][stream].as_str().unwrap(),
                "{input}"
            );
        }
    }
}

#[test]
fn transport_origin_fields_match_original_retained_reads_and_survive_save_hash() {
    use std::hash::Hasher;
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/team_paradrop_transport.json",
    ))
    .unwrap();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
    ))
    .unwrap();
    let rows: Vec<_> = corpus
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["case_kind"] == "transport_input")
        .collect();
    assert_eq!(rows.len(), 4, "native retained input controls");
    for row in rows {
        let before = &row["before"];
        let mut fixed = format!(
            "[TeamTypes]\n0=TT\n[TT]\nScript=S\nTaskForce=F\nUseTransportOrigin={}\n",
            if before["use_transport_origin"].as_bool().unwrap() {
                "yes"
            } else {
                "no"
            }
        );
        if int(&before["transport_waypoint"]) != -1 {
            fixed.push_str(&format!(
                "TransportWaypoint={}\n",
                before["letters"].as_str().unwrap()
            ));
        }
        fixed.push_str("[ScriptTypes]\n0=S\n[S]\n0=5,0\n[TaskForces]\n0=F\n[F]\n0=1,E1\n");
        let mut map = "[TeamTypes]\n0=TT\n[TT]\nName=retained\n".to_string();
        for (key, value) in row["fields"].as_object().unwrap() {
            map.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
        let registry = TeamAiIniRegistry::from_sources(
            &IniFile::from_str(&fixed),
            &IniFile::from_str(&map),
            RulePolicy::stock_campaign(),
        );
        let mut interner = crate::sim::intern::StringInterner::new();
        let (mut vm, diagnostics) =
            TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let id = interner.get("TT").unwrap();
        let metadata = &vm.definitions.team_type_ini(id).unwrap();
        assert_eq!(
            metadata.use_transport_origin(),
            row["after"]["use_transport_origin"].as_bool().unwrap(),
            "{row}"
        );
        assert_eq!(
            metadata.transport_waypoint(),
            int(&row["after"]["transport_waypoint"]),
            "{row}"
        );
        assert_eq!(
            row["rng_before"], row["rng_after"],
            "native input reads draw nothing"
        );
        let owner = interner.intern("OWNER");
        vm.construct_team(id, owner, TeamLimitScope::AllHouses, 0, false, None)
            .unwrap();
        let restored: TeamScriptVm =
            save_codec::deserialize(&save_codec::serialize(&vm).unwrap()).unwrap();
        assert_eq!(
            restored.definitions.team_type_ini(id).unwrap(),
            vm.definitions.team_type_ini(id).unwrap()
        );
        let hash = |vm: &TeamScriptVm| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            vm.hash_state(0, &mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&restored), hash(&vm));
        let metadata = vm.definitions.team_type_ini_mut_for_test(id).unwrap();
        metadata.set_use_transport_origin_for_test(!metadata.use_transport_origin());
        assert_ne!(
            hash(&restored),
            hash(&vm),
            "active input gate survives state hashing"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn full_reinforcement_members_cargo_and_scalar_cleanup_match_original() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/team_full_transport.json",
    ))
    .unwrap();
    let Some((mut ini, art)) = retail_rules_and_art() else {
        return;
    };
    // This is the declared native control prior, not a retail MTNK/YHVR
    // capability claim. Both sides retain the physical MTNK/E1 constructors;
    // only Passengers is supplied to reach the Full cargo branch.
    ini.merge(&IniFile::from_str("[MTNK]\nPassengers=16\n"));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let rows = corpus.as_array().unwrap();
    assert_eq!(rows.len(), 3, "selected original Full controls");
    for row in rows {
        let input = &row["input"];
        let mut sim = reinforcement_world(&rules, &terrain_rules, input);
        crate::sim::team_script_vm::attach(&mut sim);
        *sim.native_unique_ids_mut_for_test() = Some(NativeUniqueIdCursor::test_at_current_value(
            int(&row["id_before"]) as u32,
        ));
        *sim.scenario_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
        *sim.main_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
        *sim.mapgen_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["mapgen"].as_str().unwrap());
        let team_type = sim.interner().get("TT").unwrap();
        let placement_members = sim
            .create_reinforcement_members(team_type, &rules, &mut FrameEffects::default())
            .expect("original Full constructor result");
        let created: Vec<_> = sim
            .entities()
            .values()
            .map(|entity| (entity.stable_id(), entity.native_unique_id()))
            .collect();
        let native_ids = |ids: &[u64]| {
            ids.iter()
                .map(|id| created.iter().find(|(stable, _)| stable == id).unwrap().1)
                .collect::<Vec<_>>()
        };
        let values = |value: &Value| {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(int)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            created
                .iter()
                .map(|(_, native)| *native)
                .collect::<Vec<_>>(),
            values(&row["created_ids"]),
            "{input} construction order"
        );
        assert_eq!(
            placement_members.len(),
            1,
            "{input} places only its carrier chain"
        );
        let head = placement_members[0];
        assert_eq!(native_ids(&[head]), vec![int(&row["head_id"])]);
        let cargo = sim
            .entities()
            .get(head)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap();
        assert_eq!(
            native_ids(cargo.passengers()),
            values(&row["cargo_before"]),
            "{input}"
        );
        let team = *sim.team_script_vm().vm().teams.keys().next().unwrap();
        let team_members: Vec<_> = sim.team_script_vm().vm().teams[&team].members().collect();
        assert_eq!(
            native_ids(&team_members),
            values(&row["members_before"]),
            "{input}"
        );
        for stream in ["scenario", "main", "mapgen"] {
            let actual = match stream {
                "scenario" => sim.scenario_rng().native_state_hex(),
                "main" => sim.main_rng().native_state_hex(),
                _ => sim.mapgen_rng().native_state_hex(),
            };
            assert_eq!(
                actual,
                row["rng_after_creation"][stream].as_str().unwrap(),
                "{input}"
            );
        }
        match input["stage"].as_str().unwrap() {
            "members" => {}
            "null_placement" => {
                let owner = sim.interner().get("Americans").unwrap();
                let placed = sim.place_reinforcement_members(
                    &placement_members,
                    owner,
                    (0, 0),
                    false,
                    &rules,
                    Some(&overlay),
                    &mut FrameEffects::default(),
                );
                assert_eq!(i32::from(placed), int(&row["returned"]), "{input}");
            }
            "scalar_scope1" => {
                sim.with_object_placement_scope(|sim| {
                    assert!(sim.object_placement_scope_active());
                    assert!(sim.discard_constructed_limbo(
                        head,
                        &rules,
                        &mut FrameEffects::default()
                    ));
                });
                // Native row supplies the retained1 prior. The Rust caller's
                // existing RAII scope restores its own prior after the call.
            }
            stage => panic!("unknown original Full control {stage}"),
        }
        assert!(
            !sim.object_placement_scope_active(),
            "{input}: no leaked caller scope"
        );
        assert_eq!(
            created
                .iter()
                .map(|(id, _)| sim.entities().contains(*id))
                .collect::<Vec<_>>(),
            row["created_present"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_bool().unwrap())
                .collect::<Vec<_>>(),
            "{input} scalar ownership"
        );
        let remaining: Vec<_> = sim
            .team_script_vm()
            .vm()
            .teams
            .get(&team)
            .map(|state| state.members().collect())
            .unwrap_or_default();
        assert_eq!(
            native_ids(&remaining),
            values(&row["members_after"]),
            "{input}"
        );
        assert_eq!(
            native_identity_cursor(sim.native_unique_ids()),
            Some(int(&row["id_after"]) as u32),
            "{input}"
        );
        for stream in ["scenario", "main", "mapgen"] {
            let actual = match stream {
                "scenario" => sim.scenario_rng().native_state_hex(),
                "main" => sim.main_rng().native_state_hex(),
                _ => sim.mapgen_rng().native_state_hex(),
            };
            assert_eq!(
                actual,
                row["rng_after"][stream].as_str().unwrap(),
                "{input}"
            );
        }
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn action7_real_members_match_original_identity_rng_placement_and_cleanup() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    for row in rows("reinforcement", 10) {
        let input = &row["input"];
        let mut sim = reinforcement_world(&rules, &terrain_rules, input);
        crate::sim::team_script_vm::attach(&mut sim);
        *sim.native_unique_ids_mut_for_test() = Some(NativeUniqueIdCursor::test_at_current_value(
            int(&row["id_before"]) as u32,
        ));
        *sim.scenario_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
        *sim.main_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
        *sim.mapgen_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["mapgen"].as_str().unwrap());
        let team_type = sim.interner().get("TT").unwrap();
        let (spawned, review) = sim.spawn_team_reinforcements(
            team_type,
            -1,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default(),
        );
        assert_eq!(spawned, int(&row["returned"]) != 0, "{input}");
        let expected_review = (int(&row["recent_counter"]) != 0).then(|| {
            (
                int(&row["recent_cell"][0]) as i16,
                int(&row["recent_cell"][1]) as i16,
            )
        });
        assert_eq!(review, expected_review, "{input}");
        let team = sim.team_script_vm().vm().teams.values().next().unwrap();
        let expected = row["members"].as_array().unwrap();
        assert_eq!(team.members.len(), expected.len(), "{input}");
        for (member, native) in team.members.iter().zip(expected) {
            let (entity, status) = sim.entities().get_with_status(member.id).unwrap();
            assert_eq!(
                entity.native_unique_id(),
                int(&native["native_id"]),
                "{input}"
            );
            assert_eq!(
                sim.interner().resolve(entity.type_ref()),
                native["type"].as_str().unwrap(),
                "{input}"
            );
            assert_eq!(
                status.in_limbo(),
                int(&native["limbo"]) != 0,
                "{input}"
            );
            assert_eq!(
                status.is_object_alive(),
                int(&native["alive"]) != 0,
                "{input}"
            );
            assert_eq!(member.initiated, int(&native["initiated"]) != 0, "{input}");
            let coord = position_world_coord(&entity.position);
            assert_eq!(
                [coord.x, coord.y, coord.z],
                [
                    int(&native["xyz"][0]),
                    int(&native["xyz"][1]),
                    int(&native["xyz"][2])
                ],
                "{input}"
            );
            assert_eq!(
                entity
                    .veterancy
                    .raw()
                    .bits()
                    .to_le_bytes()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
                native["veterancy"].as_str().unwrap(),
                "{input}"
            );
            let entity_mission = sim.entities().mission(entity.stable_id()).unwrap();
            assert_eq!(
                entity_mission.current().raw(),
                int(&native["mission"]),
                "{input}"
            );
            assert_eq!(
                entity_mission.queued().raw(),
                int(&native["queued"]),
                "{input}"
            );
            let constructed = row["constructed"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["native_id"] == native["native_id"])
                .unwrap();
            assert_eq!(
                format!(
                    "{:02x}{:02x}",
                    entity.techno_ctor_random_word() as u8,
                    (entity.techno_ctor_random_word() >> 8) as u8
                ),
                constructed["phase"].as_str().unwrap(),
                "{input}"
            );
        }
        assert_eq!(
            sim.entities().len(),
            expected.len(),
            "{input}: no fake or retained rejected members"
        );
        assert_eq!(
            native_identity_cursor(sim.native_unique_ids()),
            Some(int(&row["id_after"]) as u32),
            "{input}"
        );
        assert_eq!(
            sim.scenario_rng().native_state_hex(),
            row["rng_after"]["scenario"].as_str().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.main_rng().native_state_hex(),
            row["rng_after"]["main"].as_str().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.mapgen_rng().native_state_hex(),
            row["rng_after"]["mapgen"].as_str().unwrap(),
            "{input}"
        );
    }
}

#[test]
fn shared_leader_matches_original_script3_signed_ratings_and_live_joined_gates() {
    for row in rows("script_move", 10) {
        let input = &row["input"];
        assert_eq!(row["caller"], "0x006E9140");
        assert_eq!(row["dispatch"]["advance"], false);
        assert_eq!(row["dispatch"]["cursor"], 0);
        assert_eq!(
            row["dispatch"]["first"],
            input["first"].as_bool().unwrap_or(true)
        );
        assert_eq!(
            row["rng_before"], row["rng_after"],
            "{input}: original full TeamAI, Script3 and CoordinateMove RNG"
        );
        if input["first"].as_bool() == Some(false) {
            assert!(row["leader"].is_null());
            assert_eq!(row["calls"], serde_json::json!(["0x6ebad0"]));
            continue;
        }
        let prior = row["prior_members"].as_array().unwrap();
        let rules=RuleSet::from_ini(&IniFile::from_str(&format!(
            "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n[E1]\nStrength=100\nLeadershipRating={}\n[MTNK]\nStrength=100\nLeadershipRating={}\n",
            int(&prior[0]["rating"]),int(&prior[1]["rating"]),
        ))).unwrap();
        let mut sim = Simulation::new();
        crate::sim::team_script_vm::attach(&mut sim);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner_mut_for_test().intern("OWNER");
        let script = sim.interner_mut_for_test().intern("SCRIPT");
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::Scenario,
                actions: vec![TeamScriptAction {
                    action_id: 3,
                    argument: 4,
                }],
            });
        // This replay boundary is the declared prior member list used by
        // original6EC7D0; it does not manufacture a campaign reinforcement.
        let members: Vec<_> = prior
            .iter()
            .map(|state| {
                let id = sim
                    .construct_object_limbo_at_height(
                        state["type"].as_str().unwrap(),
                        "OWNER",
                        64,
                        64,
                        0,
                        0,
                        &rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
                let (entity, status) = sim
                    .entities_mut_for_test()
                    .get_mut_with_status_for_test(id)
                    .unwrap();
                entity.set_native_unique_id_for_test(int(&state["native_id"]));
                status
                    .lifecycle_mut_for_test()
                    .set_object_alive_for_test(int(&state["alive"]) != 0);
                status
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(int(&state["limbo"]) != 0);
                sim.entities_mut_for_test()
                    .health_mut_for_test(id)
                    .unwrap()
                    .set_for_test(int(&state["health"]));
                id
            })
            .collect();
        let team = sim
            .team_script_vm_mut()
            .vm_mut()
            .create_team(owner, script, members.clone(), 0);
        for (member, state) in sim
            .team_script_vm_mut()
            .vm_mut()
            .teams
            .get_mut(&team)
            .unwrap()
            .members
            .iter_mut()
            .zip(prior)
        {
            member.initiated = int(&state["initiated"]) != 0;
        }
        let leader = if input["depth"].as_i64().unwrap_or(0) != 0 {
            sim.with_object_placement_scope(|sim| {
                team_leader(
                    sim.object_placement_scope_depth(),
                    sim.entities(),
                    sim.interner(),
                    sim.team_script_vm().vm(),
                    team,
                    &rules,
                )
            })
        } else {
            team_leader(
                sim.object_placement_scope_depth(),
                sim.entities(),
                sim.interner(),
                sim.team_script_vm().vm(),
                team,
                &rules,
            )
        }
        .unwrap();
        assert_eq!(
            sim.entities().get(leader).unwrap().native_unique_id(),
            int(&row["leader"]),
            "{input}"
        );
    }
}

#[test]
fn script3_real_members_match_original_outside_move_and_rng_continuation() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let row = rows("script_move", 10)
        .into_iter()
        .find(|row| row["input"]["name"] == "script3_outside")
        .unwrap();
    let spawn = serde_json::json!({"entries":[["MTNK",1],["E1",1]],"origin":[87,50]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &spawn);
    let first_id = row["prior_members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| int(&member["native_id"]))
        .min()
        .unwrap();
    *sim.native_unique_ids_mut_for_test() = Some(NativeUniqueIdCursor::test_at_current_value(
        first_id.wrapping_sub(1) as u32,
    ));
    let team_type = sim.interner().get("TT").unwrap();
    assert!(
        sim.spawn_team_reinforcements(
            team_type,
            -1,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default()
        )
        .0
    );
    let team = *sim.team_script_vm().vm().teams.keys().next().unwrap();
    for (member, prior) in sim.team_script_vm().vm().teams[&team]
        .members
        .iter()
        .zip(row["prior_members"].as_array().unwrap())
    {
        let entity = sim.entities().get(member.id).unwrap();
        assert_eq!(entity.native_unique_id(), int(&prior["native_id"]));
        assert_eq!(
            sim.object_type(entity.type_ref(), &rules)
                .unwrap()
                .leadership_rating,
            int(&prior["rating"])
        );
    }
    // Original6E9140 enters with the genuine action7 constructor flags and
    // Script cursor, then recalc/form/advance-clear admit Script3. Replay the
    // same shared production TeamAI owner, rather than supplying first=true
    // to a handler whose constructor advance flag is still set.
    assert_eq!(row["constructor_entry"], true);
    assert!(row["preparation"].is_null());
    let native_prior = &row["caller_prior"];
    let prior = &sim.team_script_vm().vm().teams[&team];
    assert_eq!(prior.formed, native_prior["formed"].as_bool().unwrap());
    assert_eq!(prior.altered, native_prior["altered"].as_bool().unwrap());
    assert_eq!(
        prior.advance_pending,
        native_prior["advance"].as_bool().unwrap()
    );
    assert_eq!(prior.cursor, int(&native_prior["cursor"]));
    waypoint(&mut sim, 4, (127, 127));
    *sim.scenario_rng_mut_for_test() =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
    *sim.main_rng_mut_for_test() =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
    *sim.mapgen_rng_mut_for_test() =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["mapgen"].as_str().unwrap());
    sim.run_team_ai_pass(&rules, Some(&overlay), &mut FrameEffects::default());
    assert_eq!(
        sim.team_script_vm().vm().teams[&team].formed,
        row["dispatch"]["formed"].as_bool().unwrap()
    );
    assert_eq!(
        sim.team_script_vm().vm().teams[&team].altered,
        row["dispatch"]["altered"].as_bool().unwrap()
    );
    assert_eq!(
        sim.team_script_vm().vm().teams[&team].cursor,
        int(&row["dispatch"]["cursor"])
    );
    assert_eq!(
        sim.team_script_vm().vm().teams[&team].mission_target,
        Some(TeamTarget::Cell {
            x: int(&row["mission_target"][0]) as i16,
            y: int(&row["mission_target"][1]) as i16,
        })
    );
    assert_eq!(
        sim.team_script_vm().vm().teams[&team].advance_pending,
        row["advance"].as_bool().unwrap()
    );
    for (member, native) in sim.team_script_vm().vm().teams[&team]
        .members
        .iter()
        .zip(row["members_after"].as_array().unwrap())
    {
        let (entity, entity_hot) = sim.entities().get_with_hot(member.id).unwrap();
        assert_eq!(entity.native_unique_id(), int(&native["native_id"]));
        assert_eq!(entity_hot.mission().current().raw(), int(&native["mission"]));
        assert_eq!(entity_hot.mission().queued().raw(), int(&native["queued"]));
        assert_eq!(
            entity.navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::Cell {
                rx: int(&native["nav_cell"][0]) as u16,
                ry: int(&native["nav_cell"][1]) as u16,
            })
        );
    }
    assert_eq!(
        sim.scenario_rng().native_state_hex(),
        row["rng_after"]["scenario"].as_str().unwrap()
    );
    assert_eq!(
        sim.main_rng().native_state_hex(),
        row["rng_after"]["main"].as_str().unwrap()
    );
    assert_eq!(
        sim.mapgen_rng().native_state_hex(),
        row["rng_after"]["mapgen"].as_str().unwrap()
    );
}

#[test]
fn action4_recruits_real_released_members_then_script50_and_cleanup_share_owners() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let native_flash = rows("elite_flash", 21)
        .into_iter()
        .find(|row| {
            row["input"]["argument"] == 100
                && row["input"]["first"] == true
                && row["input"]["count"] == 3
        })
        .unwrap();
    let input = serde_json::json!({"entries":[["MTNK",2]],"origin":[87,50],
        "max":0,"script":format!("50,{}",int(&native_flash["input"]["argument"]))});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let team_type = sim.interner().get("TT").unwrap();
    assert!(
        sim.spawn_team_reinforcements(
            team_type,
            -1,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default()
        )
        .0
    );
    let reinforcement = *sim.team_script_vm().vm().teams.keys().next().unwrap();
    let mut original_members: Vec<_> = sim.team_script_vm().vm().teams[&reinforcement]
        .members()
        .collect();
    original_members.sort_unstable();
    sim.destroy_team(reinforcement, &rules);
    sim.apply_call_follow_ups_for_test(&rules);
    let rng_before = [
        sim.scenario_rng().native_state_hex(),
        sim.main_rng().native_state_hex(),
        sim.mapgen_rng().native_state_hex(),
    ];
    assert!(
        sim.create_team(team_type, None, &rules).is_none(),
        "Max=0 rejects ordinary CreateTeam"
    );
    let team = sim
        .trigger_create_team(team_type, &rules)
        .expect("original Trigger4 creation scope bypasses Max=0");
    assert!(
        !sim.object_placement_scope_active(),
        "Trigger4 balances its shared scope"
    );
    // This is a production integration regression. Constructor/Max,
    // recruitment and Script50 goldens each have their own native corpora;
    // it does not claim an original execution of this artificial whole chain.
    for _ in 0..8 {
        sim.run_team_ai_pass(&rules, Some(&overlay), &mut FrameEffects::default());
        if sim
            .team_script_vm()
            .vm()
            .teams
            .get(&team)
            .is_some_and(|team| team.cursor == 0 && team.advance_pending)
        {
            break;
        }
    }
    let state = sim
        .team_script_vm()
        .vm()
        .teams
        .get(&team)
        .expect("the flash action ran before the script end");
    assert!(state.formed && state.cursor == 0 && state.advance_pending);
    let mut recruited: Vec<_> = state.members().collect();
    recruited.sort_unstable();
    assert_eq!(
        recruited, original_members,
        "action4 must recruit existing live objects"
    );
    assert_eq!(
        sim.entities().len(),
        original_members.len(),
        "action4 has no manufactured members"
    );
    for &id in &original_members {
        assert_eq!(
            sim.entities().flashing(id).unwrap().frames(),
            int(&native_flash["stored"][0])
        );
    }
    sim.run_team_ai_pass(&rules, Some(&overlay), &mut FrameEffects::default());
    assert!(
        sim.team_script_vm().vm().team(team).is_none(),
        "the ordinary script-end destructor removes the Team"
    );
    for id in original_members {
        assert_eq!(sim.team_script_vm().vm().team_for_member(id), None);
        assert!(sim.entities().is_object_alive(id));
    }
    assert_eq!(
        [
            sim.scenario_rng().native_state_hex(),
            sim.main_rng().native_state_hex(),
            sim.mapgen_rng().native_state_hex()
        ],
        rng_before
    );
}

#[test]
fn action_42_keeps_the_reinforcement_in_its_script_team() {
    use crate::sim::projectile::ProjectileCoord;
    use crate::sim::trigger_runtime::StockActionCall;

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n[VehicleTypes]\n0=SCOUT\n\
         [SCOUT]\nStrength=100\nArmor=none\nSpeed=5\nPrimary=PULSE\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [Weapons]\n0=PULSE\n[PULSE]\nDamage=0\nRange=5\nWarhead=EMPWH\n\
         [EMPWH]\nCellSpread=3\nEMP.Duration=10\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let input = serde_json::json!({"entries": [["SCOUT", 1]], "origin": [40, 20]});
    let mut sim = reinforcement_world(&rules, &TerrainRules::from_ini(&ini), &input);
    let team_type = sim.interner().get("TT").unwrap();
    let mut effects = FrameEffects::default();
    let (spawned, _) = sim.spawn_team_reinforcements(team_type, 4, &rules, None, &mut effects);
    assert!(spawned);
    let member = sim
        .entities()
        .values()
        .find(|e| sim.interner().resolve(e.type_ref()) == "SCOUT")
        .expect("placed scout")
        .stable_id();
    let team = sim
        .team_script_vm()
        .team_of(member)
        .expect("original script team");
    let index = (0..i32::try_from(rules.weapon_array_len()).unwrap())
        .find(|&i| rules.weapon_by_array_index(i).is_some_and(|w| w.id == "PULSE"))
        .unwrap();
    assert!(sim.run_stock_action(
        StockActionCall {
            kind: 42,
            value: Some(index),
            waypoint: Some(4),
            ..Default::default()
        },
        &rules,
        None,
        &mut effects,
    ));
    sim.apply_call_follow_ups(&rules, &mut effects);
    assert_eq!(sim.team_script_vm().team_of(member), Some(team));

    // A real EMP on the same member must still release it from the team.
    let pos = position_world_coord(&sim.entities().get(member).unwrap().position);
    sim.detonate_warhead_at(
        &rules,
        None,
        ProjectileCoord::new(pos.x, pos.y, pos.z),
        0,
        rules.warhead("EMPWH").unwrap(),
        None,
        &mut effects,
    );
    assert_eq!(sim.entities().get(member).unwrap().emp_remaining(), 10);
    assert_eq!(sim.team_script_vm().team_of(member), None);
}

/// #4974: action 107 placed a Team whose only member is a Unit with a Jumpjet
/// locomotor and no `Speed=` (its type speed stays 0). The specific Foot
/// constructor still creates the instance (`0x007354CE..0x00735566`), so
/// 65EC30 can begin its Teleport piggyback and Move_To instead of panicking.
#[test]
fn chrono_reinforcement_places_a_zero_speed_jumpjet_unit() {
    use crate::rules::locomotor_type::LocomotorKind;

    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n[VehicleTypes]\n0=YANH\n\
         [YANH]\nStrength=100\nImage=MTNK\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["YANH", 1]], "origin": [40, 20]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let team_type = sim.interner().get("TT").unwrap();
    let (placed, _) = sim.spawn_chrono_team_reinforcements(
        team_type,
        4,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    assert!(placed, "65EC30 places the zero-speed Jumpjet Unit");
    let member = sim
        .entities()
        .values()
        .find(|entity| sim.interner().resolve(entity.type_ref()) == "YANH")
        .map(|entity| entity.stable_id())
        .expect("the placed member");
    let (speed, kind) = {
        let entity = sim.entities().get(member).unwrap();
        (
            sim.object_type(entity.type_ref(), &rules).unwrap().speed,
            entity
                .locomotor
                .as_ref()
                .map(|locomotor| locomotor.effective_kind()),
        )
    };
    assert_eq!(speed, 0);
    assert_eq!(
        kind,
        Some(LocomotorKind::Jumpjet),
        "the Foot keeps its constructed Jumpjet under the Teleport piggyback"
    );
}

/// Tiberian Sun `Do_Reinforcements`' dropship branch through 65D8E0: a lone
/// dropship class carries its House's next loadout, and an empty next
/// loadout refuses the reinforcement.
#[test]
fn a_lone_dropship_team_carries_its_house_loadout_once() {
    use crate::sim::dropship_loadout::LoadoutType;
    let patch = IniFile::from_str(
        "[AircraftTypes]\n90=TDROP\n[TDROP]\nImage=BEAG\nStrength=200\nSpeed=12\n\
         Passengers=5\nIsDropship=yes\nOwner=Americans\n[Basic]\nDropshipLoadout.Money=5000\n",
    );
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let rules = battle.rules;
    let terrain_rules = TerrainRules::from_ini(&battle.processed_rules);
    let input = serde_json::json!({"entries":[["TDROP",1]],"origin":[87,50],"script":"3,4"});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let house = sim.interner().get("Americans").unwrap();
    sim.read_map_dropship_loadouts(
        &crate::map::basic::parse_basic_section(&IniFile::from_str(
            "[Basic]\nStartingDropships=1\nDropshipLoadout.Money=5000\n",
        )),
        &rules,
    );
    let picks = [
        LoadoutType {
            category: crate::rules::object_type::ObjectCategory::Infantry,
            id: "E1".into(),
        },
        LoadoutType {
            category: crate::rules::object_type::ObjectCategory::Vehicle,
            id: "MTNK".into(),
        },
    ];
    assert_eq!(sim.commit_dropship_loadout(house, &picks, &rules), 2);
    let team_type = sim.interner().get("TT").unwrap();
    let spawn = |sim: &mut Simulation| {
        sim.spawn_team_reinforcements(team_type, -1, &rules, None, &mut FrameEffects::default())
            .0
    };
    assert!(spawn(&mut sim));
    let dropship = sim
        .entities()
        .values()
        .find(|entity| sim.interner().resolve(entity.type_ref()) == "TDROP")
        .expect("the dropship");
    assert_eq!(dropship.passenger_role().passenger_count(), 2);
    let teams = sim.team_script_vm().vm().teams.len();
    assert!(!spawn(&mut sim), "the second dropship is empty");
    assert_eq!(sim.team_script_vm().vm().teams.len(), teams);
}

/// Phobos PR 2270 action 901: a chosen dropship's cargo, kept for another
/// call only with `PersistentCargo`.
#[test]
fn phobos_action_901_brings_a_chosen_dropship_and_clears_it_unless_persistent() {
    use crate::sim::dropship_loadout::LoadoutType;
    let patch = IniFile::from_str(
        "[AircraftTypes]\n90=TDROP\n[TDROP]\nImage=BEAG\nStrength=200\nSpeed=12\n\
         Passengers=5\nIsDropship=yes\nOwner=Americans\n\
         [Basic]\nDropshipLoadout.StartingDropships=2\nDropshipLoadout.Money=5000\n",
    );
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let rules = battle.rules;
    assert!(rules.phobos());
    let terrain_rules = TerrainRules::from_ini(&battle.processed_rules);
    let input = serde_json::json!({"entries":[["TDROP",1]],"origin":[87,50],"script":"3,4"});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let house = sim.interner().get("Americans").unwrap();
    sim.read_map_dropship_loadouts(&Default::default(), &rules);
    let gi = LoadoutType {
        category: crate::rules::object_type::ObjectCategory::Infantry,
        id: "E1".into(),
    };
    let picks = vec![gi; 7];
    assert_eq!(sim.commit_dropship_loadout(house, &picks, &rules), 7);
    let team_type = sim.interner().get("TT").unwrap();
    let fire = |sim: &mut Simulation, ship: i32, persistent: bool| {
        sim.spawn_dropship_loadout_transport(
            team_type,
            ship,
            persistent,
            None,
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        sim.team_script_vm().vm().teams.len()
    };
    assert_eq!(
        fire(&mut sim, 1, true),
        1,
        "dropship 2 carries picks 6 and 7"
    );
    assert_eq!(fire(&mut sim, 1, false), 2, "persistent cargo comes again");
    assert_eq!(fire(&mut sim, 1, false), 2, "then it is gone");
    assert_eq!(fire(&mut sim, 5, false), 2, "no such dropship");
    // `OverwriteOwner` naming no House brings nothing and keeps the cargo.
    let overwrite = |sim: &mut Simulation, owner: i32| {
        sim.spawn_dropship_loadout_transport(
            team_type,
            0,
            false,
            Some(owner),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        sim.team_script_vm().vm().teams.len()
    };
    assert_eq!(overwrite(&mut sim, 9999), 2);
    assert_eq!(sim.session().dropship_loadouts().loadout(house, 0).len(), 5);
    // Country index 0 resolves a House: the team arrives with the cargo.
    let american = rules.country_index("Americans").unwrap().0 as i32;
    assert_eq!(overwrite(&mut sim, american), 3);
}

/// VERA `DropshipDelivery=Chrono`: the loadout's units warp in around the
/// cell as their player's own, in no Team.
#[test]
fn a_dropship_loadout_warps_in_outside_any_team() {
    use crate::rules::object_type::ObjectCategory;
    use crate::sim::dropship_loadout::LoadoutType;

    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n\
         [E1]\nStrength=125\nSpeed=4\n[MTNK]\nStrength=300\nSpeed=7\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["MTNK", 1]], "origin": [40, 20]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let house = sim.interner().get("Americans").unwrap();
    let unit = |category, id: &str| LoadoutType {
        category,
        id: id.to_owned(),
    };
    let units = [
        unit(ObjectCategory::Infantry, "E1"),
        unit(ObjectCategory::Vehicle, "MTNK"),
        unit(ObjectCategory::Vehicle, "MTNK"),
    ];
    let mut effects = FrameEffects::default();
    assert!(sim.warp_in_loadout(house, &units, (40, 20), &rules, None, &mut effects));
    let arrived: Vec<_> = sim
        .entities()
        .values_with_status()
        .map(|(entity, status)| {
            assert_eq!(entity.owner(), house);
            assert!(!status.in_limbo());
            sim.interner().resolve(entity.type_ref()).to_owned()
        })
        .collect();
    assert_eq!(arrived, ["E1", "MTNK", "MTNK"]);
    assert_eq!(sim.team_script_vm().vm().teams.len(), 0);
    assert!(!sim.warp_in_loadout(house, &[], (40, 20), &rules, None, &mut effects));
}

/// The way a loadout reaches a lone dropship team, without Phobos and
/// without the retail files: by default the team takes it; with VERA
/// `DropshipDelivery=Trigger` only action 901 brings it, online too, and in
/// every other mode no dropship flies in empty.
#[test]
fn a_dropship_team_or_action_901_brings_the_loadout_as_the_delivery_key_says() {
    use crate::sim::dropship_loadout::LoadoutType;

    // The passengers aboard each dropship, after a plain dropship team and
    // after action 901.
    let play = |delivery: &str| {
        let ini = IniFile::from_str(&format!(
            "[Countries]\n0=Americans\n[InfantryTypes]\n0=E1\n[AircraftTypes]\n0=TDROP\n\
             [E1]\nStrength=125\nSpeed=4\nOwner=Americans\n\
             [TDROP]\nStrength=200\nSpeed=12\nPassengers=5\nIsDropship=yes\n\
             Owner=Americans\nLocomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
             [General]\nDropshipDelivery={delivery}\n",
        ));
        let rules = RuleSet::from_ini(&ini).unwrap();
        assert!(!rules.phobos());
        let terrain_rules = TerrainRules::from_ini(&ini);
        let input = serde_json::json!({"entries":[["TDROP",1]],"origin":[40,20],"script":"3,4"});
        let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        assert!(sim.session().execution_topology().is_lockstep());
        let house = sim.interner().get("Americans").unwrap();
        sim.read_map_dropship_loadouts(
            &crate::map::basic::parse_basic_section(&IniFile::from_str(
                "[Basic]\nStartingDropships=1\nAllowableUnits=E1\n",
            )),
            &rules,
        );
        let gi = LoadoutType {
            category: crate::rules::object_type::ObjectCategory::Infantry,
            id: "E1".into(),
        };
        assert_eq!(sim.commit_dropship_loadout(house, &[gi], &rules), 1);
        let team_type = sim.interner().get("TT").unwrap();
        let aboard = |sim: &Simulation| -> Vec<_> {
            sim.entities()
                .values()
                .filter(|entity| sim.interner().resolve(entity.type_ref()) == "TDROP")
                .map(|entity| entity.passenger_role().passenger_count())
                .collect()
        };
        let mut effects = FrameEffects::default();
        sim.spawn_team_reinforcements(team_type, -1, &rules, None, &mut effects);
        let by_team = aboard(&sim);
        sim.spawn_dropship_loadout_transport(team_type, 0, false, None, &rules, None, &mut effects);
        (by_team, aboard(&sim))
    };
    assert_eq!(play("Default"), (vec![1], vec![1]));
    assert_eq!(play("Trigger"), (vec![], vec![1]));
    assert_eq!(play("Paradrop"), (vec![], vec![]));
    assert_eq!(play("Chrono"), (vec![], vec![]));
}

/// A loadout's whole way on a map without a dropship: the choosing runs out,
/// the engine's own dropship ([`crate::map::default_dropship`]) lands the
/// first units at the player's start and, 600 frames later and after a save,
/// the next ones. The player, who has nothing else, stays in the match.
#[test]
fn the_engines_dropships_land_a_loadout_one_after_the_other() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::snapshot::GameSnapshot;

    let map = IniFile::from_str(
        "[Countries]\n0=Americans\n[InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nSpeed=4\nTechLevel=1\nOwner=Americans\n\
         [Basic]\nStartingDropships=2\nAllowableUnits=E1\n[Waypoints]\n0=50060\n\
         [General]\nDropshipCountdown=1\nDropshipStartCountdown=0\n\
         [Road]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\nBuildable=yes\n",
    );
    let ini = crate::map::default_dropship::added_to(&map, []).expect("the dropship");
    let rules = RuleSet::from_ini(&ini).unwrap();
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["E1", 1]], "origin": [60, 50]});
    // A computer player's dropship team in the AI file is not the map's own.
    let ai_file = IniFile::from_str(
        "[TaskForces]\n0=AIF\n[AIF]\n0=1,VERADROP\n[ScriptTypes]\n0=AIS\n[AIS]\n0=5,0\n\
         [TeamTypes]\n0=AIT\n[AIT]\nHouse=Americans\nTaskForce=AIF\nScript=AIS\n",
    );
    let policy = RulePolicy::stock_multiplayer();
    let mut own_team = reinforcement_world(&rules, &terrain_rules, &input);
    let teams = TeamAiIniRegistry::from_sources(&IniFile::empty(), &ai_file, policy);
    own_team.install_team_ai_registry(&teams, &rules);
    assert!(!own_team.uses_default_dropship(&rules));
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let teams = TeamAiIniRegistry::from_sources(&ai_file, &ini, policy);
    sim.install_team_ai_registry(&teams, &rules);
    let house = sim.interner().get("Americans").unwrap();
    let session = sim.session_mut_for_test();
    session.install_waypoints(&HashMap::from([(
        0,
        Waypoint {
            index: 0,
            rx: 60,
            ry: 50,
        },
    )]));
    session.start_slot_houses_mut_for_test().insert(0, house);
    session.game_options_mut_for_test().short_game = false;
    sim.read_map_dropship_loadouts(&crate::map::basic::parse_basic_section(&ini), &rules);
    assert!(sim.uses_default_dropship(&rules));
    // An enemy with nothing has lost, and the match ends at once.
    let enemy = sim.interner().get("ENEMY").unwrap();
    sim.houses_mut_for_test()
        .get_mut(&enemy)
        .unwrap()
        .tracking_mut_for_test()
        .set_buildings_for_test(1);
    let run_until = |sim: &mut Simulation, end: u64| {
        while sim.session().tick() < end {
            let tick = sim.session().tick();
            sim.advance_tick(&[], Some(&rules), None, None, 67);
            assert_eq!(sim.session().tick(), tick + 1, "the match goes on");
        }
    };

    let aboard = |sim: &Simulation| -> Vec<_> {
        sim.entities()
            .values()
            .filter(|entity| sim.interner().resolve(entity.type_ref()) == "VERADROP")
            .map(|entity| entity.passenger_role().passenger_count())
            .collect()
    };
    let landed = |sim: &Simulation| {
        sim.entities()
            .values_with_status()
            .filter(|(entity, status)| {
                sim.interner().resolve(entity.type_ref()) == "E1"
                    && !status.in_limbo()
                    && entity.position.rx().abs_diff(60) < 8
                    && entity.position.ry().abs_diff(50) < 8
            })
            .count()
    };

    // One GI in each dropship, never confirmed: the countdown accepts them.
    let picks = vec![0, 255, 255, 255, 255, 0];
    let draft = CommandEnvelope::new(house, 1, Command::DropshipDraft {
            picks,
            base: Vec::new(),
        });
    sim.advance_tick(&[draft], Some(&rules), None, None, 67);
    while sim.dropship_phase_active() {
        assert!(sim.session().tick() < 400, "the countdown ends");
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    let start = sim.session().tick();
    assert_eq!(
        start,
        u64::from(sim.session().dropship_loadouts().phase_length())
    );
    // `reinforcement_world` starts at frame 1.
    assert_eq!(sim.session().battle_frame(), 1);
    assert!(aboard(&sim).is_empty());
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(aboard(&sim), [1]);
    assert_eq!(sim.session().battle_frame(), 2);
    run_until(&mut sim, start + 600);
    assert_eq!(landed(&sim), 1);

    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(128, 128));
    let terrain = sim.resolved_terrain().unwrap().clone();
    let speeds = sim.terrain_speed_config().clone();
    let saved = GameSnapshot::save(&sim, 0, 0, "dropships", 0);
    let mut sim = GameSnapshot::load(&saved).unwrap().sim;
    crate::sim::team_script_vm::attach(&mut sim);
    sim.restore_after_snapshot_load().unwrap();
    sim.rebuild_caches_after_load(terrain, speeds, &rules);
    sim.restore_map_authority_after_snapshot_load(&rules, &OverlayTypeRegistry::empty(), None)
        .unwrap();
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(aboard(&sim).iter().sum::<u32>(), 1, "the next dropship");
    run_until(&mut sim, start + 1200);
    assert_eq!(landed(&sim), 2);
    assert!(!sim.houses().get(&house).unwrap().is_defeated());
}

/// One player's loadout of three units, their type list and keys `unit`, and two
/// GIs among them, brought by dropship `ship` to the start at (60, 50), `keys`
/// added to the map's `[General]`. All five must be on the map once it is empty. `ground` closes cells to land units,
/// a `YARD` of 4x4 cells goes up at each (frame, x, y) of `buildings`, and
/// `call` is the map's own team to send. Answers where it unloaded, and the
/// battle frames when it was empty and when it had left.
fn fly_loadout(
    (list, unit): (&str, &str),
    keys: &str,
    ship: &str,
    call: Option<&str>,
    ground: impl Fn(u16, u16) -> bool,
    buildings: &[(u64, u16, u16)],
) -> ((u16, u16), u64, u64) {
    use crate::sim::command::{Command, CommandEnvelope};

    let types = match list {
        "InfantryTypes" => "[InfantryTypes]\n0=E1\n1=E2\n".to_owned(),
        _ => format!("[InfantryTypes]\n0=E2\n[{list}]\n0=E1\n"),
    };
    let map = IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n{types}[BuildingTypes]\n0=YARD\n\
         [E1]\nStrength=125\nTechLevel=1\nOwner=Americans\n{unit}\
         [E2]\nStrength=125\nSpeed=4\nTechLevel=1\nOwner=Americans\n\
         [YARD]\nStrength=1000\nArmor=wood\nOwner=Americans\nTechLevel=1\n\
         [Basic]\nStartingDropships=1\nAllowableUnits=E1,E2\n[Waypoints]\n0=50060\n\
         [Road]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\nBuildable=yes\n\
         [General]\nDropshipCountdown=1\nDropshipStartCountdown=0\n{keys}"
    ));
    let ini = crate::map::default_dropship::added_to(&map, []).expect("the dropship");
    let art = IniFile::from_str("[YARD]\nFoundation=4x4\n");
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let input = serde_json::json!({"entries": [["E1", 1]], "origin": [60, 50]});
    let mut sim = reinforcement_world(&rules, &TerrainRules::from_ini(&ini), &input);
    let mut terrain = sim.resolved_terrain().unwrap().clone();
    let closed: Vec<_> = (0..128_u16)
        .flat_map(|y| (0..128_u16).map(move |x| (x, y)))
        .filter(|&(x, y)| !ground(x, y))
        .collect();
    for (x, y) in closed {
        let cell = terrain.cell_mut_for_test(x, y).unwrap();
        cell.speed_costs = Default::default();
        cell.base_speed_costs = Default::default();
        cell.zone_type = crate::map::resolved_terrain::zone_class::IMPASSABLE;
    }
    let path = crate::sim::pathfinding::PathGrid::from_resolved_terrain(&terrain);
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.rebuild_zone_grid(&path);
    if !ground(60, 50) {
        assert_eq!(
            sim.zone_grid().unwrap().get_zone_id_native(
                sim.resolved_terrain().unwrap(),
                (60, 50),
                crate::rules::locomotor_type::MovementZone::Normal,
                false,
            ),
            Some(1)
        );
    }
    let policy = RulePolicy::stock_multiplayer();
    let teams = TeamAiIniRegistry::from_sources(&IniFile::empty(), &ini, policy);
    sim.install_team_ai_registry(&teams, &rules);
    let house = sim.interner().get("Americans").unwrap();
    let session = sim.session_mut_for_test();
    let waypoint = |index, rx, ry| (index, Waypoint { index, rx, ry });
    let waypoints = [waypoint(0, 60, 50), waypoint(9, 40, 40)];
    session.install_waypoints(&HashMap::from(waypoints));
    session.start_slot_houses_mut_for_test().insert(0, house);
    session.game_options_mut_for_test().short_game = false;
    sim.read_map_dropship_loadouts(&crate::map::basic::parse_basic_section(&ini), &rules);
    assert_eq!(sim.uses_default_dropship(&rules), call.is_none());
    // An enemy with nothing has lost, and the match ends at once.
    let enemy = sim.interner().get("ENEMY").unwrap();
    sim.houses_mut_for_test()
        .get_mut(&enemy)
        .unwrap()
        .tracking_mut_for_test()
        .set_buildings_for_test(1);
    let draft = Command::DropshipDraft {
        picks: vec![0, 1, 0, 1, 0],
        base: Vec::new(),
    };
    let draft = CommandEnvelope::new(house, 1, draft);
    sim.advance_tick(&[draft], Some(&rules), None, None, 67);
    while sim.dropship_phase_active() {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    if let Some(team) = call {
        let team = sim.interner().get(team).unwrap();
        let mut effects = FrameEffects::default();
        assert!(sim.spawn_team_reinforcements(team, -1, &rules, None, &mut effects).0);
    }
    let mut unloaded = None;
    for frame in 0..2000 {
        for &(_, x, y) in buildings.iter().filter(|building| building.0 == frame) {
            sim.spawn_object_at_height("YARD", "Americans", x, y, 0, 4, &rules)
                .expect("the yard stands");
        }
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        let aircraft = sim
            .entities()
            .values()
            .find(|entity| sim.interner().resolve(entity.type_ref()) == ship);
        let Some(aircraft) = aircraft else {
            let (cell, empty) = unloaded.expect("it comes, and unloads before it leaves");
            return (cell, empty, frame);
        };
        if frame == 0 && ship == "CARRY" {
            assert!(sim.team_script_vm().team_of(aircraft.stable_id()).is_some());
        }
        if unloaded.is_none() && aircraft.passenger_role().passenger_count() == 0 {
            let out = sim
                .entities()
                .values_with_status()
                .filter(|(entity, status)| {
                    matches!(sim.interner().resolve(entity.type_ref()), "E1" | "E2")
                        && !status.in_limbo()
                })
                .count();
            assert_eq!(out, 5, "{unit}");
            unloaded = Some(((aircraft.position.rx(), aircraft.position.ry()), frame));
        }
    }
    panic!("the dropship is still here, unloaded {unloaded:?}: {buildings:?}
{unit}");
}

/// The unit of a [`fly_loadout`]: a GI.
const GI: (&str, &str) = ("InfantryTypes", "Speed=4\n");
/// The frame a [`fly_loadout`] on open ground is empty by, and gone by, with
/// time to go around once.
const EMPTY_BY: u64 = 480;
const GONE_BY: u64 = 800;

/// The engine's own dropship once the player's MCV has deployed on the start,
/// before it arrives and as it comes in: it lands beside the yard without
/// circling, unloads and flies home. It never aims at the start itself.
#[test]
fn a_yard_on_the_start_neither_holds_up_nor_keeps_the_dropship() {
    let open = |_, _| true;
    let from_start = |(x, y): (u16, u16)| x.abs_diff(60).max(y.abs_diff(50));
    let mut cases = vec![vec![]];
    for frame in [1, 60, 100, 120] {
        // The yard an MCV on the start makes, then another base building
        // where the dropship is heading.
        cases.push(vec![(frame, 58, 48)]);
        cases.push(vec![(frame, 58, 48), (frame + 5, 58, 41)]);
    }
    for buildings in cases {
        let (cell, empty, gone) = fly_loadout(GI, "", "VERADROP", None, open, &buildings);
        assert!((4..14).contains(&from_start(cell)), "{buildings:?}: {cell:?}");
        assert!(empty < EMPTY_BY && gone < GONE_BY, "{buildings:?}: {empty} {gone}");
    }
}

/// On an island the yard nearly fills, no 3x3 cells are free: the dropship
/// takes a single cell beside the yard and stays with it.
#[test]
fn a_dropship_without_room_takes_one_free_cell_and_keeps_it() {
    let island = |x, y| (56..=63).contains(&x) && (46..=52).contains(&y);
    let yards = [(1, 58, 48)];
    let ((x, y), empty, gone) = fly_loadout(GI, "", "VERADROP", None, island, &yards);
    assert!(island(x, y), "({x}, {y})");
    assert!(empty < EMPTY_BY && gone < GONE_BY, "{empty} {gone}");
}

/// `DropshipCarriers` sends another aircraft than the team's own type, which
/// flies the team's script like it.
#[test]
fn a_carrier_of_another_type_brings_the_loadout() {
    let keys = "DropshipCarriers=CARRY\n[AircraftTypes]\n0=CARRY\n[CARRY]\nStrength=200\nSpeed=14\nPassengers=5\n\
                SizeLimit=20\nLandable=yes\nMovementZone=Fly\n\
                Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n";
    let ((x, y), empty, gone) = fly_loadout(GI, keys, "CARRY", None, |_, _| true, &[(1, 58, 48)]);
    assert!((4..14).contains(&x.abs_diff(60).max(y.abs_diff(50))), "({x}, {y})");
    assert!(empty < EMPTY_BY && gone < GONE_BY, "{empty} {gone}");
}

/// Passengers that do not walk out, a Rocketeer that lifts off, a Jumpjet that
/// lands, a Chrono Legionnaire that warps and a Robot Tank that hovers, neither
/// hold up the GIs behind them nor keep the dropship.
#[test]
fn passengers_that_fly_or_warp_out_do_not_keep_the_dropship() {
    let rocketeer = "Speed=9\nJumpJet=yes\nBalloonHover=yes\nHoverAttack=yes\nMovementZone=Fly\n\
                     SpeedType=Hover\nJumpjetSpeed=30\nJumpjetHeight=500\nJumpjetClimb=20\n\
                     Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n";
    let landing = rocketeer.replace("BalloonHover=yes\n", "");
    let legionnaire =
        "Speed=4\nTeleporter=yes\nLocomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n";
    let robot_tank = "Speed=8\nSpeedType=Hover\nMovementZone=AmphibiousDestroyer\n\
                      Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n";
    for unit in [
        ("InfantryTypes", rocketeer),
        ("InfantryTypes", landing.as_str()),
        ("InfantryTypes", legionnaire),
        ("VehicleTypes", robot_tank),
    ] {
        let (_, empty, gone) = fly_loadout(unit, "", "VERADROP", None, |_, _| true, &[(1, 58, 48)]);
        assert!(empty < EMPTY_BY && gone < GONE_BY, "{unit:?}: {empty} {gone}");
    }
}

/// A map's own dropship lands on its waypoint while it can, beside a building
/// too, and near it once the cell is taken or no land unit could stand there.
#[test]
fn a_maps_own_dropship_keeps_its_waypoint_while_it_is_free() {
    let keys = "[AircraftTypes]\n0=TDROP\n[TDROP]\nStrength=200\nSpeed=14\nPassengers=5\n\
                IsDropship=yes\nSizeLimit=20\nLandable=yes\nMovementZone=Fly\n\
                Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
                [TaskForces]\n0=TF\n[TF]\n0=1,TDROP\n[ScriptTypes]\n0=TS\n[TS]\n0=3,0\n1=8,0\n\
                [TeamTypes]\n0=TT\n[TT]\nHouse=Americans\nTaskForce=TF\nScript=TS\nWaypoint=J\n\
                Max=5\nPriority=5\nTransportsReturnOnUnload=yes\n";
    let fly = |ground: &dyn Fn(u16, u16) -> bool, buildings: &[(u64, u16, u16)]| {
        let (cell, empty, gone) = fly_loadout(GI, keys, "TDROP", Some("TT"), ground, buildings);
        assert!(empty < EMPTY_BY && gone < GONE_BY, "{buildings:?}: {empty} {gone}");
        cell
    };
    let open = |_, _| true;
    assert_eq!(fly(&open, &[]), (60, 50));
    assert_eq!(fly(&open, &[(1, 61, 48)]), (60, 50), "beside a building");
    assert_ne!(fly(&open, &[(1, 58, 48)]), (60, 50), "under a building");
    let rock = |x, y| (x, y) != (60, 50);
    assert_ne!(fly(&rock, &[]), (60, 50), "on a rock");
}
