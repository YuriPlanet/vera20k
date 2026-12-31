//! Original Foot4DDC40→Object5F6A70 receipts through the shared Rust owner.
//! Supplied scalar/zone fixtures are inputs, not map-loader or flood-fill goldens.

pub(crate) use super::bridge_layer_fixture::{
    assert_dummy, candidate, coord, corpus, install_tube, reset_dummy, terrain, zones,
};
use super::ground_pose;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::world::Simulation;

#[test]
fn native_bridge_fresh_drive_ship_queries_survive_snapshot() {
    let corpus = corpus();
    let rows = corpus["constructor_rows"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    for row in rows {
        let input = &row["input"];
        let context = input["name"].as_str().unwrap();
        let terrain = terrain(input);
        let mut sim = Simulation::new();
        sim.interner = crate::sim::intern::test_interner();
        sim.map.resolved_terrain = Some(terrain.clone());
        let (mut entity, hot) = candidate(input, 1, "DEFENDER");
        // Drive4AF540/Ship69EC50, including base55A6C0, initialize a null
        // retained head. The Rust owner stores that fresh payload lazily.
        if let Some(loco) = entity.locomotor.as_mut() {
            let _ = loco.install_drive_state_for_test(None);
        };
        if let Some(loco) = entity.locomotor.as_mut() {
            let _ = loco.install_ship_state_for_test(None);
        };
        sim.substrate.entities.insert_with_hot_for_test(entity, hot);
        install_tube(&mut sim.substrate.entities, input, 1);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 1, 0, context, 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        restored.rebuild_caches_after_load(
            terrain,
            crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
            &crate::sim::runtime::SimResources::empty().rules,
        );
        for state in [&sim, &restored] {
            let terrain = state.map.resolved_terrain.as_ref().unwrap();
            reset_dummy(terrain, input);
            let navigation = foot_navigation_coordinate(
                &state.substrate.entities,
                state.map.resolved_terrain.as_ref(),
                1,
            )
            .unwrap();
            assert_eq!(navigation, coord(&row["output"]["coordinate"]), "{context}");
            assert_eq!(
                ground_pose::navigation_should_be_on_bridge(
                    &NativeCellQuery::canonical(terrain),
                    navigation,
                    coord(&input["current"]),
                    input["on_bridge"].as_bool().unwrap(),
                    false,
                )
                .unwrap(),
                row["output"]["should_be_on_bridge"].as_bool().unwrap(),
                "{context}: source layer"
            );
            assert_dummy(terrain, &row["output"]["final_dummy"], context);
        }
    }
}

#[test]
fn native_bridge_layers_match_all_416_original_rows() {
    let corpus = corpus();
    let rows = corpus["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 416);
    for row in rows {
        let input = &row["input"];
        let context = format!("{}:{}", input["family"], input["name"]);
        let terrain = terrain(input);
        let cells = NativeCellQuery::canonical(&terrain);
        for prefix in input["prefix_queries"].as_array().unwrap() {
            let xyz = coord(prefix);
            let _ = cells.lookup_world(xyz.x, xyz.y);
        }
        let current = coord(&input["current"]);
        // The two i32 extreme physical inputs are scalar arithmetic witnesses;
        // Position's cell/subcell storage cannot represent those coordinates.
        let navigation = if input["name"]
            .as_str()
            .unwrap()
            .starts_with("signed_extreme_dummy")
        {
            super::foot_coordinate::head_or_current(Some(coord(&input["stored_head"])), current)
        } else {
            let mut sim = Simulation::new();
            sim.map.resolved_terrain = Some(terrain.clone());
            let (entity, hot) = candidate(input, 1, "DEFENDER");
            sim.substrate
                .entities
                .insert_with_hot_for_test(entity, hot);
            install_tube(&mut sim.substrate.entities, input, 1);
            foot_navigation_coordinate(
                &sim.substrate.entities,
                sim.map.resolved_terrain.as_ref(),
                1,
            )
            .unwrap()
        };
        assert_eq!(
            navigation,
            coord(&row["output"]["coordinate"]),
            "{context}: Foot coordinate"
        );
        assert_eq!(
            ground_pose::navigation_should_be_on_bridge(
                &cells,
                navigation,
                current,
                input["on_bridge"].as_bool().unwrap(),
                input["tube"].is_array()
            )
            .unwrap(),
            row["output"]["should_be_on_bridge"].as_bool().unwrap(),
            "{context}: source layer"
        );
        assert_dummy(&terrain, &row["output"]["final_dummy"], &context);
    }
}
