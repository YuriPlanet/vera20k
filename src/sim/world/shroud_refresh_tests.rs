//! Native cache→Notify→virtual discovery consumers on supplied original cells.
use super::*;
use crate::map::entities::EntityCategory;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::make_enemy;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::vision::discovery_corpus;
use crate::sim::vision::{assert_native_cell_history, native_map_cell_fixture};
use crate::sim::world::FrameEffects;
use crate::sim::world::TechnoDiscoveryHistory;
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_map_services::install_playfield_from_map_header;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::util::save_codec;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn pair(v: &Value) -> (u16, u16) {
    (v[0].as_i64().unwrap() as u16, v[1].as_i64().unwrap() as u16)
}

fn fixture(topology: &Value) -> (Simulation, InternedId, InternedId) {
    let mut sim = Simulation::with_seed(31);
    // The native fixture explicitly seeds all three streams with31;
    // production Simulation::with_seed leaves MapGen at its own default.
    sim.mapgen_rng = crate::sim::rng::SimRng::new(31);
    let player = sim.interner.intern("Player");
    let other = sim.interner.intern("Other");
    sim.session.set_current_house_for_test(Some(player));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    for (owner, human) in [(player, true), (other, false)] {
        sim.houses
            .register(HouseState::new(owner, 0, None, human, 0, 10));
        sim.power_states.map_mut_for_test().insert(
            owner,
            crate::sim::power_system::PowerState::settled_for_test(),
        );
    }
    let (fog, terrain) = native_map_cell_fixture(topology, player);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain,
    );
    sim.fog = fog;
    (sim, player, other)
}

fn actor(
    sim: &mut Simulation,
    owner: InternedId,
    cell: (u16, u16),
    offset: (i32, i32),
    category: EntityCategory,
) -> u64 {
    let typ = sim
        .interner
        .intern(if category == EntityCategory::Structure {
            "GTGCAN"
        } else {
            "E1"
        });
    let (mut entity, entity_hot) = GameEntity::new_at_frame_for_test(
        sim.substrate.allocate_stable_id(),
        cell.0,
        cell.1,
        0,
        0,
        owner,
        Health::new(100),
        typ,
        category,
        0,
        0,
        false,
        0,
    );
    entity
        .position
        .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(offset.0));
    entity
        .position
        .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(offset.1));
    // The corpus executes original6F322F before the callback corridor.
    // This is its declared constructor prestate, not an alternative producer.
    entity
        .seldom
        .discovery
        .set_owned_by_current_house_for_test(Some(owner) == sim.session.current_house());
    sim.substrate
        .entities
        .insert_with_hot_for_test(entity, entity_hot)
}

