//! Team-script tests moved from `sim/world/unit_entry_tests.rs`.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::occupancy::CellListInsertion;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;
use crate::util::fixed_math::SimFixed;

/// The numeric results and repair projection, the playfield boundary
/// permissions and the actual blocker movement state.
#[test]
#[ignore = "slow; CI runs it"]
fn unit_entry_matches_original_results_boundaries_and_blocker_motion() {
    for (path, count) in [
        ("tools/spatial_oracle/unit_entry.json", 150),
        ("tools/spatial_oracle/unit_entry_boundary.json", 100),
        ("tools/spatial_oracle/unit_entry_motion.json", 56),
    ] {
        compare_rows(crate::test_fixture::text(path), count, true);
    }
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn unit_entry_matches_original_height_bridge_and_tube_traversal() {
    compare_rows(
        crate::test_fixture::text("tools/spatial_oracle/unit_entry_traversal.json"),
        328,
        false,
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn unit_entry_reads_fly_pitch_and_jumpjet_request_independently_of_phase() {
    compare_rows(
        crate::test_fixture::text("tools/spatial_oracle/unit_entry_air_motion.json"),
        288,
        true,
    );
}

fn compare_rows(json: &str, expected_count: usize, repair_projection: bool) {
    let rows: serde_json::Value = serde_json::from_str(json).unwrap();
    let mut mismatches = Vec::new();
    for row in rows.as_array().unwrap() {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap_or(false);
        let restriction = input["restricted_land"]
            .as_u64()
            .map(|land| {
                format!(
                    "MovementRestrictedTo={}\n",
                    crate::rules::terrain_rules::LandType::from_index(land as u8)
                        .unwrap()
                        .section_name()
                )
            })
            .unwrap_or_default();
        let mut extra = format!(
            "[VehicleTypes]\n0=MOVER\n1=BLOCKER\n[BuildingTypes]\n1=BUILDING\n[MOVER]\nSpeedType=Track\nCrusher={}\nOmniCrusher={}\nMovementZone={}\n{restriction}{}[BLOCKER]\nSpeedType=Track\n[BUILDING]\nFoundation=1x1\nGate={}\n[TESTGUN]\nDamage=10\nROF=20\nRange=5\nProjectile=TESTPROJECTILE\nWarhead=SA\n[TESTPROJECTILE]\nAG={}\n[SA]\nWall={}\n",
            flag("crusher"),
            flag("omni"),
            if flag("crusher_all") {
                "CrusherAll"
            } else {
                "Normal"
            },
            if flag("armed") {
                "Primary=TESTGUN\n"
            } else {
                ""
            },
            input["objects"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|node| node["gate"].as_bool().unwrap_or(false)),
            input["ag"].as_bool().unwrap_or(true),
            flag("wall_weapon"),
        );
        // The oracle installs each supplied blocker's concrete native class
        // and type vtable. Keep its shared fields in that same registry.
        let nodes = input["objects"].as_array().into_iter().flatten();
        if nodes.clone().any(|node| {
            node["motion"]["family"] == "walk"
                || (node["motion"]["family"] == "jumpjet" && node["infantry"] == true)
        }) {
            extra.push_str("[InfantryTypes]\n2=BLOCKER\n");
        }
        if nodes.clone().any(|node| node["motion"]["family"] == "fly") {
            extra.push_str("[AircraftTypes]\n1=BLOCKER\n");
        }
        if input.get("wall").is_some() {
            extra.push_str(&format!("[O0]\nWall=yes\nCrushable={}\n", flag("wall")));
        }
        let (mut sim, rules, _registry) =
            crate::sim::world::entry_test_fixture::fixture_with_rules(&extra);
        let coord = |value: &serde_json::Value| {
            (
                value[0].as_u64().unwrap() as u16,
                value[1].as_u64().unwrap() as u16,
            )
        };
        if let Some(tubes) = input["tubes"].as_array() {
            use crate::map::tube_facts::{TubeFact, TubeId, TubeSource};
            let old = sim.resolved_terrain_mut_for_test().take().unwrap();
            let mut cells = old.cells().to_vec();
            let tubes = tubes
                .iter()
                .enumerate()
                .map(|(index, tube)| {
                    let at = coord(&tube["cell"]);
                    cells
                        .iter_mut()
                        .find(|cell| (cell.rx, cell.ry) == at)
                        .unwrap()
                        .tube_index = Some(TubeId(index as u16));
                    TubeFact {
                        entry: tube.get("entry").map_or(at, coord),
                        exit: tube.get("exit").map_or((20, 20), coord),
                        direction: tube["direction"].as_i64().unwrap() as i32,
                        path_steps: Vec::new(),
                        source: TubeSource::ExplicitMap,
                    }
                })
                .collect();
            *sim.resolved_terrain_mut_for_test() = Some(
                ResolvedTerrainGrid::from_cells_with_tubes(33, 33, cells, tubes),
            );
        }
        for input_cell in input["cells"].as_array().into_iter().flatten() {
            let (x, y) = coord(input_cell);
            let cell = sim
                .resolved_terrain_mut_for_test()
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap();
            cell.level = input_cell[2].as_u64().unwrap() as u8;
            cell.bridge_facts.raw_flags = input_cell[3].as_u64().unwrap() as u32;
        }
        for slope in input["slopes"].as_array().into_iter().flatten() {
            let (x, y) = coord(slope);
            sim.resolved_terrain_mut_for_test()
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap()
                .slope_type = slope[2].as_u64().unwrap() as u8;
        }
        if input.get("restricted_land").is_some() {
            let cell = sim
                .resolved_terrain_mut_for_test()
                .as_mut()
                .unwrap()
                .cell_mut_for_test(11, 10)
                .unwrap();
            cell.land_type = input["land"].as_u64().unwrap_or(0) as u8;
            cell.final_tile_index = 0;
            cell.final_sub_tile = input["subtile"].as_u64().unwrap_or(0) as u8;
        }
        if let Some(overlay) = input["overlay"].as_u64() {
            sim.overlay_cell_mut_for_test(11, 10).overlay_id =
                Some(u16::try_from(overlay).unwrap());
        }
        sim.session_mut_for_test().set_binary_frame_for_test(100);
        // The legacy corpus name seeds A8E7AC, not A8B238.
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(flag(
                "actual_game_mode",
            )),
        );
        if let Some(bounds) = input["bounds"].as_array() {
            *sim.playfield_bounds_mut_for_test() = Some(crate::map::playfield::PlayfieldBounds {
                base: bounds[0].as_i64().unwrap() as i32,
                off_fc: bounds[1].as_i64().unwrap() as i32,
                off_100: bounds[2].as_i64().unwrap() as i32,
                off_104: bounds[3].as_i64().unwrap() as i32,
                off_108: bounds[4].as_i64().unwrap() as i32,
            });
        }
        let ours = sim.intern("Americans");
        let enemy = sim.intern("Russians");
        let mut mover = GameEntity::test_default(90, "MOVER", "Americans", 10, 10);
        mover.set_owner_for_test(ours);
        mover.set_type_ref_for_test(sim.intern("MOVER"));
        mover.set_category_for_test(EntityCategory::Unit);
        if flag("mission_only") {
            mover.seldom.mission_only.mark();
        }
        mover.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
        sim.entities_mut_for_test().insert(mover);
        sim.entities_mut_for_test()
            .status_mut_for_test(90)
            .unwrap()
            .set_in_playfield_for_test(flag("in_playfield"));
        sim.substrate_mut_for_test()
            .mission_assign_exact(
                90,
                crate::sim::mission::MissionId::from_raw(
                    input["mission"].as_i64().unwrap_or(5) as i32
                ),
                100,
            )
            .unwrap();
        if let Some(queued) = input["queued"].as_i64() {
            use crate::sim::mission::{MissionDispatchTimer, MissionId, state::MissionTestFixture};
            sim.entities_mut_for_test()
                .mission_mut_for_test(90)
                .unwrap()
                .apply_test_fixture(MissionTestFixture {
                    current: MissionId::from_raw(input["mission"].as_i64().unwrap_or(5) as i32),
                    queued: MissionId::from_raw(queued as i32),
                    suspended: MissionId::NONE,
                    movement_bypass_latch: 0,
                    handler_state: 0,
                    mission_start_frame: 100,
                    ai_counter: 0,
                    dispatch_timer: MissionDispatchTimer::at_frame(100),
                });
        }
        if let Some(team) = input.get("team") {
            crate::sim::team_script_vm::attach(&mut sim);
            let script_id = sim.intern("ENTRY_TEAM_SCRIPT");
            sim.team_script_vm_mut().vm_mut().register_script(
                crate::sim::team_script_vm::TeamScriptDefinition {
                    id: script_id,
                    actions: vec![crate::sim::team_script_vm::TeamScriptAction {
                        action_id: team["action"].as_i64().unwrap() as i32,
                        argument: 4,
                    }],
                    source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
                },
            );
            let id = sim
                .team_script_vm_mut()
                .vm_mut()
                .create_team(ours, script_id, vec![90], 100);
            // Supplied retained Script cursor, independent of the unported
            // Team activation lifecycle. Non-action3 is false for either7F.
            let mut state = serde_json::to_value(sim.team_script_vm().vm()).unwrap();
            state["teams"][id.to_string()]["cursor"] = team["cursor"].clone();
            *sim.team_script_vm_mut().vm_mut() = serde_json::from_value(state).unwrap();
            // The edited teams are read back as a save's: the scripts take them over.
            crate::sim::team_script_vm::attach(&mut sim);
        }
        let mut ids = Vec::new();
        for (index, node) in input["objects"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let id = if node["self"].as_bool().unwrap_or(false) {
                90
            } else {
                let id = 91 + index as u64;
                let building = node["building"].as_bool().unwrap_or(false);
                let name = if building { "BUILDING" } else { "BLOCKER" };
                let mut blocker = GameEntity::test_default(id, name, "Americans", 11, 10);
                blocker.set_type_ref_for_test(sim.intern(name));
                blocker.set_owner_for_test(if node["enemy"].as_bool().unwrap_or(false) {
                    enemy
                } else {
                    ours
                });
                blocker.set_category_for_test(if building {
                    EntityCategory::Structure
                } else {
                    EntityCategory::Unit
                });
                blocker.set_crushable_for_test(node["crushable"].as_bool().unwrap_or(false));
                if !building {
                    blocker.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
                }
                let mut air_attitude =
                    crate::sim::movement::fly_height::FlightAttitude::LEVEL;
                if let Some(state) = node.get("motion") {
                    use crate::sim::components::DriveCoord;
                    use crate::sim::movement::locomotion::piggyback::LocomotorRuntimePayload;
                    let coordinate = |v: &serde_json::Value| {
                        let c = DriveCoord {
                            x: v[0].as_i64().unwrap() as i32,
                            y: v[1].as_i64().unwrap() as i32,
                            z: v[2].as_i64().unwrap() as i32,
                        };
                        (c.x != 0 || c.y != 0 || c.z != 0).then_some(c)
                    };
                    blocker.position.set_sub_x_for_test(SimFixed::from_num(128));
                    blocker.position.set_sub_y_for_test(SimFixed::from_num(128));
                    let head = state.get("head").and_then(coordinate);
                    match state["family"].as_str().unwrap() {
                        "drive" => {
                            assert!(
                                blocker
                                    .locomotor
                                    .as_mut()
                                    .unwrap()
                                    .install_drive_state_for_test(Some(
                                        DriveLocomotionRuntime::default()
                                            .with_destination_for_test(coordinate(
                                                &state["destination"]
                                            ))
                                            .with_head_to_for_test(head)
                                    ))
                            )
                        }
                        "ship" => {
                            blocker.locomotor =
                                Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
                            assert!(
                                blocker
                                    .locomotor
                                    .as_mut()
                                    .unwrap()
                                    .install_ship_state_for_test(Some(
                                        ShipLocomotionRuntime::default()
                                            .with_destination_for_test(coordinate(
                                                &state["destination"]
                                            ))
                                            .with_head_to_for_test(head)
                                    ))
                            );
                        }
                        "walk" => {
                            blocker.set_category_for_test(EntityCategory::Infantry);
                            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
                            let LocomotorRuntimePayload::Walk(walk) =
                                loco.runtime_payload_mut_for_test()
                            else {
                                unreachable!()
                            };
                            walk.set_moving_for_test(state["moving"].as_bool().unwrap());
                            walk.set_head_for_test(head);
                            blocker.locomotor = Some(loco);
                        }
                        "fly" | "jumpjet" => {
                            if state["family"] == "fly" {
                                blocker.set_category_for_test(EntityCategory::Aircraft);
                            } else if node["infantry"] == true {
                                blocker.set_category_for_test(EntityCategory::Infantry);
                            }
                            air_attitude = apply_air_state(&mut blocker, state);
                        }
                        _ => unreachable!(),
                    }
                }
                if node["nav"].as_bool().unwrap_or(false) {
                    blocker
                        .navigation
                        .set_nav_com_for_test(Some(NavTargetRef::cell(11, 10)));
                }
                let turning_facing = if node["turn"].as_bool().unwrap_or(false) {
                    let mut facing = crate::sim::movement::FacingClass::new(0, 5);
                    facing.set(0x4000, 100);
                    Some(facing)
                } else {
                    None
                };
                let mut gate_mission = None;
                if node["gate"].as_bool().unwrap_or(false) {
                    let opened = node["open"].as_bool().unwrap_or(false);
                    blocker.building.install_gate_for_test();
                    if opened {
                        let mut mission = crate::sim::mission::MissionCom::default();
                        crate::sim::test_hooks::queue_entity_mission_deferred_for_test(
                            &mut blocker,
                            &mut mission,
                            crate::sim::mission::MissionId::from_known(
                                crate::sim::mission::MissionType::Open,
                            ),
                        );
                        crate::sim::test_hooks::commence_entity_mission_for_test(
                            &mut blocker,
                            &mut mission,
                            100,
                        );
                        blocker.open_door(0, 100);
                        blocker.advance_door_for_test(100);
                        gate_mission = Some(mission);
                    }
                }
                let pending_cloak = if node["cloaked"].as_bool().unwrap_or(false) {
                    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(100);
                    cloak.establish_unlimbo_fully_cloaked();
                    Some(cloak)
                } else {
                    None
                };
                sim.entities_mut_for_test().insert(blocker);
                if air_attitude != crate::sim::movement::fly_height::FlightAttitude::LEVEL {
                    assert!(sim
                        .entities_mut_for_test()
                        .set_flight_attitude_for_test(id, air_attitude));
                }
                if let Some(cloak) = pending_cloak {
                    sim.entities_mut_for_test().install_cloak_record(id, cloak);
                }
                if let Some(mission) = gate_mission {
                    *sim.entities_mut_for_test()
                        .mission_mut_for_test(id)
                        .unwrap() = mission;
                }
                if let Some(facing) = turning_facing {
                    *sim.entities_mut_for_test()
                        .body_facing_mut_for_test(id)
                        .unwrap() = facing;
                }
                sim.entities_mut_for_test()
                    .set_foot_occupation_enabled_for_test(
                        id,
                        node["occupation"].as_bool().unwrap_or(true),
                    );
                assert!(
                    sim.entities_mut_for_test()
                        .set_omni_crush_resistant_for_test(
                            id,
                            node["resistant"].as_bool().unwrap_or(false),
                        )
                );
                id
            };
            ids.push(id);
        }
        if let Some(index) = input["nav_target"].as_u64() {
            sim.entities_mut_for_test()
                .get_mut(90)
                .unwrap()
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::Object {
                    id: ids[index as usize],
                }));
        }
        for id in ids {
            sim.occupancy_mut().add(
                11,
                10,
                id,
                if flag("deck") {
                    MovementLayer::Bridge
                } else {
                    MovementLayer::Ground
                },
                None,
                // Supplied native list order, independent of Unlimbo's
                // prepend/append lifecycle producers (outside this corpus).
                CellListInsertion::AppendBuilding,
            );
        }
        if flag("deck") {
            sim.resolved_terrain_mut_for_test()
                .as_mut()
                .unwrap()
                .cell_mut_for_test(11, 10)
                .unwrap()
                .bridge_facts
                .raw_flags = 0x100;
        }
        if input.get("wall").is_some() {
            sim.overlay_grid_mut_for_test()
                .as_mut()
                .unwrap()
                .place_overlay(11, 10, 0, 0);
            if let Some(owner) = match input["wall_owner"].as_i64().unwrap_or(-1) {
                0 => Some(ours),
                1 => Some(enemy),
                _ => None,
            } {
                sim.overlay_grid_mut_for_test()
                    .as_mut()
                    .unwrap()
                    .set_wall_owner(11, 10, owner);
            }
        }
        for (bits_key, owner_key, layer) in [
            ("bits", "owner", MovementLayer::Ground),
            ("deck_bits", "deck_owner", MovementLayer::Bridge),
        ] {
            let bits = input[bits_key].as_u64().unwrap_or(0) as u8;
            let owner = match input[owner_key].as_i64().unwrap_or(-1) {
                -1 => None,
                0 => Some(ours),
                1 => Some(enemy),
                _ => unreachable!(),
            };
            let raw = sim.raw_cell_occupation_mut_for_test();
            match (layer, owner) {
                (MovementLayer::Ground, None) => raw.mark_ground(11, 10, bits),
                (MovementLayer::Ground, Some(owner)) => {
                    raw.mark_ground_infantry_for_test(11, 10, bits, owner)
                }
                (MovementLayer::Bridge, None) => raw.mark_deck(11, 10, bits),
                (MovementLayer::Bridge, Some(owner)) => {
                    raw.mark_deck_infantry_for_test(11, 10, bits, owner)
                }
                _ => unreachable!(),
            }
        }
        let cell = sim
            .resolved_terrain()
            .unwrap()
            .native_cell_identity((11, 10));
        let args = InfantryEntryArgs {
            direction: input["direction"].as_i64().unwrap_or(-1) as i32,
            height: input["height"].as_i64().unwrap_or(-1) as i32,
            previous_cell: input.get("previous").map(|p| {
                let (x, y) = coord(p);
                sim.resolved_terrain()
                    .unwrap()
                    .native_cell_identity((x as i16, y as i16))
            }),
        };
        let expected = row["result"].as_u64().unwrap() as u8;
        // Each row is asked from the world and again through a path batch's
        // kept facts, read from this row's world.
        let query = |sim: &mut Simulation| {
            let sim: &Simulation = sim;
            [false, true].map(|kept| {
                let actual = sim.classify_entry_for_test(
                    CellObjectMember::Entity(90),
                    cell,
                    args,
                    &rules,
                    kept,
                );
                let repair = repair_projection.then(|| {
                    sim.classify_entry_for_test(
                        CellObjectMember::Entity(90),
                        cell,
                        crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
                        &rules,
                        kept,
                    )
                    .map(|code| code == 7)
                });
                (actual, repair)
            })
        };
        let answers = if flag("game_mode_nonzero") {
            sim.with_object_placement_scope(query)
        } else {
            query(&mut sim)
        };
        for ((actual, repair), reads) in answers.into_iter().zip(["world", "kept"]) {
            if actual != Ok(expected) || repair.is_some_and(|answer| answer != Ok(expected == 7)) {
                mismatches.push(format!(
                    "{input} ({reads}): expected {expected}, actual {actual:?}"
                ));
            }
        }
    }
    assert_eq!(rows.as_array().unwrap().len(), expected_count);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// Supplied native states, shared by the leaf and complete cell-entry readers.
/// This fixture does not claim that every independent combination is produced
/// by a stock scenario. Production setters are tested in their own corpora.
/// (A copy of `movement::motion_query`'s test fixture.)
fn apply_air_state(
    entity: &mut GameEntity,
    input: &serde_json::Value,
) -> crate::sim::movement::fly_height::FlightAttitude {
    let kind = match input["family"].as_str().unwrap() {
        "fly" => crate::rules::locomotor_type::LocomotorKind::Fly,
        "jumpjet" => crate::rules::locomotor_type::LocomotorKind::Jumpjet,
        _ => unreachable!(),
    };
    let mut loco = crate::sim::movement::locomotor::LocomotorState::for_test_kind(kind);
    let v = &input["destination"];
    let destination = crate::sim::components::DriveCoord {
        x: v[0].as_i64().unwrap() as i32,
        y: v[1].as_i64().unwrap() as i32,
        z: v[2].as_i64().unwrap() as i32,
    };
    let moving = input["moving"].as_bool().unwrap();
    if kind == crate::rules::locomotor_type::LocomotorKind::Fly {
        loco.fly_runtime_mut_for_test()
            .unwrap()
            .set_destination_for_test(destination, moving);
        // Distance60/slowdown100 projects exactly the supplied angle.
        // A bare `GameEntity` no longer carries the column: return the
        // projected value for the caller to store after inserting it.
        let mut attitude = crate::sim::movement::fly_height::FlightAttitude::LEVEL;
        attitude.approach(
            60,
            100,
            crate::util::fixed_math::SimFixed::from_num(input["pitch"].as_f64().unwrap()),
        );
        entity.locomotor = Some(loco);
        attitude
    } else {
        let state = loco.jumpjet_runtime_mut().unwrap();
        *state = state
            .clone()
            .with_destination_for_test(destination)
            .with_moving_for_test(moving)
            .with_phase_for_test(input["phase"].as_i64().unwrap() as i32);
        entity.locomotor = Some(loco);
        crate::sim::movement::fly_height::FlightAttitude::LEVEL
    }
}
