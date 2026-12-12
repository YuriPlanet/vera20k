
/// A human player's Kirov on retail Dustbowl, ordered to attack a
/// computer's Tesla Reactor ten cells away, flies to the reactor's centre
/// and bombs it on the way. Its bomb (BlimpBombP, `Vertical=`) makes
/// Approach_Target's BalloonHover arm (`0x00741599`) take the reactor as
/// the destination; Jumpjet Move_To (`0x0054B43D..0x0054B44B`) then sets
/// the NavCom to the cell under its centre. Before the arm the Kirov
/// stopped some 550 leptons short, at weapon range. A production witness,
/// not a native comparison.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_kirov_flies_over_a_reactor_and_bombs_it() {
    use super::jumpjet_infantry_tests::{retail_dustbowl_rocketeer, retail_frame};
    use crate::sim::command::{Command, CommandEnvelope};

    let (mut scenario, _, x, y) = retail_dustbowl_rocketeer();
    let (kirov, reactor) = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scenario.runtime;
        let kirov = sim
            .spawn_object_with_overlay_registry(
                "ZEP",
                "Americans",
                x + 2,
                y,
                64,
                &resources.rules,
                resources.rules.overlay_registry(),
            )
            .expect("Kirov spawns");
        let reactor = sim
            .spawn_object_with_overlay_registry(
                "NAPOWR",
                "Russians",
                x + 12,
                y - 1,
                0,
                &resources.rules,
                resources.rules.overlay_registry(),
            )
            .expect("reactor spawns");
        sim.resolve_type_handles(&resources.rules);
        (kirov, reactor)
    };
    let sim = &scenario.runtime.simulation;
    let center = |sim: &crate::sim::world::Simulation, id: u64| {
        let (entity, status) = sim.test_parts().substrate.entities.get_with_status(id).unwrap();
        crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            sim.test_parts().map.resolved_terrain.as_ref(),
        )
    };
    let goal = center(sim, reactor);
    let goal_cell = crate::sim::components::NavTargetRef::cell(
        (goal.x / 256) as u16,
        (goal.y / 256) as u16,
    );
    let mut orders = vec![CommandEnvelope::new(
        sim.test_parts().interner.get("Americans").expect("house"),
        sim.test_parts().session.tick() + 1,
        Command::Attack {
            attacker_id: kirov,
            target_id: reactor,
        },
    )];
    let mut closest = i32::MAX;
    let mut destroyed_at = None;
    let mut bombs = std::collections::BTreeMap::new();
    for frame in 0..900u32 {
        retail_frame(&mut scenario, std::mem::take(&mut orders));
        let sim = &scenario.runtime.simulation;
        let entity = sim.test_parts().substrate.entities.get(kirov).expect("Kirov lives");
        if frame == 1 {
            assert_eq!(entity.navigation.nav_com(), Some(goal_cell));
        }
        let at = center(sim, kirov);
        let off = ((at.x - goal.x) as f64).hypot((at.y - goal.y) as f64) as i32;
        if destroyed_at.is_none() {
            closest = closest.min(off);
        }
        if destroyed_at.is_none() && !sim.test_parts().substrate.entities.contains(reactor) {
            destroyed_at = Some((frame, off));
        }
        for (&id, bomb) in sim.test_parts().projectiles.iter() {
            if bomb.source_id() == kirov {
                let here = [bomb.position().x, bomb.position().y];
                bombs.entry(id).or_insert_with(Vec::new).push(here);
            }
        }
    }
    let (frame, off) = destroyed_at.expect("the reactor dies");
    assert!(off < 256, "frame {frame}: {off} leptons from the centre");
    assert!(closest < 256, "{closest}");
    assert!(!bombs.is_empty());
    // Each bomb falls straight down from where it was dropped.
    for track in bombs.values() {
        assert!(track.iter().all(|at| *at == track[0]), "{track:?}");
    }
}