fn put(sim: &mut Simulation, id: u64, cell: (u16, u16), upper: bool) {
    sim.substrate.occupancy.add(
        cell.0,
        cell.1,
        id,
        if upper {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
        None,
        CellListInsertion::from_category(sim.substrate.entities.get(id).unwrap().category()),
    );
    sim.discover_by_player(id, Some(cell), UninitContext::default());
}

fn discovery(sim: &Simulation, id: u64) -> Value {
    let h = sim.substrate.entities.get(id).unwrap().seldom.discovery;
    json!([
        u8::from(h.owned_by_current_house()),
        u8::from(h.discovered_by_current_house()),
        u8::from(h.discovered_by_other_house())
    ])
}

fn rng_hashes(sim: &Simulation) -> Value {
    let hash = |hex: String| {
        let bytes: Vec<_> = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        crate::util::sha256::sha256_hex(&bytes)
    };
    json!({"scenario":hash(sim.scenario_rng.native_state_hex()),"main":hash(sim.main_rng.native_state_hex()),"mapgen":hash(sim.mapgen_rng.native_state_hex())})
}

fn reveal_cell(sim: &mut Simulation, viewer: InternedId, cell: (u16, u16), final_pass: bool) {
    let notification = {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(
            sim.map.resolved_terrain.as_ref().unwrap(),
        );
        sim.fog.reveal_map_cell(
            viewer,
            cell,
            final_pass,
            Some(&cells),
            crate::sim::vision::MapRevealProjection::Transient,
        )
    };
    if let Some(notification) = notification {
        notify_cell_change(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            notification.cell,
            viewer,
            notification.fresh,
            UninitContext::default(),
        );
    }
}

fn conceal_topology(corpus: &Value, input: &Value) -> Value {
    let fixture = &corpus["fixture"];
    let mut allocated = Vec::new();
    for cell in fixture["allocated_cells"].as_array().unwrap() {
        let mut prior = fixture["default_prior"].clone();
        prior["cell"] = cell.clone();
        if let Some(overrides) = input["overrides"].as_array() {
            for change in overrides.iter().filter(|change| change["cell"] == *cell) {
                for (field, value) in change.as_object().unwrap() {
                    prior[field] = value.clone();
                }
            }
        }
        if *cell == json!([4, 4]) {
            if !input["level"].is_null() {
                prior["level"] = input["level"].clone();
            }
            if !input["flags"].is_null() {
                prior["flags"] = input["flags"].clone();
            }
        }
        allocated.push(prior);
    }
    json!({"allocated_cells": allocated,
        "dummy_prior": {"cell": [0,0], "level":0, "counter":1,
                        "gap":0, "alt":0, "flags":0, "cache":[-2,-2]}})
}

fn conceal_expected_after(topology: &Value, row: &Value) -> BTreeMap<(u16, u16), Value> {
    let mut expected: BTreeMap<_, _> = topology["allocated_cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cell| (pair(&cell["cell"]), cell.clone()))
        .collect();
    for phase in ["after_conceal_delta", "after_update_delta"] {
        for delta in row[phase].as_array().unwrap() {
            let cell = (
                delta[0].as_i64().unwrap() as u16,
                delta[1].as_i64().unwrap() as u16,
            );
            expected.insert(
                cell,
                json!({"cell":[cell.0,cell.1], "level":delta[2],
                "counter":delta[3], "gap":delta[4], "alt":delta[5], "flags":delta[6],
                "cache":[delta[7],delta[8]]}),
            );
        }
    }
    expected
}

#[test]
fn native_trigger_conceal_circle_and_immediate_two_pass_sweep_match_original() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_conceal_area.json",
    ))
    .unwrap();
    assert_eq!(corpus["controls"].as_array().unwrap().len(), 13);
    for row in corpus["controls"].as_array().unwrap() {
        let input = &row["input"];
        let topology = conceal_topology(&corpus, input);
        let (mut sim, player, _) = fixture(&topology);
        sim.session.set_binary_frame_for_test(119); // Action101 must not wait for the120 rung.
        install_playfield_from_map_header(
            &mut sim.playfield_bounds,
            &mut sim.playfield_size_height,
            &mut sim.playfield_revision,
            &crate::map::map_file::MapHeader {
                theater: "TEMPERATE".into(),
                fill: "Clear".into(),
                level: 0,
                width: 4,
                height: 4,
                local_left: 0,
                local_top: 0,
                local_width: 4,
                local_height: 4,
            },
        );
        sim.session.install_waypoints(
            &[(
                7,
                crate::map::waypoints::Waypoint {
                    index: 7,
                    rx: 4,
                    ry: 4,
                },
            )]
            .into(),
        );
        let radius = row["radius_reads"].as_array().unwrap().last().unwrap()["value"]
            .as_i64()
            .unwrap();
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
            "[General]\nRevealTriggerRadius={radius}\n"
        )))
        .unwrap();
        if input["latch"] == 1 {
            sim.fog.admit_whole_map_reveal(player);
        }
        assert_eq!(rng_hashes(&sim), row["rng_before"], "{}", input["name"]);
        let ((returned, trace), draws) = crate::sim::rng::trace_draws(|| {
            // Action 101 at waypoint 7, through the production action.
            trace_reveal_calls(|| {
                sim.run_trigger_action_for_test(101, "7", &rules, &mut FrameEffects::default())
            })
        });
        assert_eq!(returned, row["result"] == 1, "{}", input["name"]);
        let expected_walk: Vec<_> = row["conceal_probes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|probe| {
                (
                    probe[0].as_i64().unwrap() as u16,
                    probe[1].as_i64().unwrap() as u16,
                )
            })
            .collect();
        if row["map_calls"].as_array().unwrap().is_empty() {
            assert!(trace.walks.is_empty());
        } else {
            assert_eq!(trace.walks, vec![expected_walk], "{}", input["name"]);
        }
        let notifications: Vec<_> = row["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event[0] == "005865F0")
            .map(|event| {
                (
                    (
                        event[1].as_i64().unwrap() as u16,
                        event[2].as_i64().unwrap() as u16,
                    ),
                    true,
                )
            })
            .collect();
        assert_eq!(trace.notifications, notifications, "{}", input["name"]);
        let expected = conceal_expected_after(&topology, row);
        for state in expected.values() {
            assert_native_cell_history(
                &sim.fog,
                player,
                state,
                sim.map.resolved_terrain.as_ref().unwrap(),
                false,
            );
        }
        assert!(draws.is_empty(), "{}", input["name"]);
        assert_eq!(rng_hashes(&sim), row["rng_after"], "{}", input["name"]);
        let restored: vision::FogState =
            save_codec::deserialize(&save_codec::serialize(&sim.fog).unwrap()).unwrap();
        for state in expected.values() {
            assert_native_cell_history(
                &restored,
                player,
                state,
                sim.map.resolved_terrain.as_ref().unwrap(),
                false,
            );
        }
    }
}

#[test]
fn periodic_conceal_shares_the_full_sweep_and_preserves_viewer_planes() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_conceal_area.json",
    ))
    .unwrap();
    let row = corpus["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "global_pending_outside_local_circle")
        .unwrap();
    let topology = conceal_topology(&corpus, &row["input"]);
    let (mut sim, player, other) = fixture(&topology);
    install_playfield_from_map_header(
        &mut sim.playfield_bounds,
        &mut sim.playfield_size_height,
        &mut sim.playfield_revision,
        &crate::map::map_file::MapHeader {
            theater: "TEMPERATE".into(),
            fill: "Clear".into(),
            level: 0,
            width: 4,
            height: 4,
            local_left: 0,
            local_top: 0,
            local_width: 4,
            local_height: 4,
        },
    );
    let clear = conceal_topology(&corpus, &json!({}));
    let (other_fog, _) = native_map_cell_fixture(&clear, other);
    sim.fog
        .by_owner_mut_for_test()
        .insert(other, other_fog.by_owner()[&other].clone());
    sim.session.set_binary_frame_for_test(119);
    sim.tick_pending_shroud_conceal(UninitContext::default());
    assert!(sim.fog.is_ground_unshrouded(player, 1, 4));
    sim.session.set_binary_frame_for_test(120);
    let (_, calls) =
        trace_reveal_calls(|| sim.tick_pending_shroud_conceal(UninitContext::default()));
    assert!(!sim.fog.is_ground_unshrouded(player, 1, 4));
    assert!(sim.fog.is_ground_unshrouded(other, 1, 4));
    assert_eq!(calls.notifications, vec![((1, 4), true)]);
    assert_eq!(
        sim.fog.by_owner()[&player]
            .map_cell_edge_cache_for_test((1, 4))
            .1,
        0
    );
    // Discovery callbacks are synchronous: the represented House registry,
    // rather than randomized visibility-map storage, orders their effects.
    let mut alternate = row["input"].clone();
    alternate["overrides"][0]["cell"] = json!([7, 5]);
    let (other_fog, _) = native_map_cell_fixture(&conceal_topology(&corpus, &alternate), other);
    let (player_fog, _) = native_map_cell_fixture(&topology, player);
    sim.fog
        .by_owner_mut_for_test()
        .insert(other, other_fog.by_owner()[&other].clone());
    sim.fog
        .by_owner_mut_for_test()
        .insert(player, player_fog.by_owner()[&player].clone());
    sim.houses.reorder_for_test(&[other, player]);
    let (_, ordered) =
        trace_reveal_calls(|| sim.tick_pending_shroud_conceal(UninitContext::default()));
    assert_eq!(ordered.notifications, vec![((7, 5), true), ((1, 4), true)]);
}

