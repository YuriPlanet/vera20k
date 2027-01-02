//! Native supplied-row comparison and connected input fixtures.
use super::super::native_cell_input_test_fixture::{
    bounds, coord, native_fixture, pair, terrain_cell,
};
use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind};
use crate::sim::intern::InternedId;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::planning::encode_planning_order_record;
use crate::sim::world::planning::planning_draw_graph;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::sim_state_access::rng_state;
use crate::sim::world::world_commands::decode_native_command_record;
use serde_json::{Value, json};

/// 20 Infantry/Walk, 7 Unit/Drive and 2 Unit/Ship receivers of the same
/// 4DE1D0 corpus: the resolver is class-generic, so one Rust owner serves all.
#[cfg(tests_sim_world_c_o)]
#[test]
fn ordinary_foot_input_matches_native_admission_rows() {
    let rows: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/walk_move_admission.json",
    ))
    .unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 29);
    for (index, row) in rows.as_array().unwrap().iter().enumerate() {
        let input = &row["input"];
        let (terrain, zones, raw) = native_fixture(input);
        let map = ClickMap {
            cells: NativeCellQuery::isolated(&terrain),
            zones: &zones,
            raw: &raw,
            overlays: None,
            burrowing_contents: None,
            bounds: bounds(),
            size: (8, 8),
            frame: input["frame"].as_u64().unwrap_or(100) as u32,
        };
        let cells = &map.cells;
        let current = coord(input.get("xyz").unwrap_or(&json!([1344, 1344, 0])));
        let head = coord(input.get("head").unwrap_or(&json!([0, 0, 0])));
        let clicked = pair(input.get("clicked").unwrap_or(&json!([11, 5])));
        let click = FootCellClick {
            clicked: (clicked.0 as i16, clicked.1 as i16),
            deck_level: None,
            action: input["action"].as_u64().unwrap_or(1) as u32,
            move_to_shroud: input["move_to_shroud"].as_bool().unwrap_or(true),
            teleporter: false,
            mover: ClickMover {
                current,
                coordinate: if head == (DriveCoord { x: 0, y: 0, z: 0 }) {
                    current
                } else {
                    head
                },
                marked: input["marked"].as_bool().unwrap_or(true),
                on_bridge: input["on_bridge"].as_bool().unwrap_or(false),
                in_tube: false,
                special_type: false,
                movement_zone: match input["movement_zone"].as_u64().unwrap_or(4) {
                    0 => MovementZone::Normal,
                    1 => MovementZone::Crusher,
                    3 => MovementZone::AmphibiousDestroyer,
                    4 => MovementZone::AmphibiousCrusher,
                    10 => MovementZone::Water,
                    other => panic!("unmapped movement zone {other}"),
                },
                speed_type: match input["receiver"].as_str() {
                    Some("unit") => SpeedType::Track,
                    Some("ship") => SpeedType::Float,
                    _ => SpeedType::Foot,
                },
            },
        };
        let result = resolve_foot_cell_click(&map, &click, |id| {
            Ok(match id {
                NativeCellIdentity::Real(_) => {
                    !input["shrouded"].as_array().into_iter().flatten().any(|p| {
                        let c = cells.coord(id);
                        pair(p) == (c.0 as u16, c.1 as u16)
                    })
                }
                NativeCellIdentity::Dummy => false,
            })
        })
        .unwrap();
        let expected = pair(&row["cell"]);
        assert_eq!(
            result,
            (expected != (0, 0)).then_some(expected),
            "row {index}: {input}"
        );
        assert_eq!(
            cells.coord(NativeCellIdentity::Dummy),
            (pair(&row["dummy"]).0 as i16, pair(&row["dummy"]).1 as i16),
            "Dummy row {index}"
        );
        assert_eq!(
            terrain.dummy_cell_requested_coord(),
            (99, 98),
            "input must not stamp canonical Dummy row {index}"
        );
    }
}

