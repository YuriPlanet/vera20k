use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::DriveCoord;
use crate::sim::movement::{FacingClass, locomotor::LocomotorState};

#[test]
fn paid_walk_matches_original_numeric_facing_and_boundary_vectors() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/walk_paid_step.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 40);
    for row in rows {
        let input = &row["input"];
        let coord = |name: &str| DriveCoord {
            x: input[name][0].as_i64().unwrap() as i32,
            y: input[name][1].as_i64().unwrap() as i32,
            z: input[name][2].as_i64().unwrap() as i32,
        };
        let current = coord("current");
        let mut entity = GameEntity::test_default(
            1,
            "E1",
            "Americans",
            (current.x / 256) as u16,
            (current.y / 256) as u16,
        );
        entity.set_category_for_test(EntityCategory::Infantry);
        entity
            .position
            .set_sub_x_for_test(SimFixed::from_num(current.x % 256));
        entity
            .position
            .set_sub_y_for_test(SimFixed::from_num(current.y % 256));
        entity
            .position
            .set_exact_z_leptons_for_test(Some(current.z));
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
        loco.set_step_head(Some(coord("head")));
        entity.locomotor = Some(loco);
        let mut body = FacingClass::new(
            input["initial_previous"].as_u64().unwrap() as u16,
            input["rot"].as_u64().unwrap() as u8,
        );
        if input["initial_duration"] != 0 {
            body.set(input["initial_facing"].as_u64().unwrap() as u16, 100);
        }
        entity.foot_speed.set_speed_fraction(SimFixed::lit("0.5"));
        entity
            .navigation
            .path_runtime_mut()
            .set_path_blocked_for_test(true);
        let speed = input["speed"].as_i64().unwrap() as i32;
        // The corpus stops before the same-cell SetCoords/SetHeight
        // (`0x0075C20F`, `0x0075C21C`), so it records the proposal's Z. Stand
        // the walker on flat ground at its own height so SetHeight(0) keeps it.
        let level = (current.z / 104) as u8;
        let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            12,
            12,
            (0..12)
                .flat_map(|y| {
                    (0..12).map(move |x| crate::map::resolved_terrain::ResolvedTerrainCell {
                        level,
                        ..crate::map::resolved_terrain::test_flat_cell(x, y)
                    })
                })
                .collect(),
        );
        advance(
            &mut entity,
            false,
            &mut body,
            SimFixed::from_num(speed * 15),
            i32::MAX,
            None,
            None,
            100,
            Some(&terrain),
            None,
        );
        let proposed = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let expected = &row["proposed"];
        assert_eq!(
            [proposed.x, proposed.y, proposed.z],
            [
                expected[0].as_i64().unwrap() as i32,
                expected[1].as_i64().unwrap() as i32,
                expected[2].as_i64().unwrap() as i32
            ],
            "{}",
            input["name"]
        );
        let crosses = (proposed.x / 256, proposed.y / 256) != (current.x / 256, current.y / 256);
        assert_eq!(crosses, row["crosses_cell"].as_bool().unwrap());
        let heading = body.current(100);
        assert_eq!(u64::from(heading), row["facing"].as_u64().unwrap());
        assert_eq!(entity.foot_speed.applied_fraction(), SIM_ONE);
        assert!(!entity.navigation.path_runtime().path_blocked());
    }
}

#[test]
fn idle_walk_scold_tails_match_original_through_ordinary_process() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/foot_scold_latch.json",
    ))
    .unwrap();
    let mut checked = 0;
    for row in corpus["paid_tails"].as_array().unwrap() {
        let initial_speed = match row["case"].as_str().unwrap() {
            "no_head_speed_zero" => SIM_ZERO,
            "no_head_speed_positive" => SimFixed::lit("0.75"),
            _ => continue,
        };
        let mut sim = crate::sim::world::Simulation::new();
        sim.interner = crate::sim::intern::test_interner();
        let mut actor = GameEntity::test_default(1, "E1", "Americans", 9, 10);
        actor.set_category_for_test(EntityCategory::Infantry);
        actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
        if let crate::sim::movement::locomotion::LocomotorRuntimePayload::Walk(state) = actor
            .locomotor
            .as_mut()
            .unwrap()
            .runtime_payload_mut_for_test()
        {
            // Supplied retained byte at the native tail boundary.
            state.set_animation_moving_for_test(true);
        }
        actor.foot_speed.set_speed_fraction(initial_speed);
        actor
            .navigation
            .path_runtime_mut()
            .set_scold_latch_for_test(row["supplied_byte"].as_u64().unwrap() as u8);
        sim.substrate.entities.insert(actor);

        sim.process_ground_locomotor_for_test(1, None, None, None)
            .unwrap();
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            u64::from(actor.navigation.path_runtime().scold_latch_raw()),
            row["final_byte"].as_u64().unwrap(),
            "{row}"
        );
        assert_eq!(
            actor.foot_speed.applied_fraction(),
            SimFixed::from_num(row["speed_fraction"].as_f64().unwrap()),
            "{row}"
        );
        assert_eq!(
            actor.locomotor.as_ref().unwrap().walk_animation_moving(),
            Some(row["motion"] == 1),
            "{row}"
        );
        checked += 1;
    }
    assert_eq!(checked, 6);
}