#[test]
fn native_trigger_reveal_cell_put_then_discovery_matches_original_owner_histories() {
    let corpus = discovery_corpus();
    for row in corpus["cell_put_controls"].as_array().unwrap() {
        let input = &row["input"];
        let (mut sim, player, other) = fixture(&input["topology"]);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(input["mode"] != 0),
        );
        let owner = if input["foreign"] == true {
            other
        } else {
            player
        };
        let id = actor(
            &mut sim,
            owner,
            (9, 10),
            (192, 64),
            EntityCategory::Infantry,
        );
        sim.discover_techno_for_test(id, owner, UninitContext::default());
        let compare = |sim: &Simulation, expected: &Value| {
            assert_eq!(discovery(sim, id), expected["object"], "{}", input["name"]);
            for (index, owner) in [player, other].into_iter().enumerate() {
                let power = serde_json::to_value(&sim.power_states[&owner]).unwrap();
                assert_eq!(
                    power["power_dirty"],
                    expected["houses"][index]["power_dirty"]
                );
                assert_eq!(
                    power["radar_dirty"],
                    expected["houses"][index]["radar_dirty"]
                );
                assert_eq!(
                    json!(sim.houses[&owner].discovered_by_current_house()),
                    expected["houses"][index]["byte_1f4"]
                );
            }
        };
        compare(&sim, &row["after_entry"]);
        if input["open_before_put"] == true {
            reveal_cell(&mut sim, player, (9, 10), false);
        }
        assert_eq!(rng_hashes(&sim), row["rng_before"]);
        let (_, draws) = crate::sim::rng::trace_draws(|| {
            put(&mut sim, id, (9, 10), false);
            compare(&sim, &row["after_put"]);
            reveal_cell(&mut sim, player, (9, 10), false);
            compare(&sim, &row["after_reveal"]);
            reveal_cell(&mut sim, player, (9, 10), false);
        });
        assert!(draws.is_empty());
        assert_eq!(rng_hashes(&sim), row["rng_after"]);
        assert_native_cell_history(
            &sim.fog,
            player,
            &row["cell"],
            sim.map.resolved_terrain.as_ref().unwrap(),
            false,
        );
        let restored: TechnoDiscoveryHistory = save_codec::deserialize(
            &save_codec::serialize(&sim.substrate.entities.get(id).unwrap().seldom.discovery)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            restored,
            sim.substrate.entities.get(id).unwrap().seldom.discovery
        );
    }
}

#[test]
fn native_trigger_reveal_nearest_resident_and_diagonal_height_consumers_match_original() {
    let corpus = discovery_corpus();
    for row in corpus["nearest_controls"].as_array().unwrap() {
        let input = &row["input"];
        let (mut sim, player, other) = fixture(&input["topology"]);
        let mut actors = BTreeMap::new();
        for input in input["actors"].as_array().unwrap() {
            let offset = &input["offset"];
            let id = actor(
                &mut sim,
                other,
                (9, 10),
                (
                    offset[0].as_i64().unwrap() as i32,
                    offset[1].as_i64().unwrap() as i32,
                ),
                EntityCategory::Infantry,
            );
            put(&mut sim, id, (9, 10), input["upper"] == true);
            actors.insert(input["name"].as_str().unwrap(), id);
        }
        notify_cell_change(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            (9, 10),
            player,
            true,
            UninitContext::default(),
        );
        for expected in row["actors"].as_array().unwrap() {
            assert_eq!(
                discovery(&sim, actors[expected["name"].as_str().unwrap()]),
                expected["discovery"],
                "{}",
                input["name"]
            );
        }
        assert_eq!(rng_hashes(&sim), row["rng_after"]);
    }
    for row in corpus["diagonal_controls"].as_array().unwrap() {
        let input = &row["input"];
        let (mut sim, player, other) = fixture(&input["topology"]);
        let source = if input["source"].is_null() {
            (9, 10)
        } else {
            pair(&input["source"])
        };
        let mut actors = BTreeMap::new();
        for expected in row["actors"].as_array().unwrap() {
            let name = expected["name"].as_str().unwrap();
            let rung = name.strip_prefix("object").unwrap().parse::<i16>().unwrap();
            let cell = (
                (source.0 as i16).wrapping_add(rung) as u16,
                (source.1 as i16).wrapping_add(rung) as u16,
            );
            let id = actor(&mut sim, other, cell, (128, 128), EntityCategory::Infantry);
            put(&mut sim, id, cell, false);
            actors.insert(name, id);
        }
        notify_cell_change(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            source,
            player,
            input["fresh"] != 0,
            UninitContext::default(),
        );
        for expected in row["actors"].as_array().unwrap() {
            assert_eq!(
                discovery(&sim, actors[expected["name"].as_str().unwrap()]),
                expected["discovery"],
                "{}",
                input["name"]
            );
        }
        assert_eq!(rng_hashes(&sim), row["rng_after"]);
        if input["fresh"] == 0 {
            assert!(!sim.dirty_cells.has_radar_visibility());
        }
    }
}