/// Original51AA40's human Doing27 gate returns before NavCom, path or Walk
/// writes (walk_first_path setter row). The incoming Doing is a supplied
/// boundary control, not a claim that stock E1 can enter this deploy action.
/// Construction, map setup and ground-order dispatch use their live owners.
#[cfg(tests_sim_world_c_o)]
#[test]
fn ground_walk_order_preserves_native_human_deploy_refusal() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/walk_first_path.json",
    ))
    .unwrap();
    let native = &corpus["setter"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["doing"] == 27 && row["input"]["human"] != false)
        .unwrap()["setter"];
    let (mut sim, rules, id) = Simulation::walk_cell_input_test_scene(false);
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    actor.mission_leaf.set_infantry_doing_verified(27).unwrap();
    actor.navigation.path_runtime_mut().start_movement(50, 5);
    let navigation_before = serde_json::to_value(&actor.navigation).unwrap();
    let rng_before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);

    // The native class setter is void: its incidental EAX is not acceptance.
    let _ = sim.assign_destination_represented(
        id,
        Some(crate::sim::components::NavTargetRef::cell(11, 10)),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let actor = sim.substrate.entities.get(id).unwrap();
    let walk = actor.locomotor.as_ref().unwrap();
    let raw_coord = |value: Option<DriveCoord>| {
        let value = value.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        json!([value.x, value.y, value.z])
    };
    assert_eq!(raw_coord(walk.walk_destination()), native["destination"]);
    assert_eq!(raw_coord(walk.step_head()), native["head"]);
    assert_eq!(
        json!(u8::from(walk.walk_is_moving().unwrap())),
        native["moving"]
    );
    let timer = actor.navigation.path_runtime().movement_timer();
    assert_eq!(
        json!({"start_frame": timer.start_frame(), "duration": timer.duration()}),
        native["movement_timer"]
    );
    assert_eq!(
        serde_json::to_value(&actor.navigation).unwrap(),
        navigation_before
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng_before
    );
}

/// The walk scene's river map with retail rules: the retail E1 it spawns at
/// (5,5) and `type_name` for the same House at (6,4).
fn retail_scene(type_name: &str) -> Option<(Simulation, RuleSet, InternedId, u64, u64)> {
    let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
    let (mut sim, rules, gi) = Simulation::walk_cell_input_test_scene_with(rules, false);
    let owner = sim.interner.get("Local").unwrap();
    let id = sim
        .spawn_object(type_name, "Local", 6, 4, 0, &rules)
        .unwrap_or_else(|| panic!("retail {type_name} spawns"));
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    for cell in [(6, 4), (9, 5), (10, 5), (11, 5), (12, 5)] {
        assert!(
            cell_is_in_playfield_height_aware_in_query(
                (i32::from(cell.0), i32::from(cell.1)),
                sim.playfield_bounds,
                sim.map.resolved_terrain.as_ref(),
                None,
            ),
            "{cell:?}"
        );
    }
    Some((sim, rules, owner, gi, id))
}

/// Foot ClickedAction 4D81A9..4D8231 orders Move beyond the opposite mouth.
#[cfg(tests_sim_world_c_o)]
#[test]
fn infantry_and_unit_click_through_a_tunnel_but_jumpjet_infantry_cannot() {
    use crate::map::tube_facts::{TubeFact, TubeId};
    use crate::rules::terrain_rules::LandType;
    let Some((mut sim, rules, owner, gi, tank)) = retail_scene("MTNK") else {
        return;
    };
    let rocket = sim
        .spawn_object("JUMPJET", "Local", 6, 6, 0, &rules)
        .unwrap();
    let terrain = sim.resolved_terrain().unwrap();
    let mut cells = terrain.cells().iter().cloned().collect::<Vec<_>>();
    let mouths = [(7u16, 5u16), (11, 5)];
    for (id, &(x, y)) in mouths.iter().enumerate() {
        let cell = &mut cells[usize::from(y) * 16 + usize::from(x)];
        cell.land_type = LandType::Tunnel.as_index();
        cell.tube_index = Some(TubeId(id as u16));
    }
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        ResolvedTerrainGrid::from_cells_with_tubes(
            16,
            16,
            cells,
            vec![
                TubeFact::explicit(mouths[0], mouths[1], 2, vec![2; 4]),
                TubeFact::explicit(mouths[1], mouths[0], 6, vec![6; 4]),
            ],
        ),
    );
    for unit in [gi, tank] {
        assert_eq!(
            cell_move_action(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.substrate.spawn_managers,
                &sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                owner,
                unit,
                mouths[0],
                query(true, false),
                &rules
            )
            .unwrap()
            .native(),
            0x23
        );
        assert_eq!(
            cell_click_destination(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.substrate.spawn_managers,
                &sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                owner,
                unit,
                mouths[0],
                true,
                &rules
            )
            .unwrap(),
            Some((12, 5))
        );
        assert!(
            !cell_click_flashes_move(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.substrate.spawn_managers,
                &sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                owner,
                unit,
                mouths[0],
                true,
                &rules
            )
            .unwrap()
        );
    }
    assert_eq!(
        cell_move_action(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.slave_managers,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            owner,
            rocket,
            mouths[0],
            query(true, false),
            &rules
        )
        .unwrap()
        .native(),
        0
    );
}