#[test]
fn same_cell_paid_walk_scold_clear_matches_original_commit_tail() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/foot_scold_latch.json",
    ))
    .unwrap();
    let mut checked = 0;
    for row in corpus["paid_tails"].as_array().unwrap() {
        if row["case"] != "same_cell_commit" {
            continue;
        }
        let mut actor = GameEntity::test_default(1, "E1", "Americans", 9, 10);
        actor.set_category_for_test(EntityCategory::Infantry);
        actor.position.set_sub_x_for_test(SimFixed::from_num(186));
        actor.position.set_sub_y_for_test(SimFixed::from_num(64));
        actor.position.set_exact_z_leptons_for_test(Some(104));
        actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .set_step_head(Some(DriveCoord {
                x: 2544,
                y: 2624,
                z: 104,
            }));
        actor
            .navigation
            .path_runtime_mut()
            .set_scold_latch_for_test(row["supplied_byte"].as_u64().unwrap() as u8);
        let mut body = FacingClass::default();
        advance(
            &mut actor,
            false,
            &mut body,
            SimFixed::from_num(90),
            i32::MAX,
            None,
            None,
            100,
            None,
            None,
        );
        let position = crate::sim::movement::ground_pose::position_world_coord(&actor.position);
        assert_eq!((position.x / 256, position.y / 256), (9, 10));
        assert_eq!(
            u64::from(actor.navigation.path_runtime().scold_latch_raw()),
            row["final_byte"].as_u64().unwrap(),
            "{row}"
        );
        checked += 1;
    }
    assert_eq!(checked, 3);
}

/// The frames a `kind` needs for twelve cells of open ground, straight or
/// diagonal, and the longest distance it covered in one of them.
fn twelve_cells(phobos: bool, kind: &str, diagonal: bool) -> (u32, i32) {
    use crate::rules::ruleset::RuleSet;
    use crate::sim::command::{Command, CommandEnvelope};

    let walk = "Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nStrength=100\nArmor=none";
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nFixtureOnly=1\n[InfantryTypes]\n0=E1\n1=DOG\n[VehicleTypes]\n0=DRON\n1=SLOW\n2=MECH\n\
         [E1]\n{walk}\nSpeed=4\nMovementZone=Infantry\n\
         [DOG]\n{walk}\nSpeed=8\nMovementZone=Infantry\n\
         [DRON]\n{walk}\nSpeed=10\nROT=20\nMovementZone=Normal\n\
         [SLOW]\n{walk}\nSpeed=4\nROT=20\nMovementZone=Normal\n\
         [MECH]\nLocomotor={{55D141B8-DB94-11d1-AC98-006008055BB5}}\nStrength=100\nArmor=none\n\
         Speed=3\nROT=20\nMovementZone=Normal\n",
    )))
    .unwrap();
    rules.set_phobos_for_test(phobos);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    sim.set_input_delay_ticks(0);
    let id = sim
        .spawn_object(kind, "Americans", 8, 10, 64, &rules)
        .unwrap();
    let owner = sim.substrate.entities.get(id).unwrap().owner();
    let tick = sim.session.tick() + 1;
    sim.queue_command(CommandEnvelope::new(
        owner,
        tick,
        Command::Move {
            entity_id: id,
            target_rx: 20,
            target_ry: if diagonal { 22 } else { 10 },
        },
    ));
    let at = |sim: &crate::sim::world::Simulation| {
        crate::sim::movement::ground_pose::position_world_xy(
            &sim.substrate.entities.get(id).unwrap().position,
        )
    };
    let mut longest = 0;
    for frame in 1..2000 {
        let before = at(&sim);
        let commands = sim.take_due_commands();
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        let _ = sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        let after = at(&sim);
        longest = longest.max(crate::util::native_x87::sqrt_approx_length([
            after[0] - before[0],
            after[1] - before[1],
        ]));
        let mover = sim.substrate.entities.get(id).unwrap();
        if mover.position.rx() == 20 && mover.navigation.nav_com().is_none() {
            return (frame, longest);
        }
    }
    panic!("{kind} never arrived");
}