#[test]
fn native_trigger_reveal_canonical_dummy_and_passed_viewer_match_original() {
    let corpus = discovery_corpus();
    let row = &corpus["dummy_controls"];
    let (mut sim, player, _) = fixture(&row["input"]["topology"]);
    assert_eq!(rng_hashes(&sim), row["rng_before"]);
    for history in row["histories"].as_array().unwrap() {
        reveal_cell(
            &mut sim,
            player,
            pair(&history["cell"]),
            history["final"] == 1,
        );
        assert_native_cell_history(
            &sim.fog,
            player,
            &history["dummy"],
            sim.map.resolved_terrain.as_ref().unwrap(),
            true,
        );
        for state in history["states"].as_array().unwrap() {
            assert_native_cell_history(
                &sim.fog,
                player,
                state,
                sim.map.resolved_terrain.as_ref().unwrap(),
                false,
            );
        }
        let restored: crate::sim::vision::FogState =
            save_codec::deserialize(&save_codec::serialize(&sim.fog).unwrap()).unwrap();
        assert_native_cell_history(
            &restored,
            player,
            &history["dummy"],
            sim.map.resolved_terrain.as_ref().unwrap(),
            true,
        );
    }
    assert_eq!(rng_hashes(&sim), row["rng_after"]);
    for row in corpus["viewer_controls"].as_array().unwrap() {
        let (mut sim, player, other) = fixture(&row["input"]["topology"]);
        let id = actor(
            &mut sim,
            other,
            (9, 10),
            (128, 128),
            EntityCategory::Infantry,
        );
        put(&mut sim, id, (9, 10), false);
        let viewer = if row["viewer_current"] == true {
            player
        } else {
            other
        };
        // The direct native MapCell contrast uses one physical map plane.
        // Seed that supplied plane under its passed viewer for this API.
        if viewer != player {
            let plane = sim.fog.by_owner()[&player].clone();
            sim.fog.by_owner_mut_for_test().insert(viewer, plane);
        }
        reveal_cell(&mut sim, viewer, (9, 10), false);
        assert_eq!(discovery(&sim, id), row["discovery"]);
        assert_eq!(rng_hashes(&sim), row["rng_after"]);
    }
}

#[test]
fn native_trigger_reveal_whole_area_histories_match_original_cache_and_residents() {
    let corpus = discovery_corpus();
    for row in corpus["area_histories"].as_array().unwrap() {
        let input = &row["input"];
        let (mut sim, player, other) = fixture(&input["topology"]);
        let mut actors = BTreeMap::new();
        for (name, cell, offset) in [
            ("near", (68, 91), (16, 16)),
            ("far", (68, 91), (192, 192)),
            ("overlap", (69, 91), (64, 64)),
            ("diagonal", (70, 93), (128, 128)),
        ] {
            let id = actor(&mut sim, other, cell, offset, EntityCategory::Infantry);
            put(&mut sim, id, cell, false);
            actors.insert(name, id);
        }
        let config = vision::VisionConfig::new(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            Some((
                input["size"][0].as_i64().unwrap() as i32,
                input["size"][1].as_i64().unwrap() as i32,
            )),
            false,
            Vec::new(),
        );
        for (pass, history) in row["passes"]
            .as_array()
            .unwrap()
            .iter()
            .zip(row["histories"].as_array().unwrap())
        {
            let _ = sim.reveal_area(
                &[player],
                pair(&pass["center"]),
                0,
                pass["radius"].as_u64().unwrap() as u16,
                None,
                pass["final"] == 1,
                &config,
                UninitContext::default(),
                crate::sim::vision::MapRevealProjection::Transient,
                sim.session.current_house(),
            );
            for state in history["states"].as_array().unwrap() {
                assert_native_cell_history(
                    &sim.fog,
                    player,
                    state,
                    sim.map.resolved_terrain.as_ref().unwrap(),
                    false,
                );
            }
        }
        for expected in row["actors"].as_array().unwrap() {
            assert_eq!(
                discovery(&sim, actors[expected["name"].as_str().unwrap()]),
                expected["discovery"]
            );
        }
        assert_eq!(rng_hashes(&sim), row["rng_after"]);
        sim.fog
            .by_owner_mut_for_test()
            .get_mut(&player)
            .unwrap()
            .clear_all_visible();
        for state in row["histories"].as_array().unwrap().last().unwrap()["states"]
            .as_array()
            .unwrap()
        {
            assert_native_cell_history(
                &sim.fog,
                player,
                state,
                sim.map.resolved_terrain.as_ref().unwrap(),
                false,
            );
        }
    }
}