fn query(mouse_over: bool, shift: bool) -> CellActionQuery {
    CellActionQuery { mouse_over, shift }
}

/// The cursor update asks What_Action with its mouse-over argument
/// (`0x0069300B`), which answers Move before Can_Enter_Cell
/// (`0x00700B51..0x00700B57`); the click asks it, so a retail Grizzly's
/// click over the river answers NoMove and resolves to its own bank. Shift
/// answers Move before the probe (`0x00700B03`).
#[cfg(tests_sim_world_c_o)]
#[test]
fn only_the_click_asks_can_enter_cell() {
    let Some((sim, rules, owner, _, tank)) = retail_scene("MTNK") else {
        return;
    };
    let ask = |mouse_over, shift| {
        cell_move_action(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.slave_managers,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            owner,
            tank,
            (9, 5),
            query(mouse_over, shift),
            &rules,
        )
        .unwrap()
    };
    assert_eq!(ask(true, false), MoveAction::Move);
    assert_eq!(ask(false, false), MoveAction::NoMove);
    assert_eq!(ask(false, true), MoveAction::Move);
    let goal = cell_click_destination(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        owner,
        tank,
        (9, 5),
        false,
        &rules,
    )
    .unwrap()
    .unwrap();
    assert!(goal.0 < 8, "{goal:?}");
}

/// Every receiver takes the Cell resolver, aircraft included, and an
/// Aircraft is special there (`0x004DE325..0x004DE335`): a retail Harrier
/// keeps a clicked river Cell, where the retail GI's click resolves to its
/// own bank.
#[cfg(tests_sim_world_c_o)]
#[test]
fn an_aircraft_click_keeps_a_river_cell() {
    let Some((mut sim, rules, owner, gi, harrier)) = retail_scene("ORCA") else {
        return;
    };
    assert_eq!(
        cell_click_destination(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.slave_managers,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            owner,
            harrier,
            (9, 5),
            false,
            &rules
        ),
        Ok(Some((9, 5)))
    );
    let goal = cell_click_destination(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        owner,
        gi,
        (9, 5),
        false,
        &rules,
    )
    .unwrap()
    .unwrap();
    assert!(goal.0 < 8, "{goal:?}");
    // ClickedAction_Cell4D806F resolves each destination independently, but
    // 4D8095 sends the original click as auxiliary to the shared plan node.
    sim.session.set_current_house_for_test(Some(owner));
    for (actor, destination) in [(gi, goal), (harrier, (9, 5))] {
        let record = encode_planning_order_record(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            owner,
            &crate::sim::command::Command::Move {
                entity_id: actor,
                target_rx: destination.0,
                target_ry: destination.1,
            },
            Some((9, 5)),
        )
        .unwrap();
        let order = decode_native_command_record(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &record,
            0,
        )
        .unwrap();
        assert!(sim.apply_command("Local", &order.payload, Some(&rules)));
    }
    let graph = planning_draw_graph(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &sim.planning,
        owner,
        None,
        None,
    );
    assert_eq!(graph.nodes.len(), 1, "one river click is one shared node");
    assert_eq!(graph.nodes[0].coord, DriveCoord::cell(9, 5, 0));
    assert_eq!(graph.nodes[0].members, vec![gi, harrier]);
}

