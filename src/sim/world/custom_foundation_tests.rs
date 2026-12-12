//! Custom foundations through the existing construct/Unlimbo/Mark/restore owners.

use super::Simulation;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use std::collections::BTreeMap;

#[test]
fn custom_foundation_mark_navigation_outline_restore_and_uninit() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for row in crate::rules::foundation::custom_tests::native_rows() {
        let rules = crate::rules::foundation::custom_tests::rules(&row);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x568411);
        rebuild_dynamic_navigation(
            sim.playfield_bounds(),
            &sim.substrate.entities,
            &sim.interner,
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &mut sim.map.structure_navigation_cells,
            sim.map.resolved_terrain.as_ref(),
            sim.map.bridge_state.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        );
        let id = sim
            .spawn_object("CUSTOM_TEST", "Americans", 20, 20, 0, &rules)
            .expect("synthetic custom Building through production Unlimbo");
        let (entity, status) = sim.entities().get_with_status(id).unwrap();
        assert!(status.cell_marked());
        assert_eq!(
            entity.seldom.type_facts.foundation(),
            &rules.object("CUSTOM_TEST").unwrap().foundation
        );
        let occupied: Vec<_> = row["installed"]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .take_while(|p| p[0] != 32767 || p[1] != 32767)
            .map(|p| {
                (
                    (20 + p[0].as_i64().unwrap()) as u16,
                    (20 + p[1].as_i64().unwrap()) as u16,
                )
            })
            .collect();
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
        for y in 18..26 {
            for x in 18..25 {
                assert_eq!(
                    path_grid_snapshot(&sim.map.path_grid)
                        .unwrap()
                        .is_walkable(x, y),
                    !occupied.contains(&(x, y)),
                    "{} cell{x},{y}",
                    row["name"]
                );
                assert_eq!(
                    sim.entities()
                        .get(id)
                        .unwrap()
                        .footprint_contains_cell((x, y)),
                    occupied.contains(&(x, y)),
                    "presentation membership reads the same native occupied cells"
                );
                let present = cell_objects(
                    &sim.substrate.occupancy,
                    &sim.terrain_objects,
                    (x, y),
                    MovementLayer::Ground,
                )
                .any(|member| {
                    matches!(member,
                        crate::sim::occupancy::CellObjectMember::Entity(found) if found == id)
                });
                assert_eq!(present, occupied.contains(&(x, y)));
            }
        }
        // ART Height=3 supplies the original caller's max(Height-1,1)=2.
        // The native witness explicitly provides depth2 to the same Ares hook.
        assert_eq!(
            rules
                .object("CUSTOM_TEST")
                .unwrap()
                .hidden_occupancy
                .occupy_height,
            3
        );
        let expected: BTreeMap<_, _> = row["mark"]["after_add"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    (p[0].as_u64().unwrap() as u16, p[1].as_u64().unwrap() as u16),
                    p[2].as_u64().unwrap() as u32,
                )
            })
            .collect();
        let actual: BTreeMap<_, _> = sim
            .substrate
            .hidden_occupation
            .entries()
            .map(|(x, y, count)| ((x, y), count))
            .collect();
        assert_eq!(actual, expected);

        let terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
        let bytes = GameSnapshot::save(&sim, 0, 0, "custom-foundation.map", 0);
        let mut restored: Simulation = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        install_resolved_terrain_for_new_map(
            &mut restored.terrain_objects,
            &mut restored.houses,
            &mut restored.movement_pass_cache,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            &mut restored.map.real_cell_bridge_flags_0x1180,
            &mut restored.map.dynamic_terrain_cells,
            &mut restored.map.ice_cracks,
            terrain,
        );
        rebuild_dynamic_navigation(
            restored.playfield_bounds(),
            &restored.substrate.entities,
            &restored.interner,
            &mut restored.map.zone_grid,
            &mut restored.map.path_grid,
            &mut restored.map.structure_navigation_cells,
            restored.map.resolved_terrain.as_ref(),
            restored.map.bridge_state.as_ref(),
            restored.map.overlay_grid.as_ref(),
            &rules,
        );
        assert_eq!(
            restored
                .entities()
                .get(id)
                .unwrap()
                .seldom
                .type_facts
                .foundation(),
            &rules.object("CUSTOM_TEST").unwrap().foundation
        );
        for &(x, y) in &occupied {
            assert!(
                !path_grid_snapshot(&restored.map.path_grid)
                    .unwrap()
                    .is_walkable(x, y)
            );
        }
        restored.uninit_with_rules(id, &rules);
        restored.flush_pending_delete();
        rebuild_dynamic_navigation(
            restored.playfield_bounds(),
            &restored.substrate.entities,
            &restored.interner,
            &mut restored.map.zone_grid,
            &mut restored.map.path_grid,
            &mut restored.map.structure_navigation_cells,
            restored.map.resolved_terrain.as_ref(),
            restored.map.bridge_state.as_ref(),
            restored.map.overlay_grid.as_ref(),
            &rules,
        );
        assert!(restored.entities().get(id).is_none());
        assert_eq!(restored.substrate.hidden_occupation.entry_count(), 0);
        for &(x, y) in &occupied {
            assert!(
                path_grid_snapshot(&restored.map.path_grid)
                    .unwrap()
                    .is_walkable(x, y)
            );
            assert!(
                !restored
                    .cell_objects((x, y), MovementLayer::Ground)
                    .any(|member| matches!(member,
                    crate::sim::occupancy::CellObjectMember::Entity(found) if found == id))
            );
        }
    }
}
