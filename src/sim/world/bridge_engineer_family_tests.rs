use super::*;
use crate::map::resolved_terrain::test_flat_cell;
use crate::rules::ini_parser::IniFile;
use crate::sim::components::DriveCoord;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use serde_json::{Value, json};

#[test]
fn engineer_family_selector_matches_original_boundary_and_dummy() {
    let cases: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/engineer_family_selector.json",
    ))
    .unwrap();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=ENGINEER\n[ENGINEER]\nEngineer=yes\nStrength=75\nSpeed=4\n",
    ))
    .unwrap();
    for case in cases.as_array().unwrap() {
        let input = &case["input"];
        let output = &case["output"];
        let mut terrain = ResolvedTerrainGrid::from_cells(
            16,
            16,
            (0..16)
                .flat_map(|y| {
                    (0..16).map(move |x| {
                        let mut c = test_flat_cell(x, y);
                        c.final_tile_index = 65535;
                        c
                    })
                })
                .collect(),
        );
        terrain.test_set_high_bridge_set_starts(
            None,
            Some(input["wood_base"].as_u64().unwrap() as u16),
        );
        let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(16, 16);
        for row in input["cells"].as_array().unwrap() {
            let x = row[0].as_u64().unwrap() as usize;
            let y = row[1].as_u64().unwrap() as usize;
            let c = &mut terrain.cells_mut_for_test()[y * 16 + x];
            c.final_tile_index = row[2].as_i64().unwrap() as i32;
            overlays.cell_mut_for_test(x as u16, y as u16).overlay_id =
                u8::try_from(row[3].as_i64().unwrap()).ok();
        }
        let allocated: Vec<_> = (8..=12)
            .flat_map(|y| (8..=12).map(move |x| (x, y)))
            .filter(|&(x, y)| json!([x, y]) != input["missing"])
            .collect();
        terrain.test_set_native_allocated_cells(&allocated);
        let mut sim = Simulation::with_seed(31);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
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
        *sim.map.overlay_grid = Some(overlays);
        let engineer = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                10,
                10,
                0,
                10,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        {
            let actor = sim.substrate.entities.get_mut(engineer).unwrap();
            // Original engineer_family_selector.py supplies this complete
            // Location before519C07; constructor/Unlimbo are not its boundary.
            actor.position.put_location(DriveCoord {
                x: 2688,
                y: 2688,
                z: 1040,
            });
            actor.position.set_z_for_test(10);
        }
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .native_cell_identity((1234, -2345));
        let rng = (
            sim.scenario_rng.logical_state(),
            sim.main_rng.logical_state(),
            sim.mapgen_rng.logical_state(),
        );
        let mut live = LivePublication {
            frame_effects: crate::sim::world::FrameEffects::default(),
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
        };
        let (argument, family) = engineer_repair_family(&mut live, engineer).unwrap();
        assert_eq!(json!(argument), output["repair_argument"], "{input}");
        assert_eq!(
            if family == Family::Low { "low" } else { "high" },
            output["family"].as_str().unwrap(),
            "{input}"
        );
        let dummy = live.terrain().shared_cell_dummy().snapshot().coord;
        assert_eq!(
            json!([dummy.0 as i16, dummy.1 as i16]),
            output["dummy_cell"],
            "{input}"
        );
        assert_eq!(
            (
                sim.scenario_rng.logical_state(),
                sim.main_rng.logical_state(),
                sim.mapgen_rng.logical_state()
            ),
            rng
        );
    }
    assert_eq!(cases.as_array().unwrap().len(), 14);
}