/// On shrouded water the Black Eagle still asks Find_Nearby_Passable_Cell
/// (0x004DE528). Its Winged speed admits the cell before the zone comparison
/// (CellClass::CheckCellPassability, 0x004834A7).
#[cfg(tests_sim_world_c_o)]
#[test]
#[ignore = "slow; CI runs it"]
fn a_shrouded_aircraft_click_keeps_the_cell_when_its_fly_zone_is_split() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let (mut sim, rules, _) = Simulation::walk_cell_input_test_scene_with(battle.rules, false);
    let owner = sim.interner.get("Local").unwrap();
    let eagle = sim.spawn_object("BEAG", "Local", 6, 4, 0, &rules).unwrap();
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let eagle_type = rules.object("BEAG").unwrap();
    assert!(eagle_type.move_to_shroud);

    let shrouded = (9, 5);
    sim.fog = crate::sim::vision::FogState::new(16, 16);
    sim.fog.reveal_cells_for_owner(owner, [(6, 4)]);
    assert!(!sim.fog.is_cell_revealed(owner, shrouded.0, shrouded.1));

    let zones = sim.map.zone_grid.as_mut().unwrap();
    let index = usize::from(shrouded.1) * usize::from(zones.width()) + usize::from(shrouded.0);
    let base = zones.base_topology_mut_for_test();
    let cluster = base.zone_ids_mut_for_test()[index];
    let row = MovementZone::Fly.matrix_row().unwrap();
    base.raw_zone_ids_by_row_mut_for_test()[row][cluster as usize] = 999;
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    let fly_zone = |cell| {
        zones
            .get_zone_id_native(terrain, cell, MovementZone::Fly, false)
            .unwrap()
    };
    assert_ne!(fly_zone((6, 4)), fly_zone(shrouded));

    let goal = cell_click_destination(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        owner,
        eagle,
        shrouded,
        false,
        &rules,
    )
    .unwrap();
    assert_eq!(
        (goal, eagle_type.speed_type),
        (Some(shrouded), SpeedType::Winged)
    );
}

/// A Teleporter whose own What_Action answers Move keeps the clicked Cell,
/// even across the river (`0x004DE467..0x004DE47E`). Over the river its
/// Can_Enter_Cell answers NoMove, so the zone test and FNPC send it to its
/// own bank (`0x004DE484..0x004DE528`). Retail CLEG.
#[cfg(tests_sim_world_c_o)]
#[test]
fn a_teleporter_keeps_a_cell_it_can_enter() {
    let Some((sim, rules, owner, _, legionnaire)) = retail_scene("CLEG") else {
        return;
    };
    assert!(rules.object("CLEG").unwrap().teleporter);
    assert_eq!(
        cell_click_destination(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.slave_managers,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            owner,
            legionnaire,
            (11, 5),
            false,
            &rules
        ),
        Ok(Some((11, 5)))
    );
    let goal = cell_click_destination(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        owner,
        legionnaire,
        (10, 5),
        false,
        &rules,
    )
    .unwrap()
    .unwrap();
    assert!(goal.0 < 8, "{goal:?}");
}

/// A JumpJet infantryman (Type+D94) is special on the ground: Move keeps an
/// object across the river (`0x004D7AFB`), and NoMove searches near it with
/// zone -1 (`0x004D7A9B`), where the retail GI's NoMove keeps to its own bank.
#[cfg(tests_sim_world_c_o)]
#[test]
fn a_jumpjet_infantry_no_move_searches_near_the_object_in_any_zone() {
    let Some((mut sim, rules, owner, gi, rocketeer)) = retail_scene("JUMPJET") else {
        return;
    };
    assert!(rules.object("JUMPJET").unwrap().jumpjet);
    let far = sim.spawn_object("MTNK", "Local", 11, 5, 0, &rules).unwrap();
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let click = |id, action| {
        object_move_click(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.slave_managers,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            owner,
            id,
            far,
            action,
            false,
            &rules,
        )
        .unwrap()
    };
    assert_eq!(
        click(rocketeer, MoveAction::Move),
        Some(TargetKind::Entity(far))
    );
    let Some(TargetKind::Cell(x, _)) = click(rocketeer, MoveAction::NoMove) else {
        panic!("a special NoMove searches near the object");
    };
    assert!(x > 8, "{x}");
    let Some(TargetKind::Cell(x, _)) = click(gi, MoveAction::NoMove) else {
        panic!("the GI's NoMove searches its own zone");
    };
    assert!(x < 8, "{x}");
}