fn discovery_building(sim: &mut Simulation, owner: InternedId, input: &Value) -> u64 {
    let id = actor(sim, owner, (9, 10), (128, 128), EntityCategory::Structure);
    let (entity, mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
    entity
        .building_art
        .set_actually_placed_for_test(input["actually_placed"] == 1);
    let fixture = crate::sim::mission::state::MissionTestFixture {
        current: crate::sim::mission::MissionId::from_raw(
            input["mission"].as_i64().unwrap_or(0) as i32
        ),
        queued: crate::sim::mission::MissionId::from_raw(
            input["queued"].as_i64().unwrap_or(-1) as i32
        ),
        suspended: mission.suspended(),
        movement_bypass_latch: mission.movement_bypass_latch(),
        handler_state: mission.handler_state(),
        mission_start_frame: mission.mission_start_frame(),
        ai_counter: mission.ai_counter(),
        dispatch_timer: mission.dispatch_timer(),
    };
    mission.apply_test_fixture(fixture);
    if let Some(contacts) = input["contacts"].as_array() {
        entity.seldom.radio_contacts.set_capacity(contacts.len());
        for (slot, contact) in contacts.iter().enumerate() {
            if contact != &json!(0) {
                entity.seldom.radio_contacts.set_slot(slot, 99);
            }
        }
    }
    id
}

fn expected_grand_calls(row: &Value, id: u64) -> Vec<(u64, bool)> {
    row["trace"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["pc"] == "00445F80")
        .map(|_| (id, false))
        .collect()
}

#[test]
fn native_trigger_reveal_building_owner_entry_and_virtual_override_match_original() {
    let corpus = discovery_corpus();
    // Already-opened6E4 selects the original Grand_Opening early return,
    // so this comparison bounds the shared virtual admission and discovery
    // rather than supplying a second first-opening implementation.
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[BuildingTypes]\n0=GTGCAN\n[GTGCAN]\nStrength=100\n",
        ))
        .unwrap();
    let mut context = UninitContext::new(&rules);
    for row in corpus["building_placement_controls"].as_array().unwrap() {
        let input = &row["input"];
        let (mut sim, _, owner) = fixture(&input["topology"]);
        if input["player_null"] == true {
            sim.session.set_current_house_for_test(None);
        }
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                input["mode"].as_i64().unwrap_or(0) != 0,
            ),
        );
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_is_human_for_test(input["human"].as_i64().unwrap_or(0) != 0);
        house.set_player_control_for_test(input["player_control"].as_i64().unwrap_or(0) != 0);
        let id = discovery_building(&mut sim, owner, input);
        assert_eq!(rng_hashes(&sim), row["rng_before"]);
        let ((_, calls), draws) = crate::sim::rng::trace_draws(|| {
            crate::sim::building_art::trace_grand_opening_calls(|| {
                sim.with_object_placement_scope(|sim| {
                    sim.with_object_placement_scope(|sim| {
                        sim.discover_building_owner_after_unlimbo(id, context.reborrow());
                    })
                });
            })
        });
        assert_eq!(discovery(&sim, id), row["discovery"], "{}", input["name"]);
        assert_eq!(calls, expected_grand_calls(row, id), "{}", input["name"]);
        assert!(draws.is_empty());
        assert_eq!(rng_hashes(&sim), row["rng_after"]);
    }
    let row = &corpus["building_override"];
    let (mut sim, player, owner) = fixture(&row["input"]["topology"]);
    let id = discovery_building(&mut sim, owner, &row["input"]);
    assert_eq!(rng_hashes(&sim), row["rng_before"]);
    for history in row["histories"].as_array().unwrap() {
        let ((returned, calls), draws) = crate::sim::rng::trace_draws(|| {
            crate::sim::building_art::trace_grand_opening_calls(|| {
                if history["stage"] == "ai_unlimbo_owner" {
                    sim.with_object_placement_scope(|sim| {
                        sim.with_object_placement_scope(|sim| {
                            sim.discover_building_owner_after_unlimbo(id, context.reborrow());
                        })
                    });
                    None
                } else {
                    Some(sim.discover_techno_for_test(id, player, context.reborrow()))
                }
            })
        });
        if let Some(returned) = returned {
            assert_eq!(returned, history["returned"] == 1);
        }
        assert_eq!(discovery(&sim, id), history["discovery"]);
        assert_eq!(
            calls,
            expected_grand_calls(history, id),
            "{}",
            history["stage"]
        );
        assert_eq!(
            json!(u8::from(
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .building_art
                    .actually_placed()
            )),
            history["actually_placed"]
        );
        assert!(draws.is_empty());
    }
    assert_eq!(rng_hashes(&sim), row["rng_after"]);
}