#[test]
fn walkers_arrive_by_their_own_speed_with_phobos() {
    // At 10 leptons a frame the original jumps the last 16 of every cell, a
    // frame early, and at 7 a mech the last 11.
    for (kind, jump, speed) in [("E1", 16, 10), ("SLOW", 16, 10), ("MECH", 11, 7)] {
        let (original, longest) = twelve_cells(false, kind, false);
        assert_eq!(longest, jump, "{kind}");
        let (phobos, longest) = twelve_cells(true, kind, false);
        assert_eq!(longest, speed, "{kind}");
        assert_eq!(phobos - original, 12, "{kind} {original} {phobos}");
    }
    // At 20 and 25 leptons a frame nothing is left to jump.
    for kind in ["DOG", "DRON"] {
        assert_eq!(
            twelve_cells(false, kind, false),
            twelve_cells(true, kind, false),
            "{kind}"
        );
    }
    // Diagonally the last step of a cell happens to end closer to its middle,
    // so only the mech is slower.
    for (kind, original, phobos) in [
        ("E1", 457, 457),
        ("SLOW", 460, 460),
        ("DOG", 241, 241),
        ("DRON", 205, 205),
        ("MECH", 757, 769),
    ] {
        assert_eq!(twelve_cells(false, kind, true).0, original, "{kind}");
        assert_eq!(twelve_cells(true, kind, true).0, phobos, "{kind}");
    }
}

/// The frames a walker at `speed` leptons a frame, at most `limit` of them,
/// needs to arrive at `head` within its cell by its own speed.
fn frames_to_head(speed: i32, limit: i32, crawls: Option<bool>, head: [i32; 2]) -> Option<u32> {
    let adjusted = SimFixed::from_num(speed * 15);
    let mut entity = GameEntity::test_default(1, "E1", "Americans", 10, 10);
    entity.set_category_for_test(EntityCategory::Infantry);
    let at = |offset: i32| 10 * 256 + offset;
    entity.position.put_location(DriveCoord {
        x: at(5),
        y: at(5),
        z: 0,
    });
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
    loco.set_step_head(Some(DriveCoord {
        x: at(head[0]),
        y: at(head[1]),
        z: 0,
    }));
    entity.locomotor = Some(loco);
    entity.foot_speed.set_speed_fraction(SIM_ONE);
    let mut body = FacingClass::default();
    (0..2000).find(|&frame| {
        let now = walk_speed(
            &entity,
            entity.foot_speed.native_applied_fraction(),
            adjusted,
            crawls,
            None,
        );
        let arrived = crate::sim::movement::movement_step::completed_walk_head(
            &entity.position,
            &entity.locomotor,
            Some(now),
        )
        .is_some();
        if !arrived {
            advance(
                &mut entity,
                false,
                &mut body,
                adjusted,
                limit,
                crawls,
                None,
                frame,
                None,
                None,
            );
        }
        arrived
    })
}

#[test]
fn a_crawling_or_paced_walker_still_arrives_by_its_own_speed() {
    for head in [[245, 5], [245, 245], [245, 90], [60, 200], [128, 64]] {
        for speed in 2..=30 {
            for crawls in [None, Some(true), Some(false)] {
                for limit in [i32::MAX, 2, 3, 5, 9] {
                    assert!(
                        frames_to_head(speed, limit, crawls, head).is_some(),
                        "{head:?} speed {speed} limit {limit} crawls {crawls:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn paced_walker_completes_head_at_owner_speed_not_group_limit() {
    // Twenty leptons east of the walker: within one 30-lepton step but well
    // outside a 5-lepton group pace. Phobos compares the head with the owner's
    // GetCurrentSpeed, so group pace must not delay completion.
    let head = [25, 5];
    assert_eq!(frames_to_head(30, i32::MAX, None, head), Some(0));
    assert_eq!(
        frames_to_head(30, 5, None, head),
        Some(0),
        "group pace must not shrink the Walk completion threshold"
    );
}