impl Simulation {
    /// Synthetic incoming terrain/bridge records; movement, input, codec and
    /// scheduled-frame owners remain production. Native flood/path goldens
    /// are deliberately not inferred from this geometry regression.
    pub fn walk_cell_input_test_scene(bridge: bool) -> (Self, RuleSet, u64) {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [E1]\nStrength=100\nSpeed=4\nSight=8\nMovementZone=Infantry\nSpeedType=Foot\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [Clear]\nFoot=100%\nTrack=100%\nFloat=0%\n\
             [Water]\nFoot=0%\nTrack=0%\nFloat=100%\n",
        ))
        .unwrap();
        Self::walk_cell_input_test_scene_with(rules, bridge)
    }

    /// [`Self::walk_cell_input_test_scene`] with the given rules: their
    /// `[Clear]` and `[Water]` rows price the cells, and their E1 is spawned.
    pub fn walk_cell_input_test_scene_with(rules: RuleSet, bridge: bool) -> (Self, RuleSet, u64) {
        let mut sim = Self::with_seed(0x4de1d0);
        intern_rule_type_ids(&mut sim.interner, &rules);
        let owner = sim.interner.intern("Local");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_binary_frame_for_test(100);
        // Infantry-only contenders need Long Game: Short Game correctly
        // defeats both Houses without a building or BaseUnit.
        sim.session.game_options_mut_for_test().short_game = false;
        sim.session.set_map_width_for_test(16);
        sim.session.set_map_height_for_test(16);
        // Native Unlimbo now publishes sight synchronously. Allocate the map
        // domain before either source can create a viewer plane/cache.
        sim.fog = crate::sim::vision::FogState::new(16, 16);
        sim.playfield_bounds = Some(bounds());
        sim.playfield_size_height = Some(8);
        let clear = rules
            .terrain_rules
            .semantics_for_land_type(crate::rules::terrain_rules::LandType::Clear.as_index())
            .unwrap()
            .speed_costs;
        let water = rules
            .terrain_rules
            .semantics_for_land_type(crate::rules::terrain_rules::LandType::Water.as_index())
            .unwrap()
            .speed_costs;
        let cells = (0..16)
            .flat_map(|y| {
                (0..16).map(move |x| {
                    let mut cell = terrain_cell(x, y);
                    let river = (8..=10).contains(&x);
                    cell.level = if bridge && !river { 4 } else { 0 };
                    cell.speed_costs = if river { water } else { clear };
                    cell.base_speed_costs = cell.speed_costs;
                    if river {
                        cell.land_type = 2;
                        cell.base_land_type = 2;
                        cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
                        cell.ground_walk_blocked = true;
                        cell.base_ground_walk_blocked = true;
                    }
                    if bridge && river && y == 6 {
                        // 583209's direction bit preserves the lane offset for
                        // the x-directed (7,6)..(11,6) record. The traversable
                        // lane carries 0x200 throughout: 4D9D9A requires it on
                        // entry and 4D9E08 for deck→deck at raw level 0.
                        // It distinguishes stamped lanes, not span endpoints.
                        cell.bridge_facts.raw_flags = 0x100 | 0x800 | 0x200;
                        cell.has_bridge_deck = cell.bridge_facts.has_structural_bridge();
                        cell.bridge_walkable = true;
                        cell.bridge_transition = cell.bridge_facts.raw_flags & 0x200 != 0;
                        cell.bridge_deck_level = 4;
                    }
                    cell
                })
            })
            .collect();
        install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
            ResolvedTerrainGrid::from_cells(16, 16, cells),
        );
        assert!(rebuild_dynamic_navigation(
            sim.playfield_bounds(),
            &sim.substrate.entities,
            &sim.interner,
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &mut sim.map.structure_navigation_cells,
            sim.map.resolved_terrain.as_ref(),
            sim.map.bridge_state.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules
        ));
        if bridge {
            let records = [BridgeEndpointRecord {
                endpoint_a: (7, 6),
                endpoint_b: (11, 6),
                active: true,
                bridge_kind: BridgeRecordKind::High,
            }];
            sim.map.zone_grid = Some(
                ZoneGrid::build_with_native_bridge_geometry(
                    sim.path_grid().unwrap(),
                    sim.map.resolved_terrain.as_ref().unwrap(),
                    &records,
                    16,
                    16,
                    Some((8, 8)),
                )
                .into(),
            );
        }
        let start = if bridge { (7, 6) } else { (5, 5) };
        let actor = sim
            .spawn_object("E1", "Local", start.0, start.1, 0, &rules)
            .unwrap();
        // Keep two live Long Game contenders while the real frame host runs.
        let enemy = sim.interner.intern("Enemy");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                enemy, 1, None, false, 0, 10,
            ));
        sim.spawn_object("E1", "Enemy", 12, 11, 0, &rules).unwrap();
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        sim.fog.reveal_all_for_owner(owner);
        assert!(sim.entities().status(actor).unwrap().cell_marked());
        (sim, rules, actor)
    }

    pub fn close_walk_input_test_bridge(&mut self, rules: &RuleSet) {
        let terrain = self.map.resolved_terrain.as_mut().unwrap();
        for x in 8..=10 {
            let cell = terrain
                .cells_mut_for_test()
                .iter_mut()
                .find(|c| c.rx == x && c.ry == 6)
                .unwrap();
            cell.bridge_facts.raw_flags = 0;
            cell.has_bridge_deck = false;
            cell.bridge_walkable = false;
            cell.bridge_transition = false;
        }
        self.map.real_cell_bridge_flags_0x1180 = terrain.capture_real_cell_bridge_flags_0x1180();
        assert!(rebuild_dynamic_navigation(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            self.map.resolved_terrain.as_ref(),
            self.map.bridge_state.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules
        ));
    }
}