#[test]
fn native_trigger_reveal_all_fifty_five_startup_actions_match_original_empty_resident_footprint() {
    let corpus = discovery_corpus();
    let row = &corpus["full_startup_footprint"];
    let (mut sim, player, _) = fixture(&row["input"]["topology"]);
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[General]\nRevealTriggerRadius=9\nRevealByHeight=yes\n",
        ))
        .unwrap();
    assert_eq!(json!(rules.reveal_trigger_radius()), row["input"]["radius"]);
    let size = &row["input"]["size"];
    install_playfield_from_map_header(
        &mut sim.playfield_bounds,
        &mut sim.playfield_size_height,
        &mut sim.playfield_revision,
        &crate::map::map_file::MapHeader {
            theater: "TEMPERATE".into(),
            fill: "Clear".into(),
            level: 0,
            width: size[0].as_u64().unwrap() as u32,
            height: size[1].as_u64().unwrap() as u32,
            local_left: 0,
            local_top: 0,
            local_width: size[0].as_u64().unwrap() as u32,
            local_height: size[1].as_u64().unwrap() as u32,
        },
    );
    let path = crate::sim::pathfinding::PathGrid::from_resolved_terrain(
        sim.map.resolved_terrain.as_ref().unwrap(),
    );
    install_fixture_path_grid(&mut sim.map.path_grid, Some(&path));
    let controls = row["controls"].as_array().unwrap();
    assert_eq!(controls.len(), 55);
    let waypoints = controls
        .iter()
        .map(|control| {
            let index = control["value"].as_u64().unwrap() as u32;
            let cell = pair(&control["cell"]);
            (
                index,
                crate::map::waypoints::Waypoint {
                    index,
                    rx: cell.0,
                    ry: cell.1,
                },
            )
        })
        .collect();
    sim.session.install_waypoints(&waypoints);
    assert_eq!(rng_hashes(&sim), row["rng_before"]);
    let ((_, calls), draws) = crate::sim::rng::trace_draws(|| {
        trace_reveal_calls(|| {
            for control in controls {
                let returned = trigger_reveal_at_waypoint(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.discovery_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &mut sim.houses,
                    &sim.map.path_grid,
                    sim.map.resolved_terrain.as_ref(),
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    control["value"].as_i64().unwrap() as i32,
                    UninitContext::new(&rules),
                );
                assert_eq!(returned, control["returned"] == 1);
            }
        })
    });
    let passes = row["passes"].as_array().unwrap();
    assert_eq!(calls.walks.len(), passes.len());
    for (actual, expected) in calls.walks.iter().zip(passes) {
        let native: Vec<_> = expected["walk"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .map(|cell| {
                let (x, y) = cell.split_once(',').unwrap();
                (
                    x.parse::<i16>().unwrap() as u16,
                    y.parse::<i16>().unwrap() as u16,
                )
            })
            .collect();
        assert_eq!(
            *actual, native,
            "source{} final{}",
            expected["source"], expected["final"]
        );
    }
    let native: std::collections::BTreeSet<_> = row["admitted_cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(pair)
        .collect();
    assert_eq!(calls.discovery_queries, native);
    assert!(draws.is_empty());
    assert_eq!(rng_hashes(&sim), row["rng_after"]);
    // Source registry order and empty lists are declared fixture inputs.
    // This establishes their geometry/callback reach, not whole native Fill
    // or the later live Tag poll order/resident membership.
    assert!(
        sim.fog.by_owner()[&player]
            .ground_flags_raw()
            .iter()
            .any(|flags| flags & 8 != 0)
    );
}

/// `MapClass::RevealEntireMap @ 0x00577F30` on a map Size: the CellIterator
/// walk (`0x00578350`/`0x00578290`) explores exactly the Size diamond, and
/// each cell's CellChangeNotify runs before the next cell: radar terrain
/// marks in walk order and the discovery of a resident on unseen ground.
#[test]
fn reveal_entire_map_walks_the_size_diamond_and_notifies_each_cell() {
    let mut sim = Simulation::with_seed(31);
    let player = sim.interner.intern("Player");
    let other = sim.interner.intern("Other");
    sim.session.set_current_house_for_test(Some(player));
    // A campaign CellPUT discovers only on unshrouded ground, so the resident
    // stays undiscovered until the walk reaches its cell.
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    for (owner, human) in [(player, true), (other, false)] {
        sim.houses
            .register(HouseState::new(owner, 0, None, human, 0, 10));
    }
    // A Size 6x4 diamond spans rx and ry 1..=9; 10x10 storage ends the walk
    // at the first cell past it, as an allocated map does.
    let (width, height) = (6u32, 4u32);
    let side = (width + height) as u16;
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        crate::map::resolved_terrain::test_grid(
            side,
            side,
            crate::map::resolved_terrain::test_flat_cell,
        ),
    );
    sim.fog = crate::sim::vision::FogState::new(side, side);
    install_playfield_from_map_header(
        &mut sim.playfield_bounds,
        &mut sim.playfield_size_height,
        &mut sim.playfield_revision,
        &crate::map::map_file::MapHeader {
            theater: "TEMPERATE".to_string(),
            fill: "Clear".to_string(),
            level: 0,
            width,
            height,
            local_left: 0,
            local_top: 0,
            local_width: width,
            local_height: height,
        },
    );
    let walk: Vec<(u16, u16)> = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_iterator(width as i32)
        .map(|cell| (cell.rx, cell.ry))
        .collect();
    assert_eq!(walk.len(), 4 * (2 * 6 - 1));
    let resident = actor(
        &mut sim,
        other,
        walk[20],
        (128, 128),
        EntityCategory::Infantry,
    );
    put(&mut sim, resident, walk[20], false);
    assert_eq!(discovery(&sim, resident), json!([0, 0, 0]));
    assert!(sim.dirty_cells.radar().is_empty());

    let ((), calls) = trace_reveal_calls(|| {
        reveal_entire_map(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            Some(player),
            UninitContext::default(),
        )
    });

    for &(rx, ry) in &walk {
        assert!(sim.fog.is_cell_revealed(player, rx, ry), "{rx},{ry}");
    }
    for (rx, ry) in [(0, 0), (9, 0), (0, 9), (9, 9)] {
        assert!(!sim.fog.is_cell_revealed(player, rx, ry), "{rx},{ry}");
    }
    // On flat ground only CellChangeNotify's first diagonal rung, the cell
    // itself, passes the height test.
    assert_eq!(
        calls.discovery_queries,
        walk.iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
    );
    let (_, marks) = sim
        .dirty_cells
        .take_radar_visibility()
        .take_for(Some(player));
    assert!(sim.fog.take_radar_refreshes().contains(&player));
    assert_eq!(marks, walk.iter().copied().collect());
    assert_eq!(discovery(&sim, resident), json!([0, 1, 0]));
}

/// The original no-edge MakeEnemy executes both visitors and the real
/// ReReveal/UpdateReveal methods. Only RTTI/type lookup, anger and map-walk
/// transport are substituted; the corpus does not execute camera production
/// or native cells. The retail flight/deploy test covers those Rust producers.
#[test]
fn no_edge_make_enemy_matches_native_human_source_controls() {
    use crate::sim::superweapon::chronosphere_tests::world_with;
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/shroud_current_sight.json",
    ))
    .unwrap();
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let controls = corpus["alliance_human_controls"].as_array().unwrap();
    assert_eq!(controls.len(), 5);
    for row in controls {
        let (rules, mut sim, player) = world_with(rules.clone(), 64, &[]);
        sim.session.set_current_house_for_test(Some(player));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let computer = sim.interner.get("Russians").unwrap();
        sim.fog = vision::FogState::new(64, 64);
        let id = sim
            .spawn_object("SPYP", "Americans", 40, 40, 0, &rules)
            .unwrap();
        assert!(sim.entities().get(id).unwrap().seldom.sight.is_zero());
        // Supplied native camera cache, before its current position changes.
        sim.refresh_object_sight(
            id,
            &rules,
            6,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(sim.fog.sight_is_latched(id, player));
        let input = &row["inputs"];
        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(id)
            .unwrap();
        entity.position.set_rx_for_test(41);
        entity
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(input["discovered"].as_bool().unwrap());
        status
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(input["limbo"].as_bool().unwrap());
        status.set_in_playfield_for_test(input["in_playfield"].as_bool().unwrap());
        sim.houses
            .get_mut(&player)
            .unwrap()
            .set_multiplay_passive_for_test(input["passive"].as_bool().unwrap());
        let (_, calls) = trace_reveal_calls(|| {
            make_enemy(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &mut sim.house_alliances,
                &mut sim.sound_events,
                &sim.projectiles,
                &*sim.team_script_vm,
                &mut sim.houses,
                &mut sim.reveal_viewers,
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                computer,
                player,
                &rules,
                &mut FrameEffects::default(),
                false,
            );
        });
        assert_eq!(
            u8::from(sim.fog.sight_is_latched(id, player)),
            row["latch"].as_u64().unwrap() as u8,
            "{input}"
        );
        let cache = sim.fog.sight_admission(id, player).unwrap();
        assert_eq!(
            i64::from(cache.radius),
            row["cached_radius"].as_i64().unwrap()
        );
        assert_eq!((cache.origin.0, cache.origin.1), (40, 40));
        let native_area_calls = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event[0] == "area")
            .count();
        assert_eq!(calls.walks.len(), native_area_calls, "{input}");
        assert!(sim.house_alliances.as_map().is_empty());
    }
}