/// A computer's Kirov on Hunt on retail Dustbowl approaches a fixed
/// ground target and drops real bombs, without another combatant changing
/// its target or mission. A production witness, not a native comparison.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_hunting_kirov_flies_at_its_target_and_stays_on_hunt() {
    use super::jumpjet_infantry_tests::{retail_dustbowl_rocketeer, retail_frame};
    use crate::sim::mission::{MissionId, MissionType};

    let (mut scenario, rocketeer, x, y) = retail_dustbowl_rocketeer();
    let (kirov, plant) = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scenario.runtime;
        // The shared flight fixture supplies an armed enemy Rocketeer.
        // Leaving it active lets Hunt pick it while grounded, then drop
        // it when airborne; its return fire can also replace Hunt with
        // Attack. Keep it off-map for this stationary-target witness.
        assert_eq!(
            sim.techno_limbo_with_rules(rocketeer, &resources.rules,),
            crate::sim::world::ConcealOutcome::Concealed,
        );
        let owner = sim.test_parts_mut().interner.intern("Americans");
        let plant_type = resources.rules.object("GAPOWR").unwrap();
        // Both fixture houses already have plants far from the flight.
        // Supply a nearer target inside the same checked level corridor,
        // so 900 frames bounds an approach rather than an arbitrary trek
        // across the whole map after a target change.
        let plant = (x + 1..=x + 7)
            .flat_map(|px| (y - 1..=y).map(move |py| (px, py)))
            .find_map(|(px, py)| {
                crate::sim::build_site::can_place_building_at(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.test_parts().substrate.occupancy,
                    &sim.test_parts().substrate.raw_cell_occupation,
                    &sim.test_parts().substrate.entities,
                    &sim.test_parts().interner,
                    &sim.test_parts().terrain_objects,
                    &sim.test_parts().session,
                    &sim.test_parts().debug_tools,
                    &sim.test_parts().houses,
                    sim.test_parts().map.resolved_terrain.as_ref(),
                    sim.test_parts().map.overlay_grid.as_ref(),
                    &resources.rules,
                    Some(resources.rules.overlay_registry()),
                    plant_type,
                    (px as i16, py as i16),
                    Some(owner),
                    None,
                    None,
                )
                .then(|| sim.spawn_object("GAPOWR", "Americans", px, py, 0, &resources.rules))
                .flatten()
            })
            .expect("a nearby power plant fits the flight corridor");
        let kirov = sim
            .spawn_object_with_overlay_registry(
                "ZEP",
                "Russians",
                x + 12,
                y,
                64,
                &resources.rules,
                resources.rules.overlay_registry(),
            )
            .expect("Kirov spawns");
        sim.resolve_type_handles(&resources.rules);
        let now = sim.test_parts_mut().session.binary_frame();
        sim.substrate_mut_for_test()
            .mission_assign_exact(kirov, MissionId::from_known(MissionType::Hunt), now)
            .unwrap();
        (kirov, plant)
    };
    let center = |sim: &crate::sim::world::Simulation, id: u64| {
        let (entity, status) = sim.test_parts().substrate.entities.get_with_status(id).unwrap();
        crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            sim.test_parts().map.resolved_terrain.as_ref(),
        )
    };
    let goal = center(&scenario.runtime.simulation, plant);
    let initial_health = scenario
        .runtime
        .simulation
        .test_parts()
        .substrate
        .entities
        .health(plant)
        .unwrap()
        .current();
    let mut closest = i32::MAX;
    let mut held_target = false;
    let mut fired = false;
    let mut damaged = false;
    for frame in 0..900u32 {
        retail_frame(&mut scenario, Vec::new());
        let sim = &scenario.runtime.simulation;
        let (_, kirov_hot) = sim
            .test_parts()
            .substrate
            .entities
            .get_with_hot(kirov)
            .expect("Kirov lives");
        assert_eq!(
            kirov_hot.mission().current(),
            MissionId::from_known(MissionType::Hunt),
            "frame {frame}"
        );
        held_target |= sim.test_parts().substrate.entities.attack_target_of(kirov)
            == Some(crate::sim::combat::TargetKind::Entity(plant));
        fired |= sim
            .test_parts()
            .substrate
            .entities
            .rearm_timer(kirov)
            .unwrap()
            .duration()
            > 0;
        let at = center(sim, kirov);
        closest = closest.min(((at.x - goal.x) as f64).hypot((at.y - goal.y) as f64) as i32);
        damaged |= sim
            .test_parts()
            .substrate
            .entities
            .health(plant)
            .is_none_or(|health| health.current() < initial_health);
        if held_target && fired && damaged && closest < 256 {
            return;
        }
    }
    panic!(
        "Hunt did not finish its fixed-target bombing approach: closest={closest}, held_target={held_target}, fired={fired}, damaged={damaged}"
    );
}

