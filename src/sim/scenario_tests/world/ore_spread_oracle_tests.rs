//! Original growth-before-spread and spread driver histories through the app's
//! authoritative frame entry. Native bodies/inputs: spatial_oracle/ore_queue.md.
use super::*;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::scenario_tests::ore_growth::queue_oracle_tests::{
    SuppliedFixture, compare_cells, compare_dummy, compare_overlay_state, compare_state, corpus,
    prepare_native_dummy, supplied_fixture,
};
use crate::sim::world::sim_map_services::tick_ore_growth_rungs;
use serde_json::{Value, json};

fn world(
    row: &Value,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    let SuppliedFixture {
        registry,
        rules,
        grid,
        terrain,
        state,
        rng,
        entities,
        occupancy,
        interner,
        trees,
        sources,
    } = supplied_fixture(row);
    let mut sim = crate::sim::world::lifecycle_tests::refinery_dock_world_with_for_test(
        &rules,
        &crate::rules::ini_parser::IniFile::from_str("[Clear]\nBuildable=yes\n"),
        |base| *base = terrain,
    );
    *sim.test_parts_mut().map.overlay_grid = Some(grid);
    *sim.test_parts_mut().ore_growth_state = state;
    *sim.test_parts_mut().scenario_rng = rng;
    *sim.test_parts_mut().substrate.entities = entities;
    *sim.test_parts_mut().substrate.occupancy = occupancy;
    *sim.test_parts_mut().interner = interner;
    intern_rule_type_ids(&mut sim.test_parts_mut().interner, &rules);
    sim.resolve_type_handles(&rules);
    *sim.test_parts_mut().terrain_objects.cell_index_mut_for_test() = trees;
    *sim.test_parts_mut().terrain_objects.spawning_cells_mut_for_test() = sources;
    let input = &row["input"];
    *sim.test_parts_mut().native_unique_ids = Some(
        crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(
            input["scenario_serial"].as_u64().unwrap_or(0) as u32,
        ),
    );
    let width = input["size"][0].as_i64().unwrap() as i32;
    let height = input["size"][1].as_i64().unwrap() as i32;
    sim.set_playfield_bounds_for_test(Some(
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
            width, 0, 0, width, height,
        ),
    ));
    sim.set_playfield_size_height_for_test(Some(height));
    *sim.test_parts_mut().ore_growth_config = OreGrowthConfig::for_test(
        input["grows"] == true,
        input["spreads"] == true,
        input["fast_growth"] == true,
    );
    prepare_native_dummy(sim.test_parts().map.resolved_terrain.as_ref().unwrap());
    (sim, rules, registry)
}