/// The native constructor arms +24B. The first local House tail visits the
/// shared map receiver, including border refresh when ordinary sight is held.
/// Native cell traversal is a recorded boundary; this test runs VERA's cells.
#[test]
fn initial_house_sight_matches_original_update_tail() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::superweapon::chronosphere_tests::world_with;

    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/house_initial_sight.json",
    ))
    .unwrap();
    for row in corpus["cases"].as_array().unwrap() {
        let input = &row["inputs"];
        let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&format!(
                "[General]\nLeptonsPerSightIncrease=2000\n[Clear]\nBuildable=yes\n\
             [{}]\n0=SCOUT\n[SCOUT]\nStrength=100\nSight={}\n\
             Locomotor={{4A582746-9839-11d1-B709-00A024DDAFD1}}\n",
                if input["building"].as_bool().unwrap() {
                    "BuildingTypes"
                } else {
                    "AircraftTypes"
                },
                input["sight"].as_i64().unwrap(),
            )),
            &IniFile::from_str("[SCOUT]\nFoundation=1x1\n"),
        )
        .expect("supplied source rules and art");
        let (rules, mut sim, player) = world_with(rules, 64, &[]);
        sim.fog = vision::FogState::new(64, 64);
        let other = sim.interner.get("Russians").unwrap();
        sim.houses
            .get_mut(&other)
            .unwrap()
            .set_multiplay_passive_for_test(true);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session.set_current_house_for_test(Some(player));
        if !input["pending"].as_bool().unwrap() {
            // Consume the first House visit before the supplied source exists.
            sim.house_rung(&rules, None, false, &mut FrameEffects::default(), None)
                .expect("headless outcome waits complete synchronously");
        }
        let id = sim
            .spawn_object("SCOUT", "Americans", 40, 40, 0, &rules)
            .unwrap_or_else(|| panic!("source placement refused: {input}"));
        refresh_object_sight(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            id,
            &rules,
            6,
            &mut FrameEffects::default(),
        );
        if !input["latched"].as_bool().unwrap() {
            sim.fog.clear_sight_latch(id, player);
        }
        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(id)
            .unwrap();
        entity.position.set_rx_for_test(41);
        entity
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(input["discovered"].as_bool().unwrap());
        status
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(input["limbo"].as_bool().unwrap());
        status.set_in_playfield_for_test(input["in_playfield"].as_bool().unwrap());
        sim.houses
            .get_mut(&player)
            .unwrap()
            .set_multiplay_passive_for_test(input["passive"].as_bool().unwrap());
        if !input["current"].as_bool().unwrap() {
            sim.session.set_current_house_for_test(Some(other));
        }
        if let Some(startup) = row["startup"].as_object() {
            // Actual fresh post-map dispatcher; startup's mobile-only pass
            // must not consume the House's later full pass.
            let roster = crate::map::houses::HouseRoster::default();
            let overlays = crate::rules::overlay_types::OverlayTypeRegistry::empty();
            let (_, calls) = trace_reveal_calls(|| {
                sim.finalize_scenario_post_map(
                    crate::sim::scenario_post_map::ScenarioPostMapInput {
                        map_width: 64,
                        map_height: 64,
                        fill_silos: false,
                        rules: &rules,
                        construction_rules:
                            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
                        overlay_registry: &overlays,
                        house_roster: &roster,
                        skirmish_session: None,
                        campaign_map: None,
                        stage_home_global: None,
                    },
                )
                .unwrap();
            });
            let events = startup["events"].as_array().unwrap();
            assert_eq!(
                calls.walks.len(),
                events.iter().filter(|event| event[0] == "area").count(),
                "startup {input}"
            );
            assert_eq!(
                calls.border_scans.len(),
                events.iter().filter(|event| event[0] == "border").count(),
                "startup {input}"
            );
            assert!(sim.houses[&player].initial_sight_refresh_pending());
        }
        for visit in row["visits"].as_array().unwrap() {
            let (_, calls) = trace_reveal_calls(|| {
                sim.house_rung(&rules, None, false, &mut FrameEffects::default(), None)
                    .expect("headless outcome waits complete synchronously");
            });
            let events = visit["events"].as_array().unwrap();
            assert_eq!(
                calls.walks.len(),
                events.iter().filter(|event| event[0] == "area").count(),
                "{input}"
            );
            assert_eq!(
                calls.border_scans.len(),
                events.iter().filter(|event| event[0] == "border").count(),
                "{input}"
            );
            for (actual, expected) in calls
                .border_scans
                .iter()
                .zip(events.iter().filter(|event| event[0] == "border"))
            {
                assert_eq!(
                    *actual,
                    (
                        (
                            (expected[1][0].as_i64().unwrap() / 256) as u16,
                            (expected[1][1].as_i64().unwrap() / 256) as u16,
                            0
                        ),
                        expected[3].as_i64().unwrap() as i32
                    ),
                    "{input}"
                );
            }
            assert_eq!(
                u8::from(sim.fog.sight_is_latched(id, player)),
                visit["latch"].as_u64().unwrap() as u8,
                "{input}"
            );
            assert_eq!(
                i64::from(sim.fog.sight_admission(id, player).unwrap().radius),
                visit["cached_radius"].as_i64().unwrap(),
                "{input}"
            );
            let cached = sim.fog.sight_admission(id, player).unwrap().origin;
            assert_eq!(
                (
                    i64::from(cached.0) * 256,
                    i64::from(cached.1) * 256,
                    i64::from(cached.2)
                ),
                (
                    visit["cached_coord"][0].as_i64().unwrap(),
                    visit["cached_coord"][1].as_i64().unwrap(),
                    visit["cached_coord"][2].as_i64().unwrap()
                ),
                "{input}"
            );
            assert_eq!(
                sim.houses[&player].initial_sight_refresh_pending(),
                visit["pending"].as_u64().unwrap() != 0,
                "{input}"
            );
        }
    }
}