#[cfg(tests_sim_world_c_o)]
#[test]
fn fogged_enemy_building_admits_cell_attack_rung_under_fog_of_war() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::DriveCoord;
    use crate::sim::vision::{FoggedDrawKind, FoggedDrawRecord, FrozenBuilding};

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=TARGET\n1=IMMUNE\n[TARGET]\nLegalTarget=yes\n[IMMUNE]\nLegalTarget=no\n\
         [InfantryTypes]\n0=E1\n1=ENG\n\
         [E1]\nStrength=100\nPrimary=M60\n\
         [ENG]\nStrength=75\n\
         [M60]\nDamage=15\nROF=20\nRange=5\nWarhead=SA\n\
         [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let local = sim.interner.intern("Local");
    let enemy = sim.interner.intern("Enemy");
    let ally = sim.interner.intern("Ally");
    let one_way_hostile = sim.interner.intern("Hostile");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            local, 0, None, true, 0, 10,
        ));
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            enemy, 1, None, false, 0, 10,
        ));
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            ally, 2, None, false, 0, 10,
        ));
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            one_way_hostile,
            3,
            None,
            false,
            0,
            10,
        ));
    // Only alliances in the viewing house’s direction count.
    sim.house_alliances_mut_for_test()
        .entry("LOCAL".to_owned())
        .or_default()
        .insert("ALLY".to_owned());
    sim.house_alliances_mut_for_test()
        .entry("HOSTILE".to_owned())
        .or_default()
        .insert("LOCAL".to_owned());
    sim.session.set_current_house_for_test(Some(local));
    sim.session.game_options_mut_for_test().fog_of_war = true;
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);

    let armed = sim.spawn_object("E1", "Local", 4, 4, 0, &rules).unwrap();
    let unarmed = sim.spawn_object("ENG", "Local", 4, 5, 0, &rules).unwrap();

    let enemy_cell = (10, 10);
    let hidden_cell = (11, 10);
    let ally_cell = (12, 10);
    let one_way_hostile_cell = (12, 11);
    let own_cell = (13, 10);
    let empty_cell = (14, 10);

    let target = sim.interner.intern("TARGET");
    let immune = sim.interner.intern("IMMUNE");
    let frozen = |owner, visible| FrozenBuilding {
        owner,
        location: DriveCoord {
            x: 10 * 256 + 128,
            y: 10 * 256 + 128,
            z: 0,
        },
        level: 0,
        visible,
        records: vec![FoggedDrawRecord {
            kind: FoggedDrawKind::Building,
            type_ref: target,
            frame: 0,
            no_zshape: false,
            z_adjust: 0,
        }],
    };
    sim.fog
        .insert_frozen_building(local, 1001, vec![enemy_cell], frozen(enemy, true));
    sim.fog
        .insert_frozen_building(local, 1002, vec![hidden_cell], frozen(enemy, false));
    sim.fog
        .insert_frozen_building(local, 1003, vec![ally_cell], frozen(ally, true));
    sim.fog.insert_frozen_building(
        local,
        1005,
        vec![one_way_hostile_cell],
        frozen(one_way_hostile, true),
    );
    sim.fog
        .insert_frozen_building(local, 1004, vec![own_cell], frozen(local, true));

    let mut invalid = frozen(enemy, true);
    invalid.records[0].type_ref = immune;
    sim.fog
        .insert_frozen_building(local, 1006, vec![(15, 10)], invalid);
    sim.fog
        .insert_frozen_building(enemy, 1007, vec![enemy_cell], frozen(enemy, true));
    assert!(!sim.cell_attack_rung_admits(Some(local), armed, (15, 10), &rules, None));
    assert!(!sim.cell_attack_rung_admits(Some(enemy), armed, enemy_cell, &rules, None));
    assert!(!sim.cell_attack_rung_admits(None, armed, enemy_cell, &rules, None));
    assert!(!sim.cell_attack_rung_admits_with(
        &sim.control_projection(),
        armed,
        enemy_cell,
        &rules,
        None,
    ));

    assert!(
        sim.cell_attack_rung_admits(Some(local), armed, enemy_cell, &rules, None),
        "visible fogged enemy building admits Attack rung under FogOfWar"
    );
    assert!(
        !sim.cell_attack_rung_admits(Some(local), unarmed, enemy_cell, &rules, None),
        "unarmed unit never admits Attack rung"
    );
    assert!(
        !sim.cell_attack_rung_admits(Some(local), armed, hidden_cell, &rules, None),
        "non-visible fogged building does not admit Attack rung"
    );
    assert!(
        !sim.cell_attack_rung_admits(Some(local), armed, ally_cell, &rules, None),
        "fogged one-way allied building does not admit Attack rung"
    );
    assert!(
        sim.cell_attack_rung_admits(Some(local), armed, one_way_hostile_cell, &rules, None),
        "fogged building of a house only one-way allied to Local still admits Attack rung"
    );
    assert!(
        !sim.cell_attack_rung_admits(Some(local), armed, own_cell, &rules, None),
        "fogged own building does not admit Attack rung"
    );
    assert!(
        !sim.cell_attack_rung_admits(Some(local), armed, empty_cell, &rules, None),
        "empty cell without fogged building does not admit Attack rung"
    );

    // Turning FogOfWar off disables the fogged-building scan.
    sim.session.game_options_mut_for_test().fog_of_war = false;
    assert!(
        !sim.cell_attack_rung_admits(Some(local), armed, enemy_cell, &rules, None),
        "FogOfWar off disables fogged-building scan"
    );
}