#[test]
fn ore_rung_publishes_native_cell_attributes_before_live_object_turns() {
    let corpus = corpus();
    let row = corpus["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "spread_driver_original_retail_reader_values")
        .unwrap();
    let (mut sim, rules, registry) = world(row);
    let name = row["input"]["name"].as_str().unwrap();
    sim.test_parts_mut().session
        .set_binary_frame_for_test(row["input"]["frame"].as_i64().unwrap() as u32);
    { let __h_0_playfield_bounds = sim.playfield_bounds(); let __h_0_playfield_size_height = sim.playfield_size_height(); let __h_0_object_placement_scope_depth = sim.object_placement_scope_depth(); let __tp = sim.test_parts_owners_mut(); tick_ore_growth_rungs(
        __h_0_playfield_bounds,
        __h_0_playfield_size_height,
        __h_0_object_placement_scope_depth,
        __tp.substrate,
        __tp.interner,
        __tp.terrain_objects,
        &*__tp.ore_growth_config,
        __tp.ore_growth_state,
        &*__tp.session,
        &*__tp.debug_tools,
        __tp.scenario_rng,
        __tp.native_unique_ids,
        __tp.load_objects,
        __tp.lifecycle_test_events,
        __tp.sound_events,
        __tp.lighting_sources,
        __tp.projectiles,
        __tp.waves,
        &*__tp.houses,
        __tp.map,
        __tp.dirty_cells,
        __tp.alpha_shapes,
        &rules,
        Some(&registry),
    ) }
    .unwrap();
    compare_overlay_state(&sim, &row["steps"][0]["state"], name);
    compare_dummy(
        sim.test_parts().map.resolved_terrain.as_ref().unwrap(),
        &row["steps"][0]["state"],
        name,
    );
    compare_cells(
        sim.test_parts().map.overlay_grid.as_ref().unwrap(),
        sim.test_parts().map.resolved_terrain.as_ref().unwrap(),
        &row["cells"],
        name,
    );
    let marked = sim.test_parts().map.overlay_grid.as_ref().unwrap().pending_dirty_cells();
    assert!(
        !marked.is_empty(),
        "inline projection must retain render updates"
    );
    for &(x, y) in marked {
        let cell = sim
            .test_parts().map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(x, y)
            .unwrap();
        assert!(
            sim.test_parts().map
                .path_grid
                .as_ref()
                .unwrap()
                .resolved_cell_is_current(cell, sim.test_parts().map.overlay_grid.as_ref(), false)
        );
    }
}

#[test]
fn app_frames_match_original_ore_driver_histories_and_rng_continuation() {
    let corpus = corpus();
    let rows: Vec<_> = corpus["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            matches!(
                row["input"]["entry"].as_str().unwrap(),
                "spread_driver" | "growth_then_spread_driver"
            )
        })
        .collect();
    assert_eq!(rows.len(), 21, "original driver histories");
    for row in rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let capacity = row["capacity"].as_u64().unwrap() as u32;
        let (mut sim, rules, _) = world(row);
        compare_state(
            &sim.test_parts().ore_growth_state,
            &sim.test_parts().scenario_rng,
            &row["before"],
            capacity,
            name,
        );
        let mut total_draws = 0;
        for (index, step) in row["steps"].as_array().unwrap().iter().enumerate() {
            // Native frame N is consumed before MainTick increments it. Gaps
            // in supplied histories are fixture inputs, not simulated frames.
            let frame = step["frame"].as_i64().unwrap() as u32;
            sim.test_parts_mut().session.set_binary_frame_for_test(frame);
            let (output, draws) = crate::sim::rng::trace_draws(|| {
                sim.advance_app_frame(
                    &[],
                    &rules,
                    67,
                    TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap()
            });
            assert!(output.tick.frame_committed, "{name}: app frame {index}");
            assert_eq!(sim.test_parts().session.binary_frame(), frame.wrapping_add(1));
            total_draws += draws.len();
            assert_eq!(
                json!(draws.len()),
                step["draw_count"],
                "{name}: step {index} draws"
            );
            compare_state(
                &sim.test_parts().ore_growth_state,
                &sim.test_parts().scenario_rng,
                &step["state"],
                capacity,
                &format!("{name}: step {index}"),
            );
            compare_dummy(
                sim.test_parts().map.resolved_terrain.as_ref().unwrap(),
                &step["state"],
                name,
            );
            compare_cells(
                sim.test_parts().map.overlay_grid.as_ref().unwrap(),
                sim.test_parts().map.resolved_terrain.as_ref().unwrap(),
                &step["cells"],
                name,
            );
            assert_eq!(
                json!(sim.test_parts_mut().native_unique_ids.as_ref().unwrap().current_raw()),
                step["state"]["scenario_serial"],
                "{name}: app constructor IDs follow the native ore history",
            );
            assert_eq!(
                sim.test_parts().substrate.pending_delete.overlay_count(),
                0,
                "{name}: app tail drains dead Overlays"
            );
        }
        assert_eq!(json!(total_draws), row["draw_count"], "{name}: total draws");
        let next: Vec<_> = (0..4).map(|_| sim.test_parts_mut().scenario_rng.next_u32()).collect();
        assert_eq!(json!(next), row["next_random"], "{name}: RNG continuation");
    }
}