#[test]
fn initial_house_sight_pending_survives_snapshot_and_current_house_change() {
    use crate::sim::snapshot::GameSnapshot;
    let mut sim = Simulation::new();
    let player = sim.interner.intern("Player");
    let other = sim.interner.intern("Other");
    for owner in [player, other] {
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
    }
    sim.session.set_current_house_for_test(Some(player));
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    for consumed in [false, true] {
        if consumed {
            update_initial_house_sight(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                player,
                UninitContext::default(),
            );
        }
        let before = sim.state_hash();
        let bytes = GameSnapshot::save(&sim, 0, 0, "initial-house-sight", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        assert_eq!(restored.state_hash(), before);
        assert_eq!(
            restored.houses[&player].initial_sight_refresh_pending(),
            !consumed
        );
        assert!(restored.houses[&other].initial_sight_refresh_pending());
        update_initial_house_sight(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.map.path_grid,
            &restored.map.resolved_terrain,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            other,
            UninitContext::default(),
        );
        assert_eq!(
            restored.state_hash(),
            before,
            "nonlocal House cannot consume its flag"
        );
        update_initial_house_sight(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.map.path_grid,
            &restored.map.resolved_terrain,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            player,
            UninitContext::default(),
        );
        if !consumed {
            assert_ne!(restored.state_hash(), before, "pending flag is hashed");
        }
        restored.session.set_current_house_for_test(Some(other));
        update_initial_house_sight(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.map.path_grid,
            &restored.map.resolved_terrain,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            other,
            UninitContext::default(),
        );
        assert!(!restored.houses[&other].initial_sight_refresh_pending());
        let after = restored.state_hash();
        update_initial_house_sight(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.map.path_grid,
            &restored.map.resolved_terrain,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            other,
            UninitContext::default(),
        );
        assert_eq!(restored.state_hash(), after, "repeat is inert");
    }
}

/// `0x005678E0`'s house gate (`0x00567AB0..0x00567B12`) still receives the
/// source's reveal even when it rejects the Owner: the call returns at
/// `0x00567D88` before any cell, so the client's map is entered once and
/// changes nothing (vera20k#3900).
#[test]
fn a_rejected_owner_still_enters_the_client_map_once() {
    use crate::rules::ini_parser::IniFile;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[General]\n[VehicleTypes]\n0=TANK\n[InfantryTypes]\n[BuildingTypes]\n\
         [AircraftTypes]\n[TANK]\nStrength=300\nSight=6\n",
    ))
    .expect("rejected-owner fixture rules");
    let mut sim = Simulation::with_seed(7);
    let player = sim.interner.intern("Player");
    let enemy = sim.interner.intern("Enemy");
    sim.session.set_current_house_for_test(Some(player));
    for (owner, human) in [(player, true), (enemy, false)] {
        sim.houses
            .register(HouseState::new(owner, 0, None, human, 0, 10));
    }
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.fog = crate::sim::vision::FogState::new(32, 32);
    let id = sim
        .spawn_object("TANK", "Enemy", 8, 8, 0, &rules)
        .expect("the computer house's tank");
    let ((), trace) = trace_reveal_calls(|| {
        reveal_uncached_object_sight(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            id,
            false,
            false,
            None,
            UninitContext::new(&rules),
        );
    });
    assert_eq!(trace.map_calls, 1, "the rejected call still happens");
    assert!(trace.notifications.is_empty(), "and writes no cell");
    assert!(
        !sim.fog.is_cell_visible(player, 8, 8),
        "a computer house opens no client map"
    );
}

#[test]
fn ares_regrowth_protects_ground_sight_but_aircraft_run_both_passes() {
    use crate::sim::arena_fixture::{OPEN_PLAYFIELD, clear_ground_ini, rival_arena_with_size};

    let mut rules =
        crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini("[General]\n")).unwrap();
    rules.set_ares_for_test(true);
    for (category, height, distance) in [
        (EntityCategory::Unit, 0, 25),
        (EntityCategory::Aircraft, 0, 1),
        (EntityCategory::Aircraft, 208, 25),
    ] {
        let mut sim = rival_arena_with_size(&rules, 7, 128);
        sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 64,
            ..OPEN_PLAYFIELD
        }));
        sim.set_playfield_size_height_for_test(Some(64));
        sim.fog = crate::sim::vision::FogState::new(128, 128);
        let owner = sim.interner.get("Americans").unwrap();
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.game_options_mut_for_test().fog_of_war = true;
        // Set flight altitude independently of the level ground below it.
        let id = actor(&mut sim, owner, (63, 63), (128, 128), category);
        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(id)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status.set_in_playfield_for_test(true);
        entity.seldom.sight.set_vision_range_for_test(30);
        entity.position.set_exact_z_leptons_for_test(Some(height));
        let cell = (63 + distance, 63);
        sim.fog.reveal_map_cell(
            owner,
            cell,
            false,
            None,
            vision::MapRevealProjection::Transient,
        );
        assert!(sim.fog.begin_fog_regrowth_cell(owner, cell, None));
        assert!(sim.fog.admits_fog_reveal(owner, cell, None));
        let ((), trace) = trace_reveal_calls(|| {
            reveal_uncached_object_sight(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &mut sim.reveal_viewers,
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                false,
                true,
                Some(owner),
                UninitContext::new(&rules),
            );
        });
        let aircraft = category == EntityCategory::Aircraft;
        assert_eq!(trace.walks.len(), if aircraft { 2 } else { 1 });
        for walk in trace.walks {
            assert!(
                walk.contains(&cell),
                "{category:?} at height {height}, {} cells",
                walk.len()
            );
            assert_eq!(walk.len(), if distance == 1 { 9 } else { 2521 });
        }
        assert_eq!(sim.fog.fog_cell_initialized(owner, cell, None), aircraft);
        if !aircraft {
            assert!(trace.notifications.is_empty());
        }
    }
}
