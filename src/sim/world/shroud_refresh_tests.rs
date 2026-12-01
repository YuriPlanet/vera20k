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
use crate::sim::vision::{assert_native_cell_history, native_map_cell_fixture};
use crate::sim::world::FrameEffects;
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
    *sim.mapgen_rng = crate::sim::rng::SimRng::new(31);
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
    *sim.fog = fog;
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
    let mut entity = GameEntity::new_at_frame_for_test(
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
    sim.substrate.entities.insert(entity)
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
            trace_reveal_calls(|| sim.trigger_conceal_at_waypoint(7, UninitContext::new(&rules)))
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
    *sim.fog = crate::sim::vision::FogState::new(side, side);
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
    assert_eq!(sim.dirty_cells.radar(), walk);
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
        *sim.fog = vision::FogState::new(64, 64);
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
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.position.set_rx_for_test(41);
        entity
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(input["discovered"].as_bool().unwrap());
        entity
            .lifecycle
            .set_in_limbo_for_test(input["limbo"].as_bool().unwrap());
        entity.set_in_playfield(input["in_playfield"].as_bool().unwrap());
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
                &sim.team_script_vm,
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
        *sim.fog = vision::FogState::new(64, 64);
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
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.position.set_rx_for_test(41);
        entity
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(input["discovered"].as_bool().unwrap());
        entity
            .lifecycle
            .set_in_limbo_for_test(input["limbo"].as_bool().unwrap());
        entity.set_in_playfield(input["in_playfield"].as_bool().unwrap());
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
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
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
    *sim.fog = crate::sim::vision::FogState::new(32, 32);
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