/// A player's Floating Disc ordered onto a Rhino tank on retail Dustbowl
/// picks its laser (`DiskLaser`, `Range=7`, not `Vertical=`), so the
/// BalloonHover arm hands Approach on to Foot's (`0x004D5690`), which
/// stops it within the laser's reach instead of over the tank. It stays
/// on Attack and burns the tank from there. A production witness, not a
/// native comparison.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_floating_disc_lasers_a_tank_from_range() {
    use super::jumpjet_infantry_tests::{retail_dustbowl_rocketeer, retail_frame};
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::mission::{MissionId, MissionType};

    let (mut scenario, _, x, y) = retail_dustbowl_rocketeer();
    let (disc, tank) = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scenario.runtime;
        let disc = sim
            .spawn_object_with_overlay_registry(
                "DISK",
                "Americans",
                x + 2,
                y,
                64,
                &resources.rules,
                resources.rules.overlay_registry(),
            )
            .expect("Floating Disc spawns");
        let tank = sim
            .spawn_object_with_overlay_registry(
                "HTNK",
                "Russians",
                x + 12,
                y,
                0,
                &resources.rules,
                resources.rules.overlay_registry(),
            )
            .expect("tank spawns");
        sim.resolve_type_handles(&resources.rules);
        (disc, tank)
    };
    let center = |sim: &crate::sim::world::Simulation, id: u64| {
        let (entity, status) = sim.test_parts().substrate.entities.get_with_status(id).unwrap();
        crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            sim.test_parts().map.resolved_terrain.as_ref(),
        )
    };
    let sim = &scenario.runtime.simulation;
    let strength = sim.test_parts().substrate.entities.health(tank).unwrap().current();
    let mut orders = vec![CommandEnvelope::new(
        sim.test_parts().interner.get("Americans").expect("house"),
        sim.test_parts().session.tick() + 1,
        Command::Attack {
            attacker_id: disc,
            target_id: tank,
        },
    )];
    let mut closest = i32::MAX;
    let mut damaged = false;
    for frame in 0..600u32 {
        retail_frame(&mut scenario, std::mem::take(&mut orders));
        let sim = &scenario.runtime.simulation;
        let Some(target_health) = sim.test_parts().substrate.entities.health(tank) else {
            damaged = true;
            break;
        };
        damaged |= target_health.current() < strength;
        let disc_mission = sim
            .test_parts()
            .substrate
            .entities
            .mission(disc)
            .expect("Disc lives");
        if frame > 0 {
            assert_eq!(
                disc_mission.current(),
                MissionId::from_known(MissionType::Attack),
                "frame {frame}"
            );
        }
        let (at, goal) = (center(sim, disc), center(sim, tank));
        closest = closest.min(((at.x - goal.x) as f64).hypot((at.y - goal.y) as f64) as i32);
    }
    assert!(damaged, "the laser reaches the tank");
    // The laser reaches 7 cells (1792 leptons); over the tank would be
    // under a cell.
    assert!((1024..=1792).contains(&closest), "{closest}");
}

