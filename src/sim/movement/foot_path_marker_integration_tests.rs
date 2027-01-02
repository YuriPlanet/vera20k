//! Rust production integration for the existing42ACF0 marker owner.
//! Native marker arithmetic/ordering has its own oracle; this fixture checks
//! that the modern Foot Find_Path core actually consumes those owned marks.
use super::*;
use crate::sim::world::rng_state;

#[test]
fn marked_probe_survives_modern_foot_search_and_mark_restoration() {
    // On empty ground, urgency2 toggles the body-facing probe. A* may pass it
    // at its4x cost, while both native finishing passes must reject it. The
    // unmarked urgency0 route exercises the same producer/consumer corridor.
    // This is a Rust integration contrast, not a native whole-route golden.
    for urgency in [0, 2] {
        let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let start = (13, 15);
        let probe = (14, 15);
        let goal_cell = (17, 15);
        let id = sim
            .spawn_object("MTNK", "Americans", start.0, start.1, 0, &rules)
            .unwrap();
        let frame = sim.session.binary_frame();
        sim.substrate
            .entities
            .body_facing_mut_for_test(id)
            .unwrap()
            .snap(0x4000, frame);
        let goal = DriveCoord::cell(goal_cell.0, goal_cell.1, 0);
        let request = FootPathRequest::track(
            &sim.substrate.entities,
            id,
            goal,
            urgency,
            sim.playfield_bounds(),
        )
        .unwrap();
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
        assert!(
            sim.substrate
                .occupancy
                .contains_entity(start.0, start.1, id)
        );
        assert!(matches!(
            sim.search_foot_path(
                &request,
                goal,
                &rules,
                Some(&registry),
                &mut crate::sim::world::FrameEffects::default()
            ),
            Ok(Ok(()))
        ));
        assert_eq!(
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng
        );
        let (actor, status) = sim.substrate.entities.get_with_status(id).unwrap();
        assert!(status.cell_marked(), "Mark1 must restore the actor");
        assert!(
            sim.substrate
                .occupancy
                .contains_entity(start.0, start.1, id)
        );
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .ground_bits(start.0, start.1)
                & 0x20,
            0x20
        );
        // Find_Path installs the finished route as Foot+5E0 words from the
        // current cell.
        let route = &actor.navigation.path_replay().route_cells();
        assert_eq!(route.first().copied(), Some(start));
        assert_eq!(route.last().copied(), Some(goal_cell));
        if urgency == 0 {
            assert_eq!(route.get(1).copied(), Some(probe));
        } else {
            assert!(
                !route.contains(&probe),
                "search/finishing discarded its owned marker: {route:?}"
            );
        }
        // A later ordinary request must not inherit the temporary overlay.
        if urgency == 2 {
            let next = FootPathRequest::track(
                &sim.substrate.entities,
                id,
                goal,
                0,
                sim.playfield_bounds(),
            )
            .unwrap();
            assert!(matches!(
                sim.search_foot_path(
                    &next,
                    goal,
                    &rules,
                    Some(&registry),
                    &mut crate::sim::world::FrameEffects::default()
                ),
                Ok(Ok(()))
            ));
            let actor = sim.substrate.entities.get(id).unwrap();
            assert_eq!(
                actor.navigation.path_replay().route_cells().get(1).copied(),
                Some(probe)
            );
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng
            );
        }
    }
}

/// A tank that faces an infantryman about to step in front of it plans a
/// detour around his route. With a tree on the faced cell the original never
/// finds him (`0x0042ADD4`), and the tank keeps its straight route.
#[test]
fn a_tank_facing_a_tree_ignores_the_route_of_infantry_stepping_into_it() {
    use crate::sim::components::FootPathQueue;
    const TREE: (u16, u16) = (13, 14);
    for corridor in [true, false] {
        for tree in [false, true] {
            let (mut sim, mut rules, registry) =
                crate::sim::world::entry_test_fixture::fixture_with_rules(
                    "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\nSpeedType=Foot\nMovementZone=Infantry\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
                );
            assert!(rules.general.astar_corridor, "the default pathfinder");
            rules.general.astar_corridor = corridor;
            let tank = sim
                .spawn_object("MTNK", "Americans", 13, 15, 0, &rules)
                .unwrap();
            let infantry = sim
                .spawn_object("E1", "Americans", 12, 14, 0, &rules)
                .unwrap();
            let soldier = sim.substrate.entities.get_mut(infantry).unwrap();
            // East into the tree's cell, then across the tank's lane.
            soldier
                .navigation
                .set_path_replay_for_test(FootPathQueue::for_test(
                    vec![2, 3, 2, 2],
                    0,
                    Some((12, 14)),
                ));
            soldier
                .locomotor
                .as_mut()
                .unwrap()
                .set_step_head(Some(DriveCoord::cell(TREE.0, TREE.1, 0)));
            if tree {
                let name = sim.interner.intern("TREE01");
                sim.terrain_objects.insert_constructed(
                    crate::sim::terrain_object::TerrainObjectState::for_test(
                        99_999, name, TREE.0, TREE.1,
                    ),
                    false,
                );
                sim.terrain_objects.add_to_cell(99_999, TREE);
                // TREE01's TemperateOccupationBits leave infantry room.
                sim.substrate
                    .raw_cell_occupation
                    .mark_ground(TREE.0, TREE.1, 0x10);
            }
            let goal = DriveCoord::cell(17, 15, 0);
            let request = FootPathRequest::track(
                &sim.substrate.entities,
                tank,
                goal,
                1,
                sim.playfield_bounds(),
            )
            .unwrap();
            assert!(matches!(
                sim.search_foot_path(
                    &request,
                    goal,
                    &rules,
                    Some(&registry),
                    &mut crate::sim::world::FrameEffects::default()
                ),
                Ok(Ok(()))
            ));
            let actor = sim.substrate.entities.get(tank).unwrap();
            let route = actor.navigation.path_replay().route_cells();
            assert_eq!(route.last().copied(), Some((17, 15)));
            let straight = [(13, 15), (14, 15), (15, 15), (16, 15), (17, 15)];
            assert_eq!(
                route[..] == straight[..],
                tree,
                "corridor {corridor} tree {tree}: {route:?}"
            );
        }
    }
}