/// Phobos hook 0x70095A always asks `GetWeaponIndexAgainstWall`; with the
/// default `AllowWeaponSelectAgainstWalls=no` a stage-1 GAT must still test
/// `Weapon3` (Wall=yes), not its primary slot 0, for the wall attack cursor.
#[test]
fn phobos_wall_cursor_uses_gattling_stage_weapon_with_default_wall_flag() {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::gattling_wall_fixture();
    assert!(rules.phobos());
    assert!(!rules.phobos_globals.allow_weapon_select_against_walls);
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let house = sim.interner.intern(name);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                house,
                index as i32,
                None,
                index == 0,
                0,
                10,
            ));
    }
    let local = sim.intern("Americans");
    let enemy = sim.intern("Russians");
    sim.session.set_current_house_for_test(Some(local));
    sim.session.set_binary_frame_for_test(100);
    {
        let grid = sim.map.overlay_grid.as_mut().unwrap();
        grid.place_overlay(11, 10, 0, 0);
        grid.cell_mut_for_test(11, 10).wall_owner = Some(enemy);
    }
    let id = sim
        .spawn_object_with_overlay_registry("GAT", "Americans", 10, 10, 0, &rules, &registry)
        .expect("GAT spawns");
    *sim.substrate.entities.gattling_mut(id).unwrap() =
        crate::sim::combat::gattling::GattlingState::from_fields(1, 600, true);
    let control = sim.control_projection();
    assert!(
        sim.cell_attack_rung_admits_with(&control, id, (11, 10), &rules, Some(&registry),),
        "stage-1 Weapon3 can damage the wooden wall"
    );
}