#[test]
fn app_ore_constructor_terminal_cleanup_matches_original_deferred_drain() {
    let corpus = corpus();
    let rows: Vec<_> = corpus["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["drain_deferred"] == true)
        .collect();
    assert!(!rows.is_empty(), "original deferred-lifecycle controls");
    for row in rows {
        let name = row["input"]["name"].as_str().unwrap();
        let (mut sim, rules, _) = world(row);
        sim.test_parts_mut().session
            .set_binary_frame_for_test(row["input"]["frame"].as_i64().unwrap() as u32);
        let (output, draws) = crate::sim::rng::trace_draws(|| {
            sim.advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap()
        });
        assert!(output.tick.frame_committed, "{name}: admitted app frame");
        compare_overlay_state(&sim, &row["after_drains"][0]["state"], name);
        compare_cells(
            sim.test_parts().map.overlay_grid.as_ref().unwrap(),
            sim.test_parts().map.resolved_terrain.as_ref().unwrap(),
            &row["after_drains"][0]["cells"],
            name,
        );
        assert_eq!(
            json!(draws.len()),
            row["draw_count"],
            "{name}: constructor path RNG"
        );
        let next: Vec<_> = (0..4).map(|_| sim.test_parts_mut().scenario_rng.next_u32()).collect();
        assert_eq!(
            json!(next),
            row["next_random"],
            "{name}: constructor RNG continuation"
        );
    }
}

/// A real aircraft, built and landed by `spawn_object`, keeps the ore rung
/// from spreading ore under it. Its landed Fly reveal sets the cell's 0x40
/// occupation bit, which the spreading Overlay's `OverlayClass::Mark`
/// admission (`CellClass::CheckCellPassability @ 0x004834A0`, Track with both
/// ignores) still refuses. Without the aircraft the same rung spreads there.
#[test]
fn ore_rung_spreads_no_ore_under_a_landed_aircraft() {
    let Some((rules_ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art()
    else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let registry =
        crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&rules_ini, Some(&art_ini));
    let tib01 = registry.id_for_name("TIB01").expect("TIB01");
    // Only these two cells take tiberium, so the east neighbour is the
    // source's one spread target.
    let (source, target) = ((20, 20), (21, 20));
    let target_after_rung = |landed: bool| {
        let mut sim =
            crate::sim::world::lifecycle_tests::refinery_dock_world_with_for_test(&rules, &rules_ini, |terrain| {
                for (rx, ry) in [source, target] {
                    terrain
                        .cell_mut_for_test(rx, ry)
                        .expect("cell")
                        .allows_tiberium = true;
                }
            });
        *sim.test_parts_mut().native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(0));
        let grid = sim.test_parts_mut().map.overlay_grid.as_mut().expect("overlay grid");
        grid.place_overlay(source.0, source.1, tib01, 11);
        let _ = grid.take_dirty_cells();
        let mut state = crate::sim::ore_growth::OreGrowthState::new(33, 33);
        state
            .rebuild_native_tiberium_queues_from_overlays(
                sim.test_parts().map.overlay_grid.as_ref().expect("overlay grid"),
                &registry,
                &rules.tiberium_types,
                sim.test_parts().map.resolved_terrain.as_ref(),
                &std::collections::BTreeSet::new(),
                true,
                true,
                sim.test_parts().session.binary_frame(),
                (32, 32),
            )
            .unwrap();
        *sim.test_parts_mut().ore_growth_state = state;
        *sim.test_parts_mut().ore_growth_config = OreGrowthConfig::for_test(true, true, false);
        if landed {
            sim.spawn_object("ORCA", "Americans", target.0, target.1, 0, &rules)
                .expect("retail ORCA spawns");
            assert_eq!(
                sim.test_parts().substrate
                    .raw_cell_occupation
                    .ground_bits(target.0, target.1)
                    & crate::sim::occupancy::OBJECT_OCCUPATION_BIT,
                crate::sim::occupancy::OBJECT_OCCUPATION_BIT,
                "the aircraft stands landed on the cell"
            );
        }
        { let __h_0_playfield_bounds = sim.playfield_bounds(); let __h_0_playfield_size_height = sim.playfield_size_height(); let __h_0_object_placement_scope_depth = sim.object_placement_scope_depth(); let __tp = sim.test_parts_owners_mut(); tick_ore_growth_rungs(
            __h_0_playfield_bounds,
            __h_0_playfield_size_height,
            __h_0_object_placement_scope_depth,
            __tp.substrate,
            __tp.interner,
            __tp.terrain_objects,
            &*__tp.ore_growth_config,
            __tp.ore_growth_state,
            &*__tp.session,
            &*__tp.debug_tools,
            __tp.scenario_rng,
            __tp.native_unique_ids,
            __tp.load_objects,
            __tp.lifecycle_test_events,
            __tp.sound_events,
            __tp.lighting_sources,
            __tp.projectiles,
            __tp.waves,
            &*__tp.houses,
            __tp.map,
            __tp.dirty_cells,
            __tp.alpha_shapes,
            &rules,
            Some(&registry),
        ) }
        .unwrap();
        sim.test_parts().map
            .overlay_grid
            .as_ref()
            .expect("overlay grid")
            .cell(target.0, target.1)
            .overlay_id
    };

    assert!(
        target_after_rung(false).is_some(),
        "the open control spreads ore onto the cell"
    );
    assert_eq!(
        target_after_rung(true),
        None,
        "no ore under the landed aircraft"
    );
}
