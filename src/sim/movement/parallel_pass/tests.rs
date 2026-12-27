use super::*;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::movement::drive_locomotion::DriveLocomotionRuntime;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::track_process::TrackProgress;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::Simulation;

fn compute_movement_batch(
    view: &ParallelMoveView<'_>,
    candidates: &[MoveCandidate],
) -> MovementScratch {
    let mut batch = MovementScratch::default();
    batch.plan(view, candidates);
    batch
}

fn commit(
    sim: &mut Simulation,
    ares_form: bool,
    candidates: &[MoveCandidate],
    mut plans: MovementScratch,
    rests: &mut u64,
) -> (Vec<bool>, Vec<usize>) {
    let mut candidates = candidates.to_vec();
    let follow_ups_clear = sim.substrate.call_follow_ups.is_empty();
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        ares_form,
        follow_ups_clear,
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut candidates,
    );
    let admitted = candidates
        .iter()
        .map(|candidate| candidate.outcome == Motion::Admitted)
        .collect();
    (admitted, plans.deferred)
}

fn move_view<'a>(
    sim: &'a Simulation,
    rules: &'a RuleSet,
    dummy: &'a SharedCellDummy,
) -> ParallelMoveView<'a> {
    ParallelMoveView {
        spawn_managers: &sim.substrate.spawn_managers,
        miners: &sim.substrate.miners,
        entry: sim.entry_reads(rules),
        playfield_size_height: sim.playfield_size_height(),
        zone_grid: sim.map.zone_grid.as_ref(),
        path_grid: sim.map.path_grid.as_deref(),
        dummy,
        path_batch: sim.path_batch.as_ref(),
        terrain_speed_config: *sim.terrain_speed_config(),
        module_motion_active: false,
        module_path_found_active: false,
        structure_navigation_cells: &sim.map.structure_navigation_cells,
        particle_systems: &sim.substrate.particle_systems,
        air_slots: &sim.substrate.air_slots,
    }
}

#[test]
fn disjoint_motion_matches_serial_in_reverse_slot_order_and_with_holes() {
    let mut sim = Simulation::new();
    let mut candidates = Vec::new();
    let mut plans = Vec::new();
    for id in 1_u64..=2401 {
        let mut actor = GameEntity::test_default(id, "MTNK", "Americans", 10, 10);
        let mut new_pos = actor.position;
        new_pos.put_location(DriveCoord {
            x: 10 * 256 + 1 + (id % 240) as i32,
            y: 10 * 256 + 128,
            z: 0,
        });
        let new_facing = FacingClass::new(id as u16, 5);
        let update = match id % 4 {
            0 => PureMove::NoOp,
            1 => {
                actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
                PureMove::WalkSameCell {
                    new_pos,
                    new_facing,
                }
            }
            2 => {
                let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
                loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()));
                actor.locomotor = Some(loco);
                PureMove::Track {
                    start: None,
                    step: Box::new(TrackStep {
                        family: TrackFamily::Drive,
                        slope: None,
                        new_pos,
                        new_facing,
                        new_target: None,
                        new_applied_bits: None,
                        new_progress: TrackProgress::for_test(0, 3, false, 0),
                        moved_steps: 1,
                        unmark_start: None,
                        unmark_handoff: None,
                        crossing: None,
                    }),
                }
            }
            _ => PureMove::BlockedWait { defer_path: None },
        };
        sim.substrate.entities.insert(actor);
        let slot = sim.substrate.entities.slot_of(id).unwrap();
        candidates.push(MoveCandidate::new(id, slot, false));
        plans.push(MovePlan::Pure { slot, update });
    }
    candidates.reverse();
    plans.reverse();
    let mut packed = MovementScratch::pack(&plans);
    let mut local_count = 0usize;
    let mut tracks = 0;
    let mut page_steps = 0u32;
    for (page_idx, page) in packed.pages().iter().enumerate() {
        assert!(
            page.ordered.is_empty(),
            "no world-touching ordered plans expected"
        );
        for step in &page.local {
            if let stream::GroundUpdate::Track(step) = step {
                tracks += 1;
                page_steps += step.moved_steps;
            }
        }
        let base = page_idx * WIDTH;
        for &action in &page.actions {
            match action {
                Action::Local(offset, _) => {
                    let candidate = candidates[base + usize::from(offset)];
                    assert!(matches!(candidate.id % 4, 1 | 2));
                    local_count += 1;
                }
                _ => panic!("unexpected non-local action in compacted page"),
            }
        }
    }
    assert_eq!(local_count, 1201);
    assert_eq!(tracks, 600);
    assert_eq!(page_steps, 600);
    let dummy = crate::sim::world::effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
    );
    for n in [WIDTH + 1, 0, candidates.len()] {
        packed.build_into(&candidates[..n], &dummy, |_| {
            Decision::Ordered(MovePlan::NotAdmitted)
        });
        assert_eq!(packed.pages().len(), n.div_ceil(WIDTH));
        assert!(
            packed
                .pages()
                .iter()
                .all(|page| page.local.is_empty() && page.ordered.is_empty())
        );
        assert_eq!(
            packed
                .pages()
                .iter()
                .map(|page| page.actions.len())
                .sum::<usize>(),
            n
        );
    }
    let run = |sim: &mut Simulation, chunk| {
        sim.substrate.entities.begin_pass();
        let mut rests = 0;
        for (ids, updates) in candidates.chunks(chunk).zip(plans.chunks(chunk)) {
            let (admitted, deferred) =
                commit(sim, false, ids, MovementScratch::pack(updates), &mut rests);
            assert!(deferred.is_empty() && admitted.iter().all(|&ok| ok));
        }
        for candidate in &candidates {
            assert_eq!(
                sim.substrate.entities.written_this_pass(candidate.id),
                matches!(candidate.id % 4, 1 | 2)
            );
        }
        crate::util::save_codec::serialize(&sim.substrate.entities).unwrap()
    };
    let serial = run(&mut sim.clone(), 193);
    let parallel = run(&mut sim, candidates.len());
    assert!(
        parallel == serial,
        "all pose, path and facing fields must agree"
    );
}

#[test]
fn track_fresh_accept_marks_handoff_and_head_on_two_node_turn() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nROT=10\n\
         SpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xA1);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("tank");
    {
        let (entity, body_facing) = sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
        // Facing East (dir 2 -> 0x4000), queued East (2) then North (0):
        // 2-node turning track passing through corner (11, 10) to head (11, 9).
        body_facing.snap(0x4000, sim.session.binary_frame());
        entity
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![2, 0]);
        entity.locomotor = Some({
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
            loco.install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default()
                    .with_destination_for_test(Some(DriveCoord::cell(11, 9, 0))),
            ));
            loco
        });
    }
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = {
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = move_view(&sim, &rules, &dummy);
        compute_movement_batch(&view, &candidates)
    };
    let (h_at, h_layer) = match plans.ordered_for_test(0) {
        MovePlan::Pure {
            update: PureMove::Track {
                start: Some(plan), ..
            },
            ..
        } if plan.handoff_plane.is_some() => {
            assert_eq!(plan.accepted_cell, (11, 9));
            plan.handoff_plane.unwrap()
        }
        other => panic!("expected 2-node first track step with handoff, got {other:?}"),
    };
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    assert_ne!(
        sim.substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Real(h_at.0, h_at.1), h_layer)
            & VEHICLE_OCCUPATION_BIT,
        0,
        "2-node first track step must mark RawTrack handoff cell {h_at:?}"
    );
    assert_ne!(
        sim.substrate.raw_cell_occupation.ground_bits(11, 9) & VEHICLE_OCCUPATION_BIT,
        0,
        "2-node first track step must mark accepted head cell (11, 9)"
    );
}

#[test]
fn track_residual_clears_on_post_gate_tails_and_preserves_on_pre_gate_tail() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nROT=5\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xA2);
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("tank");
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];

    let seed_residual = |sim: &mut Simulation, residual: i32| {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(
            DriveLocomotionRuntime::default()
                .with_track_for_test(TrackProgress::for_test(-1, 0, false, residual)),
        ));
        entity.locomotor = Some(loco);
    };
    let current_residual = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .track_progress(TrackFamily::Drive)
            .unwrap()
            .residual()
    };

    let tail = |stop: TrackStop| stop.pose(TrackFamily::Drive, None, None, true, false);
    seed_residual(&mut sim, 19);
    let plans = MovementScratch::pack(&[MovePlan::Pure {
        slot,
        update: tail(TrackStop::Idle),
    }]);
    let mut rests = 0;
    let _ = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(current_residual(&sim), 19);

    // After the gate a route wait, a door, a turn and a blockage spend residual distance.
    let fresh = |turn| {
        tail(TrackStop::Fresh {
            bridge_mismatch: false,
            install_batched_path: false,
            turn,
        })
    };
    let post_gate_updates = [
        &tail(TrackStop::Waiting(None)),
        &fresh(None),
        &fresh(Some(0x4000)),
        &PureMove::TrackBlockedCode2 {
            family: TrackFamily::Drive,
            slope: None,
            latch: None,
            bridge_mismatch: false,
            route: BlockedRoute::default(),
        },
    ];
    for update in post_gate_updates {
        seed_residual(&mut sim, 23);
        let plans = MovementScratch::pack(&[MovePlan::Pure {
            slot,
            update: update.clone(),
        }]);
        let _ = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
        assert_eq!(
            current_residual(&sim),
            0,
            "failed to clear residual for {update:?}"
        );
    }
}

#[test]
fn fresh_claim_conflicts_wait_for_the_ordered_visit() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n\
         [MTNK]\nStrength=300\nSpeed=6\n[E1]\nStrength=125\nSpeed=4\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xA3);
    let t1 = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("t1");
    let t2 = sim
        .spawn_object("MTNK", "Americans", 12, 10, 0, &rules)
        .expect("t2");
    let i1 = sim
        .spawn_object("E1", "Americans", 15, 10, 0, &rules)
        .expect("i1");
    let i2 = sim
        .spawn_object("E1", "Russians", 17, 10, 0, &rules)
        .expect("i2");
    let s1 = sim.substrate.entities.get_in_hot_slot(t1).unwrap().0;
    let s2 = sim.substrate.entities.get_in_hot_slot(t2).unwrap().0;
    let si1 = sim.substrate.entities.get_in_hot_slot(i1).unwrap().0;
    let si2 = sim.substrate.entities.get_in_hot_slot(i2).unwrap().0;
    let owner1 = sim.substrate.entities.get(i1).unwrap().owner();
    let owner2 = sim.substrate.entities.get(i2).unwrap().owner();

    let target_head = DriveCoord::cell(11, 10, 0);
    let base_tank = PureMove::Track {
        start: Some(TrackStart {
            latch: None,
            bridge_mismatch: false,
            drive_straight: true,
            accepted_head: target_head,
            accepted_cell: (11, 10),
            claim_plane: ((11, 10), MovementLayer::Ground),
            handoff_plane: None,
            corner_cell: None,
            consumed: 1,
            install_batched_path: false,
        }),
        step: Box::new(TrackStep {
            family: TrackFamily::Drive,
            slope: None,
            new_target: Some(NativeF64Bits::ONE),
            new_applied_bits: None,
            new_progress: TrackProgress::for_test(0, 0, false, 0),
            new_pos: sim.substrate.entities.get(t1).unwrap().position,
            new_facing: sim.substrate.entities.body_facing(t1).unwrap(),
            moved_steps: 0,
            unmark_start: None,
            unmark_handoff: None,
            crossing: None,
        }),
    };
    let candidates = [
        MoveCandidate::new(t1, s1, false),
        MoveCandidate::new(t2, s2, false),
        MoveCandidate::new(i1, si1, false),
        MoveCandidate::new(i2, si2, false),
    ];
    let plans = MovementScratch::pack(&[
        MovePlan::Pure {
            slot: s1,
            update: base_tank.clone(),
        },
        MovePlan::Pure {
            slot: s2,
            update: base_tank,
        },
        MovePlan::Pure {
            slot: si1,
            update: PureMove::WalkFreshAccept {
                bridge_mismatch: false,
                clear_cell: (15, 10),
                clear_layer: MovementLayer::Ground,
                clear_mask: 0x01,
                head: DriveCoord::cell(16, 10, 0),
                head_cell: (16, 10),
                head_layer: MovementLayer::Ground,
                subcell_mask: 0x02,
                owner: owner1,
                install_batched_path: false,
            },
        },
        MovePlan::Pure {
            slot: si2,
            update: PureMove::WalkFreshAccept {
                bridge_mismatch: false,
                clear_cell: (17, 10),
                clear_layer: MovementLayer::Ground,
                clear_mask: 0x01,
                head: DriveCoord::cell(16, 10, 0),
                head_cell: (16, 10),
                head_layer: MovementLayer::Ground,
                subcell_mask: 0x04,
                owner: owner2,
                install_batched_path: false,
            },
        },
    ]);
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true, false, true, false]);
    assert_eq!(deferred, vec![1, 3]);
}

#[test]
fn compute_one_mover_rejects_frozen_and_dying_candidates() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xA4);
    let frozen_id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("frozen");
    let dying_id = sim
        .spawn_object("MTNK", "Americans", 12, 10, 0, &rules)
        .expect("dying");
    sim.substrate
        .entities
        .status_mut_for_test(frozen_id)
        .unwrap()
        .set_warped_out_for_test(true);
    sim.substrate
        .entities
        .status_mut_for_test(dying_id)
        .unwrap()
        .death_mut_for_test()
        .begin();
    let s_frozen = sim.substrate.entities.get_in_hot_slot(frozen_id).unwrap().0;
    let s_dying = sim.substrate.entities.get_in_hot_slot(dying_id).unwrap().0;
    let candidates = [
        MoveCandidate::new(frozen_id, s_frozen, false),
        MoveCandidate::new(dying_id, s_dying, false),
    ];
    let dummy = crate::sim::world::effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
    );
    let view = move_view(&sim, &rules, &dummy);
    let plans = compute_movement_batch(&view, &candidates);
    assert!(matches!(plans.ordered_for_test(0), MovePlan::NotAdmitted));
    assert!(matches!(plans.ordered_for_test(1), MovePlan::NotAdmitted));
}

#[test]
fn track_recalc_clean_cache_hits_and_invalidates_per_cell_and_on_terrain_write() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xA5);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    let cell_a = (10u16, 10u16);
    let cell_b = (11u16, 10u16);
    let (idx_a, idx_b) = {
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        (
            terrain
                .native_fixed_cell_index(cell_a.0 as i16, cell_a.1 as i16)
                .unwrap(),
            terrain
                .native_fixed_cell_index(cell_b.0 as i16, cell_b.1 as i16)
                .unwrap(),
        )
    };
    let ov_a = sim
        .map
        .overlay_grid
        .as_ref()
        .unwrap()
        .finalized_map_cell(cell_a.0, cell_a.1)
        .unwrap();
    let ov_b = sim
        .map
        .overlay_grid
        .as_ref()
        .unwrap()
        .finalized_map_cell(cell_b.0, cell_b.1)
        .unwrap();
    let stamp = crate::sim::world::track_recalc_stamp(
        sim.playfield_bounds(),
        sim.map.resolved_terrain.as_ref().unwrap(),
    );
    assert!(
        !sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .is_track_recalc_clean(stamp, idx_a, ov_a)
    );
    {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        terrain.mark_track_recalc_clean(stamp, idx_a, ov_a);
        terrain.mark_track_recalc_clean(stamp, idx_b, ov_b);
    }
    assert!(
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .is_track_recalc_clean(stamp, idx_a, ov_a)
    );
    assert!(
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .is_track_recalc_clean(stamp, idx_b, ov_b)
    );
    // Writing overlay on cell_a dirties ONLY cell_a; cell_b stays clean!
    sim.map
        .overlay_grid
        .as_mut()
        .unwrap()
        .write_finalized_map_cell(
            cell_a.0,
            cell_a.1,
            crate::map::authored_overlay::FinalizedOverlayCell::from_parts(0, 1),
        );
    let ov_a_dirty = sim
        .map
        .overlay_grid
        .as_ref()
        .unwrap()
        .finalized_map_cell(cell_a.0, cell_a.1)
        .unwrap();
    assert!(
        !sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .is_track_recalc_clean(stamp, idx_a, ov_a_dirty),
        "overlay write on cell_a must invalidate cell_a"
    );
    assert!(
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .is_track_recalc_clean(stamp, idx_b, ov_b),
        "overlay write on cell_a must NOT invalidate untouched cell_b"
    );
    // Mutating terrain bumps terrain_writes and invalidates the global stamp.
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .set_terrain_object_occupation((5, 5), Some(1));
    let stamp_after_terrain = crate::sim::world::track_recalc_stamp(
        sim.playfield_bounds(),
        sim.map.resolved_terrain.as_ref().unwrap(),
    );
    assert_ne!(stamp, stamp_after_terrain);
    assert!(
        !sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .is_track_recalc_clean(stamp_after_terrain, idx_b, ov_b),
        "terrain write must invalidate global stamp"
    );
}

#[test]
fn track_turn_completed_runs_pure_and_defers_if_cell_becomes_occupied() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\n\
         [VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n\
         [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [E1]\nStrength=125\nSpeed=4\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xA6);
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("tank");
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()));
        loco.store_track_turn_latched(TrackFamily::Drive, true);
        entity.locomotor = Some(loco);
    }
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = {
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = move_view(&sim, &rules, &dummy);
        compute_movement_batch(&view, &candidates)
    };
    assert!(
        matches!(
            plans.ordered_for_test(0),
            MovePlan::Pure {
                update: PureMove::TrackTail {
                    latch: Some(false),
                    ..
                },
                ..
            }
        ),
        "turn completion in empty cell must produce Pure TrackTail(latch=Some(false)), got {:?}",
        plans.ordered_for_test(0)
    );
    // Simulate another mover entering (10, 10) earlier in the same commit batch.
    let intruder = sim
        .spawn_object("E1", "Russians", 11, 10, 0, &rules)
        .expect("intruder");
    sim.substrate.occupancy.add_with_slot(
        10,
        10,
        intruder,
        None,
        MovementLayer::Ground,
        Some(0),
        CellListInsertion::PrependNonBuilding,
    );
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![false]);
    assert_eq!(
        deferred,
        vec![0],
        "turn completion must defer if another occupant entered its cell before commit"
    );
}

#[test]
fn turn_completed_cell_occupant_defers_only_when_crushable() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\n\
         [VehicleTypes]\n0=MTNK\n1=BLOCK\n[InfantryTypes]\n0=E1\n\
         [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\nCrusher=yes\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [BLOCK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [E1]\nStrength=125\nSpeed=4\nCrushable=yes\n",
    ))
    .unwrap();
    let plans_with_occupant = |occupant_kind: &str, seed: u64| {
        let mut sim = rival_arena(&rules, seed);
        let tank = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("tank");
        {
            let entity = sim.substrate.entities.get_mut(tank).unwrap();
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
            loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()));
            loco.store_track_turn_latched(TrackFamily::Drive, true);
            entity.locomotor = Some(loco);
        }
        let occupant = sim
            .spawn_object(occupant_kind, "Russians", 11, 10, 0, &rules)
            .expect("occupant");
        sim.substrate
            .entities
            .get_mut(occupant)
            .unwrap()
            .position
            .put_location(DriveCoord::cell(10, 10, 0));
        sim.substrate.occupancy.add_with_slot(
            10,
            10,
            occupant,
            None,
            MovementLayer::Ground,
            Some(0),
            CellListInsertion::PrependNonBuilding,
        );
        let slot = sim.substrate.entities.get_in_hot_slot(tank).unwrap().0;
        let candidates = [MoveCandidate::new(tank, slot, false)];
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = move_view(&sim, &rules, &dummy);
        let plans = compute_movement_batch(&view, &candidates);
        plans.ordered_for_test(0)
    };
    assert!(
        matches!(
            plans_with_occupant("BLOCK", 0xA8),
            MovePlan::Pure {
                update: PureMove::TrackTail {
                    latch: Some(false),
                    ..
                },
                ..
            }
        ),
        "a non-crushable occupant must not defer the completed turn"
    );
    assert!(
        !matches!(plans_with_occupant("E1", 0xA9), MovePlan::Pure { .. }),
        "a crushable occupant must keep the completed turn on the serial path"
    );
}

#[test]
fn walk_cross_cell_commits_occupancy_pure_when_cells_clean() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nSpeed=6\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xA7);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    let id = sim
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .expect("infantry");
    for cell in [(10, 10), (11, 10)] {
        crate::sim::world::recalculate_track_cell(
            sim.playfield_bounds(),
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,
            &mut sim.map.overlay_grid,
            cell,
            Some(rules.overlay_registry()),
        );
    }
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        // Place near the east edge of cell (10, 10) heading into (11, 10).
        entity.position.put_location(DriveCoord {
            x: 10 * 256 + 250,
            y: 10 * 256 + 128,
            z: 0,
        });
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
        loco.set_walk_destination(Some(DriveCoord::cell(12, 10, 0)));
        loco.set_step_head(Some(DriveCoord::cell(11, 10, 0)));
        entity.locomotor = Some(loco);
    }
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = {
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = move_view(&sim, &rules, &dummy);
        compute_movement_batch(&view, &candidates)
    };
    assert!(
        matches!(
            plans.ordered_for_test(0),
            MovePlan::Pure {
                update: PureMove::WalkCrossCell {
                    old_cell: (10, 10),
                    new_cell: (11, 10),
                    ..
                },
                ..
            }
        ),
        "clean infantry cell crossing must run pure, got {:?}",
        plans.ordered_for_test(0)
    );
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    assert!(
        sim.substrate.occupancy.get(10, 10).is_none_or(|l| l
            .iter_layer(MovementLayer::Ground)
            .all(|o| o.entity_id != id)),
        "WalkCrossCell must unlink old cell (10, 10)"
    );
    assert!(
        sim.substrate.occupancy.get(11, 10).is_some_and(|l| l
            .iter_layer(MovementLayer::Ground)
            .any(|o| o.entity_id == id)),
        "WalkCrossCell must link new cell (11, 10)"
    );
    let pos = &sim.substrate.entities.get(id).unwrap().position;
    assert_eq!((pos.rx(), pos.ry()), (11, 10));
}

#[test]
fn batched_ready_route_consumed_pure_on_no_queue_track() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xA8);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("tank");
    crate::sim::world::recalculate_track_cell(
        sim.playfield_bounds(),
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        (10, 10),
        Some(rules.overlay_registry()),
    );
    {
        let (entity, body_facing) = sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
        body_facing.snap(0x4000, sim.session.binary_frame());
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 13, ry: 10 }));
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(
            DriveLocomotionRuntime::default()
                .with_destination_for_test(Some(DriveCoord::cell(13, 10, 0))),
        ));
        entity.locomotor = Some(loco);
    }
    super::super::path_batch::batch_path_searches(&mut sim.path_batch);
    super::super::path_batch::register_deferred_path_search(
        &mut sim.path_batch,
        id,
        WaitingRequest::NoQueue,
    );
    sim.answer_batched_work(&rules, None);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = {
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = move_view(&sim, &rules, &dummy);
        compute_movement_batch(&view, &candidates)
    };
    assert!(
        matches!(
            plans.ordered_for_test(0),
            MovePlan::Pure {
                update: PureMove::Track {start:Some(plan),..},
                ..
            } if plan.install_batched_path && plan.accepted_cell == (11, 10)
        ),
        "ready no-queue batched route must be consumed in parallel, got {:?}",
        plans.ordered_for_test(0)
    );
    assert!(
        std::mem::size_of::<MovePlan>() <= 96,
        "MovePlan size regressed to {} bytes",
        std::mem::size_of::<MovePlan>()
    );
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    assert_ne!(
        sim.substrate.raw_cell_occupation.ground_bits(11, 10) & VEHICLE_OCCUPATION_BIT,
        0,
        "pure batched-route first track step must mark (11, 10)"
    );
    assert!(
        !sim.substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .path_replay()
            .first_direction()
            .is_none(),
        "installed batched route must populate remaining directions"
    );
}

#[test]
fn track_blocked_code2_route_clears_residual_and_defers_tube_head() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xA9);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("tank");
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(
            DriveLocomotionRuntime::default()
                .with_track_for_test(TrackProgress::for_test(5, 0, false, 31))
                .with_destination_for_test(Some(DriveCoord::cell(14, 10, 0))),
        ));
        entity.locomotor = Some(loco);
    }
    super::super::path_batch::batch_path_searches(&mut sim.path_batch);
    super::super::path_batch::register_deferred_path_search(
        &mut sim.path_batch,
        id,
        WaitingRequest::Code2Ladder { urgency: 1 },
    );
    sim.answer_batched_work(&rules, None);
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = MovementScratch::pack(&[MovePlan::Pure {
        slot,
        update: PureMove::TrackBlockedCode2 {
            family: TrackFamily::Drive,
            slope: None,
            latch: None,
            bridge_mismatch: false,
            route: BlockedRoute {
                install: Some(BatchedPathInstall::Code2Route),
                ..BlockedRoute::default()
            },
        },
    }]);
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    let progress = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .track_progress(TrackFamily::Drive)
        .unwrap();
    assert_eq!(
        progress.residual(),
        0,
        "Code2Route commit must clear residual (matching admit_track_entry)"
    );
    assert_eq!(
        progress.turn_index(),
        5,
        "Code2Route commit must not retire selector"
    );
}

#[test]
fn offline_human_player_discovery_is_noop_once_discovered() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xAA);
    let id = sim
        .spawn_object("MTNK", "Russians", 10, 10, 0, &rules)
        .expect("enemy tank");
    let americans = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(americans));
    sim.fog = crate::sim::vision::FogState::new(32, 32);
    sim.fog.reveal_all_for_owner(americans);
    assert!(
        !crate::sim::world::lifecycle::player_discovery_is_noop(
            &sim.substrate.entities,
            &sim.session,
            &sim.fog,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            id,
            (10, 10),
        ),
        "undiscovered unit on unshrouded cell must NOT treat discovery as no-op"
    );
    crate::sim::arena_fixture::discover(&mut sim, id);
    assert!(
        crate::sim::world::lifecycle::player_discovery_is_noop(
            &sim.substrate.entities,
            &sim.session,
            &sim.fog,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            id,
            (10, 10),
        ),
        "already-discovered unit in offline human game must treat discovery as no-op"
    );
}

#[test]
fn recalc_neighbors_are_real_excludes_map_edges_and_is_clone_invariant() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xAB);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    let edge_idx = terrain.native_fixed_cell_index(0, 0).unwrap();
    let inner_idx = terrain.native_fixed_cell_index(10, 10).unwrap();
    assert!(
        !terrain.recalc_neighbors_are_real(edge_idx),
        "map-edge cell (0,0) must not claim all recalc neighbors are real"
    );
    assert!(
        terrain.recalc_neighbors_are_real(inner_idx),
        "interior cell (10,10) must report all recalc neighbors real"
    );
    let cloned = terrain.clone();
    let overlays = sim.map.overlay_grid.as_ref().unwrap();
    assert_eq!(
        crate::sim::world::track_cell_recalc_is_clean(
            sim.playfield_bounds(),
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            &sim.map.structure_navigation_cells,
            terrain,
            overlays,
            rules.overlay_registry(),
            (10, 10),
        ),
        crate::sim::world::track_cell_recalc_is_clean(
            sim.playfield_bounds(),
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            &sim.map.structure_navigation_cells,
            &cloned,
            overlays,
            rules.overlay_registry(),
            (10, 10),
        ),
        "track_cell_recalc_is_clean must match across terrain clones"
    );
}

#[test]
fn track_active_cell_crossing_commits_occupancy_pure() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xAC);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("tank");
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let mut new_pos = sim.substrate.entities.get(id).unwrap().position;
    new_pos.put_location(DriveCoord::cell(11, 10, 0));
    let facing = sim.substrate.entities.body_facing(id).unwrap();
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = MovementScratch::pack(&[MovePlan::Pure {
        slot,
        update: PureMove::Track {
            start: None,
            step: Box::new(TrackStep {
                family: TrackFamily::Drive,
                slope: None,
                new_pos,
                new_facing: facing,
                new_target: None,
                new_applied_bits: None,
                new_progress: TrackProgress::for_test(0, 3, false, 0),
                moved_steps: 1,
                unmark_start: None,
                unmark_handoff: None,
                crossing: Some(TrackCellCrossing {
                    old_cell: (10, 10),
                    old_layer: MovementLayer::Ground,
                    new_cell: (11, 10),
                    new_layer: MovementLayer::Ground,
                    bridge_update: super::super::movement_bridge::BridgeStateUpdate::Unchanged,
                }),
            }),
        },
    }]);
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    assert!(
        sim.substrate.occupancy.get(10, 10).is_none_or(|l| l
            .iter_layer(MovementLayer::Ground)
            .all(|o| o.entity_id != id)),
        "TrackCellCrossing must unlink old cell (10, 10)"
    );
    assert!(
        sim.substrate.occupancy.get(11, 10).is_some_and(|l| l
            .iter_layer(MovementLayer::Ground)
            .any(|o| o.entity_id == id)),
        "TrackCellCrossing must link new cell (11, 10)"
    );
    let pos = &sim.substrate.entities.get(id).unwrap().position;
    assert_eq!((pos.rx(), pos.ry()), (11, 10));
}

#[test]
fn track_active_unmark_local_clears_raw_bit_and_suspends_occupation() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xAD);
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("tank");
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    sim.substrate
        .raw_cell_occupation
        .mark_ground(10, 10, VEHICLE_OCCUPATION_BIT);
    let mut new_pos = sim.substrate.entities.get(id).unwrap().position;
    new_pos.put_location(DriveCoord {
        x: 10 * 256 + 140,
        y: 10 * 256 + 128,
        z: 0,
    });
    let facing = sim.substrate.entities.body_facing(id).unwrap();
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = MovementScratch::pack(&[MovePlan::Pure {
        slot,
        update: PureMove::Track {
            start: None,
            step: Box::new(TrackStep {
                family: TrackFamily::Drive,
                slope: None,
                new_pos,
                new_facing: facing,
                new_target: None,
                new_applied_bits: None,
                new_progress: TrackProgress::for_test(0, 1, false, 0),
                moved_steps: 1,
                unmark_start: Some(((10, 10), MovementLayer::Ground)),
                unmark_handoff: None,
                crossing: None,
            }),
        },
    }]);
    assert!(matches!(
        plans.pages()[0].actions.as_slice(),
        [Action::UnmarkLocal(0, 0)]
    ));
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, false, &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    assert_eq!(
        sim.substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Real(10, 10), MovementLayer::Ground)
            & VEHICLE_OCCUPATION_BIT,
        0,
        "UnmarkLocal must clear the start cell vehicle occupation bit"
    );
    assert!(
        !sim.substrate.entities.foot_occupation_enabled_at(slot),
        "UnmarkLocal must suspend foot occupation when unmarking start"
    );
    assert_eq!(
        super::super::ground_pose::position_world_coord(
            &sim.substrate.entities.get(id).unwrap().position
        ),
        super::super::ground_pose::position_world_coord(&new_pos)
    );
}

#[test]
fn track_set_dest_from_navcom_commits_pure_without_deferring() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xAE);
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("tank");
    {
        let (entity, mut hot) = sim.substrate.entities.hot_slot_mut(id).unwrap();
        hot.mission_mut().set_current_for_test(
            crate::sim::mission::MissionId::from_known(MissionType::Move),
            0,
        );
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 14, ry: 10 }));
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()));
        entity.locomotor = Some(loco);
    }
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = {
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = move_view(&sim, &rules, &dummy);
        compute_movement_batch(&view, &candidates)
    };
    assert!(
        matches!(plans.pages()[0].actions.as_slice(), [Action::Local(0, 0)]),
        "stopped vehicle with cell NavCom should fold into Action::Local TrackSetDest"
    );
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, false, &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    let dest = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .track_destination(TrackFamily::Drive)
        .expect("TrackSetDest must populate track destination");
    assert_eq!(coord_cell(dest), (14, 10));
}

#[test]
fn track_second_stage_code2_falls_back_to_straight_pure_track() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xAF);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("mover");
    // Place a moving friendly tank in the second cell (11, 9) so second-stage entry returns code 2.
    let blocker = sim
        .spawn_object("MTNK", "Americans", 11, 9, 0, &rules)
        .expect("blocker");
    {
        let (entity, body_facing) = sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
        body_facing.snap(0x4000, sim.session.binary_frame());
        entity
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![2, 0]);
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(
            DriveLocomotionRuntime::default()
                .with_destination_for_test(Some(DriveCoord::cell(11, 8, 0))),
        ));
        entity.locomotor = Some(loco);
    }
    {
        let entity = sim.substrate.entities.get_mut(blocker).unwrap();
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(
            DriveLocomotionRuntime::default()
                .with_destination_for_test(Some(DriveCoord::cell(11, 7, 0))),
        ));
        entity.locomotor = Some(loco);
    }
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = {
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = move_view(&sim, &rules, &dummy);
        compute_movement_batch(&view, &candidates)
    };
    assert!(
        matches!(
            plans.ordered_for_test(0),
            MovePlan::Pure {
                update: PureMove::Track {start:Some(plan),..},
                ..
            } if plan.accepted_cell == (11, 10) && plan.consumed == 1 && plan.corner_cell.is_none()
        ),
        "second-stage code 2 should fall back to straight 1-cell first track step, got {:?}",
        plans.ordered_for_test(0)
    );
}

#[test]
fn track_and_walk_first_stage_refusal_registers_retry_recursion_pure() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nSpeed=6\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB0);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    super::super::path_batch::batch_path_searches(&mut sim.path_batch);

    let tank = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("tank");
    // Stationary friendly tank ahead at (11, 10) produces first-stage code 6.
    let _blocker = sim
        .spawn_object("MTNK", "Americans", 11, 10, 0, &rules)
        .expect("blocker");
    {
        let (entity, body_facing) = sim
            .substrate
            .entities
            .get_mut_with_body_facing(tank)
            .unwrap();
        body_facing.snap(0x4000, sim.session.binary_frame());
        entity
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![2, 2]);
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(
            DriveLocomotionRuntime::default()
                .with_destination_for_test(Some(DriveCoord::cell(14, 10, 0))),
        ));
        entity.locomotor = Some(loco);
    }

    let inf = sim
        .spawn_object("E1", "Americans", 10, 14, 0, &rules)
        .expect("inf");
    // Stationary enemy tank ahead at (11, 14) refuses infantry entry with retryable code.
    let _enemy = sim
        .spawn_object("MTNK", "Russians", 11, 14, 0, &rules)
        .expect("enemy");
    {
        let entity = sim.substrate.entities.get_mut(inf).unwrap();
        entity
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![2, 2]);
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
        loco.set_walk_destination(Some(DriveCoord::cell(14, 14, 0)));
        entity.locomotor = Some(loco);
    }

    let tank_slot = sim.substrate.entities.get_in_hot_slot(tank).unwrap().0;
    let inf_slot = sim.substrate.entities.get_in_hot_slot(inf).unwrap().0;
    let candidates = [
        MoveCandidate::new(tank, tank_slot, false),
        MoveCandidate::new(inf, inf_slot, false),
    ];
    let plans = {
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = move_view(&sim, &rules, &dummy);
        compute_movement_batch(&view, &candidates)
    };
    assert!(
        matches!(
            plans.ordered_for_test(0),
            MovePlan::Pure {
                update: PureMove::TrackFreshRetry {
                    defer_path: Some(WaitingRequest::RetryRecursion),
                    ..
                },
                ..
            }
        ),
        "first-stage retryable refusal for tank should emit TrackFreshRetry, got {:?}",
        plans.ordered_for_test(0)
    );
    assert!(
        matches!(
            plans.ordered_for_test(1),
            MovePlan::Pure {
                update: PureMove::WalkFreshRetry {
                    defer_path: WaitingRequest::RetryRecursion,
                    ..
                },
                ..
            }
        ),
        "first-stage retryable refusal for infantry should emit WalkFreshRetry, got {:?}",
        plans.ordered_for_test(1)
    );
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, false, &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true, true]);
    assert!(deferred.is_empty());
    assert!(
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .navigation
            .path_replay()
            .first_direction()
            .is_none()
    );
    assert!(
        sim.substrate
            .entities
            .get(inf)
            .unwrap()
            .navigation
            .path_replay()
            .first_direction()
            .is_none()
    );
}

#[test]
fn rest_and_idle_steps_leave_only_skips_and_world_visits() {
    let mut sim = Simulation::new();
    let mut candidates = Vec::new();
    let mut plans = Vec::new();
    for id in 1_u64..=6 {
        let actor = GameEntity::test_default(id, "MTNK", "Americans", 10, 10);
        sim.substrate.entities.insert(actor);
        let slot = sim.substrate.entities.slot_of(id).unwrap();
        candidates.push(MoveCandidate::new(id, slot, false));
        let plan = match id {
            1 => MovePlan::Pure {
                slot,
                update: PureMove::RestingSlope { slope: None },
            },
            2 => MovePlan::Pure {
                slot,
                update: PureMove::NoOp,
            },
            3 => MovePlan::Pure {
                slot,
                update: PureMove::WalkIdle { write: false },
            },
            4 => MovePlan::Pure {
                slot,
                update: PureMove::WalkClearDoing { write: false },
            },
            5 => MovePlan::NotAdmitted,
            _ => MovePlan::Deferred,
        };
        plans.push(plan);
    }
    let batch = MovementScratch::pack(&plans);
    let page = &batch.pages()[0];
    assert_eq!(page.rests, 1);
    assert_eq!(
        page.actions.len(),
        2,
        "only NotAdmitted and Deferred emit actions"
    );
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, false, &candidates, batch, &mut rests);
    assert_eq!(rests, 1);
    assert_eq!(admitted, vec![true, true, true, true, false, false]);
    assert_eq!(deferred, vec![5]);
}

#[test]
fn idle_jumpjet_is_pure_air_rest() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=JUMPJETTEST\n\
         [JUMPJETTEST]\nStrength=100\nSpeed=10\nSight=5\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB1);
    let id = sim
        .spawn_object("JUMPJETTEST", "Americans", 10, 10, 0, &rules)
        .expect("jumpjet");
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    {
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
        let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
        runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
            turn_rate: 4,
            speed: crate::util::fixed_math::SimFixed::from_num(14),
            climb: 5.0,
            crash: 5.0,
            height: 500,
            accel: 2.0,
            wobbles: 0.15,
            deviation: 40,
            no_wobbles: false,
        });
        *runtime = runtime
            .clone()
            .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD)
            .with_moving_for_test(false);
        sim.substrate.entities.get_mut(id).unwrap().locomotor = Some(loco);
    }
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "idle holding Jumpjet must not enter the serial deferred loop"
    );
}

fn landed_fly_fixture() -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[AircraftTypes]\n0=FLYTEST\n\
         [FLYTEST]\nStrength=100\nSpeed=10\nSight=5\nLandable=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB2);
    let id = sim
        .spawn_object("FLYTEST", "Americans", 10, 10, 0, &rules)
        .expect("fly");
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));
        entity.barrel_facing = Some(FacingClass::new(0, 5));
        entity.navigation.set_nav_com_for_test(None);
    }
    sim.substrate
        .entities
        .status_mut(id)
        .unwrap()
        .set_in_playfield_for_test(true);
    (sim, rules, id)
}

#[test]
fn idle_fly_is_pure_air_rest() {
    let (mut sim, rules, id) = landed_fly_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "idle Fly must not enter the serial deferred loop"
    );
}

#[test]
fn idle_fly_inside_playfield_plans_latch_promotion_and_matches_serial() {
    let setup = || {
        let (mut sim, rules, id) = landed_fly_fixture();
        sim.substrate
            .entities
            .status_mut(id)
            .unwrap()
            .set_in_playfield_for_test(false);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    assert!(!sim.substrate.entities.status(id).unwrap().in_playfield());
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "inside-playfield Fly latch promotion must be a pure Fly rest"
    );
    assert!(sim.substrate.entities.status(id).unwrap().in_playfield());

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().in_playfield(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .in_playfield()
    );
}

#[test]
fn idle_fly_powered_spin_stop_plans_and_matches_serial() {
    let setup = || {
        let (mut sim, rules, id) = landed_fly_fixture();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .start_spin(4);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "powered Fly spin stop must be a pure Fly rest"
    );
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .spin()
            .is_none()
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .spin(),
        serial
            .substrate
            .entities
            .get(serial_id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .spin()
    );
}

fn airborne_cruise_fly_fixture() -> (Simulation, RuleSet, u64) {
    airborne_fly_fixture(false, true, false)
}

fn airborne_fly_fixture(
    landable: bool,
    cruise: bool,
    moving_now: bool,
) -> (Simulation, RuleSet, u64) {
    let landable_line = if landable {
        "Landable=yes"
    } else {
        "Landable=no"
    };
    let ini = format!(
        "[AircraftTypes]\n0=FLYTEST\n\
         [FLYTEST]\nStrength=100\nSpeed=10\nSight=5\n{landable_line}\nFlightLevel=500\n"
    );
    let rules = RuleSet::from_ini(&clear_ground_ini(&ini)).unwrap();
    let mut sim = rival_arena(&rules, 0xB3);
    let id = sim
        .spawn_object("FLYTEST", "Americans", 10, 10, 0, &rules)
        .expect("airborne fly");
    let start = DriveCoord {
        x: 10 * 256 + 128,
        y: 10 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 16 * 256 + 128,
        y: 10 * 256 + 128,
        z: 500,
    };
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.position.put_location(start);
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));
        entity.barrel_facing = Some(FacingClass::new(0, 5));
        entity.navigation.set_nav_com_for_test(None);
        let state = entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap();
        state.force_non_landable_flight(500);
        if !cruise {
            state.prepare_process(crate::sim::mission::MissionId::from_known(
                crate::sim::mission::MissionType::Enter,
            ));
        }
        if moving_now {
            state.set_current_speed_for_test(crate::util::fixed_math::SimFixed::from_num(1));
        }
        state.set_destination_for_test(destination, false);
    }
    if moving_now {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        *entity = entity.clone().with_air_tracker_cell_for_test((10, 10));
    }
    sim.substrate
        .entities
        .status_mut(id)
        .unwrap()
        .set_in_playfield_for_test(true);
    (sim, rules, id)
}

#[test]
fn stationary_airborne_fly_cruise_facing_is_pure_and_matches_serial() {
    let (mut sim, rules, id) = airborne_cruise_fly_fixture();
    let before = {
        let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
        (
            hot.body_facing(),
            entity.barrel_facing.unwrap(),
            entity
                .locomotor
                .as_ref()
                .unwrap()
                .fly_runtime()
                .unwrap()
                .clone(),
        )
    };
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let during = {
        let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
        (
            hot.body_facing(),
            entity.barrel_facing.unwrap(),
            entity
                .locomotor
                .as_ref()
                .unwrap()
                .fly_runtime()
                .unwrap()
                .clone(),
        )
    };
    assert_eq!(
        during, before,
        "planning an airborne Fly cruise frame must not mutate its pose or runtime"
    );
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "stationary airborne cruise facing must stay off the serial deferred loop"
    );

    let (mut serial, serial_rules, serial_id) = airborne_cruise_fly_fixture();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let (actual, actual_hot) = sim.substrate.entities.get_with_hot(id).unwrap();
    let (expected, expected_hot) = serial.substrate.entities.get_with_hot(serial_id).unwrap();
    assert_eq!(actual_hot.body_facing(), expected_hot.body_facing());
    assert_eq!(actual.barrel_facing, expected.barrel_facing);
    assert_eq!(
        actual.locomotor.as_ref().unwrap().fly_runtime(),
        expected.locomotor.as_ref().unwrap().fly_runtime()
    );
    assert!(
        actual_hot.body_facing().destination() != before.0.destination(),
        "the cruise frame turns the body toward the far destination"
    );
}

#[test]
fn stationary_landable_fly_turn_without_cruise_is_pure_and_matches_serial() {
    let (mut sim, rules, id) = airborne_fly_fixture(true, false, true);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    let (admitted, deferred) = commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests);
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "a stationary landable Fly with residual speed keeps its turn off the serial loop"
    );

    let (mut serial, serial_rules, serial_id) = airborne_fly_fixture(true, false, true);
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let (actual, actual_hot) = sim.substrate.entities.get_with_hot(id).unwrap();
    let (expected, expected_hot) = serial.substrate.entities.get_with_hot(serial_id).unwrap();
    assert_eq!(actual_hot.body_facing(), expected_hot.body_facing());
    assert_eq!(actual.barrel_facing, expected.barrel_facing);
    assert_eq!(
        actual.locomotor.as_ref().unwrap().fly_runtime(),
        expected.locomotor.as_ref().unwrap().fly_runtime()
    );
}

#[test]
fn non_landable_fly_without_cruise_stays_deferred_for_phase_force() {
    let (mut sim, rules, id) = airborne_fly_fixture(false, false, false);
    assert!(
        !sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .cruise_mode(),
        "fixture must start outside cruise mode"
    );
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![false]);
    assert_eq!(
        deferred,
        vec![0],
        "non-Landable Fly outside cruise mode needs complete_fly_phase's force pass"
    );
}

#[test]
fn stationary_fly_with_residual_speed_and_stale_tracker_stays_deferred() {
    let (mut sim, rules, id) = airborne_fly_fixture(true, false, false);
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        *entity = entity.clone().with_air_tracker_cell_for_test((11, 10));
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .set_current_speed_for_test(crate::util::fixed_math::SimFixed::from_num(1));
    }
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![false]);
    assert_eq!(
        deferred,
        vec![0],
        "a residual-speed Fly whose cell no longer matches the tracker needs its ordered tracker update"
    );
}

#[test]
fn idle_fly_guard_with_nav_com_plans_queued_move_and_matches_serial() {
    use crate::sim::mission::MissionId;
    use crate::sim::mission::MissionType;
    let setup = || {
        let (mut sim, rules, id) = landed_fly_fixture();
        {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity
                .navigation
                .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(12, 10)));
        }
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "Guard-with-NavCom Move queue must be a pure Fly rest"
    );
    assert_eq!(
        sim.substrate.entities.mission(id).unwrap().queued(),
        MissionId::from_known(MissionType::Move),
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let actual = sim.substrate.entities.mission(id).unwrap();
    let expected = serial.substrate.entities.mission(serial_id).unwrap();
    assert_eq!(actual.effective(), expected.effective());
    assert_eq!(actual.queued(), expected.queued());
}

#[test]
fn idle_fly_ready_queued_mission_plans_commence_and_matches_serial() {
    use crate::sim::mission::MissionId;
    use crate::sim::mission::MissionType;
    let setup = || {
        let (mut sim, rules, id) = landed_fly_fixture();
        {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity.mission_leaf.set_aircraft_transition_ready(1);
        }
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
        crate::sim::mission::authority::queue_mission(
            &mut sim.substrate.entities,
            id,
            MissionType::Move,
        );
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "ready queued mission Commence must be a pure Fly rest"
    );
    let actual = sim.substrate.entities.mission(id).unwrap();
    assert_eq!(actual.current(), MissionId::from_known(MissionType::Move));
    assert_eq!(actual.queued(), MissionId::NONE);

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.mission(serial_id).unwrap();
    assert_eq!(actual.current(), expected.current());
    assert_eq!(actual.effective(), expected.effective());
    assert_eq!(actual.queued(), expected.queued());
}

#[test]
fn idle_fly_enter_with_cruise_mode_plans_cruise_drop_and_matches_serial() {
    use crate::sim::mission::MissionId;
    use crate::sim::mission::MissionType;
    let setup = || {
        let (mut sim, rules, id) = landed_fly_fixture();
        {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            let state = entity
                .locomotor
                .as_mut()
                .unwrap()
                .fly_runtime_mut()
                .expect("fly runtime");
            state.set_destination_for_test(DriveCoord { x: 0, y: 0, z: 500 }, false);
            state.select_destination_mode(0, false, false, false);
            assert!(state.cruise_mode());
        }
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Enter), 0);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "Enter dropping landed cruise mode must be a pure Fly rest"
    );
    assert!(
        !sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .cruise_mode()
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let actual = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .fly_runtime()
        .unwrap();
    let expected = serial
        .substrate
        .entities
        .get(serial_id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .fly_runtime()
        .unwrap();
    assert_eq!(actual.cruise_mode(), expected.cruise_mode());
    assert_eq!(actual.destination(), expected.destination());
}

#[test]
fn idle_rocket_teleport_tunnel_are_pure_process_rests() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=ROCKETREST\n1=TELEPORTREST\n2=TUNNELREST\n\
         [ROCKETREST]\nStrength=100\nSight=5\n\
         [TELEPORTREST]\nStrength=100\nSight=5\n\
         [TUNNELREST]\nStrength=100\nSight=5\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB4);
    let kinds = [
        ("ROCKETREST", LocomotorKind::Rocket),
        ("TELEPORTREST", LocomotorKind::Teleport),
        ("TUNNELREST", LocomotorKind::Tunnel),
    ];
    let mut candidates = Vec::new();
    for (index, (type_name, kind)) in kinds.into_iter().enumerate() {
        let id = sim
            .spawn_object(type_name, "Americans", 10 + index as u16 * 2, 10, 0, &rules)
            .expect("special locomotor test object");
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        sim.substrate.entities.get_mut(id).unwrap().locomotor =
            Some(LocomotorState::for_test_kind(kind));
        candidates.push(MoveCandidate::new(id, slot, false));
    }
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true, true, true]);
    assert!(
        deferred.is_empty(),
        "idle Rocket, Teleport and Tunnel must not enter the serial deferred loop"
    );
}

fn teleport_expiry_fixture() -> (Simulation, RuleSet, u64) {
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=CHRONOWAIT\n\
         [CHRONOWAIT]\nStrength=100\nSpeed=10\nSight=5\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB5);
    let id = sim
        .spawn_object("CHRONOWAIT", "Americans", 10, 10, 0, &rules)
        .expect("teleport test object");
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Teleport);
    loco.teleport_runtime_mut()
        .expect("teleport runtime")
        .install_warp(TeleportState::for_test(
            TeleportPhase::ChronoDelay,
            10,
            10,
            2,
        ));
    sim.substrate.entities.get_mut(id).unwrap().locomotor = Some(loco);
    sim.substrate
        .entities
        .attack_target_mut_for_test(id)
        .expect("teleport test attack target")
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(id)));
    (sim, rules, id)
}

#[test]
fn active_teleport_chrono_delay_expiry_clears_warp_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportPhase;
    let (mut sim, rules, id) = teleport_expiry_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "a running Teleport ChronoDelay timer leaves every component unchanged"
    );
    let warp = sim.substrate.entities.get(id).unwrap().chrono_warp();
    assert!(warp.is_none());
    let phase = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .and_then(|loco| loco.teleport_runtime())
        .and_then(|runtime| runtime.warp())
        .map(|warp| warp.phase());
    assert_eq!(phase, Some(TeleportPhase::ChronoDelay));

    sim.session.commit_native_frame(0);
    sim.session.commit_native_frame(0);
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "an ordinary expired ChronoDelay timer only clears the warp"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(
        actual
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .and_then(|runtime| runtime.warp())
            .is_none(),
        "the pure expiry commits the cleared warp"
    );

    let (mut serial, serial_rules, serial_id) = teleport_expiry_fixture();
    serial.session.commit_native_frame(0);
    serial.session.commit_native_frame(0);
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .and_then(|runtime| runtime.warp()),
        expected
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .and_then(|runtime| runtime.warp()),
        "pure expiry matches the serial wrapper"
    );
}

#[test]
fn active_teleport_chrono_delay_expiry_with_owed_destination_setter_stays_deferred() {
    use crate::sim::movement::teleport_movement::TeleportPhase;
    let (mut sim, rules, id) = teleport_expiry_fixture();
    sim.session.commit_native_frame(0);
    sim.session.commit_native_frame(0);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .owe_destination_setter();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![false]);
    assert_eq!(
        deferred,
        vec![0],
        "the pending destination setter keeps the expired ChronoDelay serial"
    );
    let phase = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .and_then(|loco| loco.teleport_runtime())
        .and_then(|runtime| runtime.warp())
        .map(|warp| warp.phase());
    assert_eq!(phase, Some(TeleportPhase::ChronoDelay));
}

fn teleport_active_chrono_fixture(
    configure: impl FnOnce(&mut crate::sim::movement::teleport_movement::ChronoWarp, u32),
) -> (Simulation, RuleSet, u64) {
    teleport_active_chrono_fixture_with_ini("", configure)
}

fn teleport_active_chrono_fixture_with_ini(
    extra: &str,
    configure: impl FnOnce(&mut crate::sim::movement::teleport_movement::ChronoWarp, u32),
) -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[VehicleTypes]\n0=CHRONOWAIT\n\
         [CHRONOWAIT]\nStrength=100\nSpeed=10\nSight=5\n{extra}"
    )))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB5);
    let id = sim
        .spawn_object("CHRONOWAIT", "Americans", 10, 10, 0, &rules)
        .expect("chrono test object");
    let frame = sim.session.binary_frame();
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Teleport);
    let mut warp = crate::sim::movement::teleport_movement::ChronoWarp::new(
        DriveCoord {
            x: 12 * 256 + 128,
            y: 10 * 256 + 128,
            z: 0,
        },
        frame,
    );
    configure(&mut warp, frame);
    loco.teleport_runtime_mut()
        .expect("teleport runtime")
        .arm_chrono(warp);
    sim.substrate.entities.get_mut(id).unwrap().locomotor = Some(loco);
    (sim, rules, id)
}

#[test]
fn active_chrono_warp_state0_start_plans_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || teleport_active_chrono_fixture(|_, _| {});
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .active_chrono_warp()
            .map(|warp| warp.state()),
        Some(0)
    );
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (planned, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut candidates = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut candidates,
        );
        (
            plans.planned_teleport(0).cloned(),
            plans.deferred().to_vec(),
        )
    };
    assert_eq!(deferred, vec![0]);
    let planned = planned.expect("active chrono state 0 plans its pre-delay start");
    assert!(matches!(planned, TeleportStepPlan::ChronoStart { .. }));
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .active_chrono_warp()
            .map(|warp| warp.state()),
        Some(0),
        "planning must not start the warp"
    );
    assert!(!sim.substrate.entities.is_warped_out(id));
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .expect("planned chrono start");
    assert!(sim.substrate.entities.is_warped_out(id));
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .active_chrono_warp()
            .map(|warp| warp.state()),
        Some(1)
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().active_chrono_warp(),
        serial
            .substrate
            .entities
            .get(serial_id)
            .unwrap()
            .active_chrono_warp()
    );
    assert_eq!(
        sim.substrate.entities.is_warped_out(id),
        serial.substrate.entities.is_warped_out(serial_id)
    );
}

#[test]
fn active_chrono_warp_pending_state_transfer_plans_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || {
        teleport_active_chrono_fixture(|warp, _| {
            warp.set_pending_state(3);
        })
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let planned = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        assert_eq!(plans.deferred(), &[0]);
        plans.planned_teleport(0).cloned()
    };
    let planned = planned.expect("a pending reinforcement state plans its transfer");
    assert!(matches!(
        planned,
        TeleportStepPlan::ChronoPending { next_state: 3 }
    ));
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .active_chrono_warp()
            .map(|warp| warp.state()),
        Some(0),
        "planning must not transfer the pending state"
    );
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .active_chrono_warp()
            .map(|warp| warp.state()),
        Some(3)
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().active_chrono_warp(),
        serial
            .substrate
            .entities
            .get(serial_id)
            .unwrap()
            .active_chrono_warp()
    );
}

#[test]
fn active_chrono_warp_live_timer_wait_plans_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    for state in [1_u8, 6_u8] {
        let setup = || {
            teleport_active_chrono_fixture(|warp, frame| {
                warp.set_state(state);
                warp.start_timer(frame, 60);
            })
        };
        let (mut sim, rules, id) = setup();
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate::new(id, slot, false)];
        let planned = {
            let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
            let mut plans = compute_movement_batch(&view, &candidates);
            let mut committed = candidates.to_vec();
            let mut rests = 0;
            plans.commit(
                &mut sim.substrate.entities,
                &mut sim.substrate.occupancy,
                &sim.substrate.hidden_occupation,
                &mut sim.substrate.raw_cell_occupation,
                &mut sim.path_batch,
                &mut rests,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                rules.ares_form(),
                sim.substrate.call_follow_ups.is_empty(),
                sim.session.binary_frame(),
                &mut sim.substrate.next_air_tracker_order,
                &mut committed,
            );
            assert_eq!(plans.deferred(), &[0]);
            plans.planned_teleport(0).cloned()
        };
        let planned = planned.expect("a live chrono timer wait plans as a no-op");
        assert!(matches!(planned, TeleportStepPlan::ChronoWait));
        let before = *sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .active_chrono_warp()
            .unwrap();
        let mut ctx = crate::sim::world::ObjectAiCtx {
            effects: crate::sim::world::FrameEffects::default(),
            overlay_registry: Some(rules.overlay_registry()),
        };
        let _process = sim
            .process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
            .unwrap();
        assert_eq!(
            *sim.substrate
                .entities
                .get(id)
                .unwrap()
                .active_chrono_warp()
                .unwrap(),
            before
        );

        let (mut serial, serial_rules, serial_id) = setup();
        serial
            .process_active_locomotor(
                serial_id,
                &serial_rules,
                &mut crate::sim::world::ObjectAiCtx {
                    effects: crate::sim::world::FrameEffects::default(),
                    overlay_registry: Some(serial_rules.overlay_registry()),
                },
            )
            .unwrap();
        assert_eq!(
            sim.substrate.entities.get(id).unwrap().active_chrono_warp(),
            serial
                .substrate
                .entities
                .get(serial_id)
                .unwrap()
                .active_chrono_warp()
        );
    }
}

#[test]
fn active_chrono_warp_timer_expiry_advances_state_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    for (state, next_state) in [(1_u8, 2_u8), (6_u8, 7_u8)] {
        let setup = || {
            teleport_active_chrono_fixture(|warp, frame| {
                warp.set_state(state);
                if state == 6 {
                    warp.set_bytes(false, true);
                }
                warp.start_timer(frame, 0);
            })
        };
        let (mut sim, rules, id) = setup();
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .expect("chrono test attack target")
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(id)));
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate::new(id, slot, false)];
        let planned = {
            let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
            let mut plans = compute_movement_batch(&view, &candidates);
            let mut committed = candidates.to_vec();
            let mut rests = 0;
            plans.commit(
                &mut sim.substrate.entities,
                &mut sim.substrate.occupancy,
                &sim.substrate.hidden_occupation,
                &mut sim.substrate.raw_cell_occupation,
                &mut sim.path_batch,
                &mut rests,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                rules.ares_form(),
                sim.substrate.call_follow_ups.is_empty(),
                sim.session.binary_frame(),
                &mut sim.substrate.next_air_tracker_order,
                &mut committed,
            );
            assert_eq!(plans.deferred(), &[0]);
            plans.planned_teleport(0).cloned()
        };
        let planned = planned.expect("timer expiry without an empty target advances the state");
        assert!(matches!(
            planned,
            TeleportStepPlan::ChronoAdvance { next_state: next }
                if next == next_state
        ));
        let mut ctx = crate::sim::world::ObjectAiCtx {
            effects: crate::sim::world::FrameEffects::default(),
            overlay_registry: Some(rules.overlay_registry()),
        };
        sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
            .unwrap();
        let advance = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .active_chrono_warp()
            .unwrap();
        assert_eq!(advance.state(), next_state);
        assert!(!advance.warping_in());

        let (mut serial, serial_rules, serial_id) = setup();
        serial
            .substrate
            .entities
            .attack_target_mut_for_test(serial_id)
            .expect("chrono test attack target")
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(serial_id)));
        serial
            .process_active_locomotor(
                serial_id,
                &serial_rules,
                &mut crate::sim::world::ObjectAiCtx {
                    effects: crate::sim::world::FrameEffects::default(),
                    overlay_registry: Some(serial_rules.overlay_registry()),
                },
            )
            .unwrap();
        assert_eq!(
            sim.substrate.entities.get(id).unwrap().active_chrono_warp(),
            serial
                .substrate
                .entities
                .get(serial_id)
                .unwrap()
                .active_chrono_warp()
        );
    }
}

#[test]
fn active_chrono_warp_state7_finishes_unit_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || {
        let (mut sim, rules, id) = teleport_active_chrono_fixture_with_ini(
            "[General]\nPhobos=yes\nChronoSphereDelay=7\n",
            |warp, frame| {
                warp.set_state(7);
                warp.set_bytes(false, true);
                warp.start_timer(frame, 0);
            },
        );
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.set_archive_target(Some(crate::sim::combat::TargetKind::Entity(id)));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let expected_post_delay = {
        let entity = sim.substrate.entities.get(id).unwrap();
        let object = sim.interner.object_type(entity.type_ref(), &rules);
        crate::sim::movement::teleport_chrono::chrono_sphere_post_delay(object, &rules, false)
    };
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let planned = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        assert_eq!(plans.deferred(), &[0]);
        plans.planned_teleport(0).cloned()
    };
    let planned = planned.expect("State 7 with a null NavCom plans its pure field writes");
    assert_eq!(expected_post_delay, 7);
    assert!(matches!(
        planned,
        TeleportStepPlan::ChronoFinish { post_delay } if post_delay == expected_post_delay
    ));
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(actual.active_chrono_warp().is_none());
    assert!(actual.chrono_warp().is_none());
    assert!(actual.archive_target().is_none());
    assert_eq!(actual.seldom.warp_in_extra_delay.get(), 7);
    assert!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .teleport_runtime()
            .unwrap()
            .chrono()
            .is_none()
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert!(expected.active_chrono_warp().is_none());
    assert!(expected.chrono_warp().is_none());
    assert!(expected.archive_target().is_none());
    assert_eq!(
        actual.seldom.warp_in_extra_delay.get(),
        expected.seldom.warp_in_extra_delay.get()
    );
    assert_eq!(
        (actual.position.rx(), actual.position.ry()),
        (expected.position.rx(), expected.position.ry())
    );
}

#[test]
fn active_chrono_warp_state7_deployed_unit_clears_destination_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || {
        let (mut sim, rules, id) = teleport_active_chrono_fixture(|warp, frame| {
            warp.set_state(7);
            warp.set_bytes(false, true);
            warp.start_timer(frame, 0);
        });
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.mission_leaf.set_unit_deployed(1);
        entity
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(12, 10)));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let planned = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        assert_eq!(plans.deferred(), &[0]);
        plans.planned_teleport(0).cloned()
    };
    assert!(
        matches!(planned, Some(TeleportStepPlan::ChronoFinish { .. })),
        "State 7 plans and replays the serial NULL destination stop at commit"
    );
    let planned = planned.unwrap();
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(actual.active_chrono_warp().is_none());
    assert!(actual.chrono_warp().is_none());
    assert!(actual.archive_target().is_none());
    assert!(actual.navigation.nav_com().is_none());
    assert!(!actual.seldom.setter_force_reassign.is_raised());

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(actual.navigation.nav_com(), expected.navigation.nav_com());
    assert_eq!(
        actual.seldom.setter_force_reassign.is_raised(),
        expected.seldom.setter_force_reassign.is_raised()
    );
    assert_eq!(
        actual.seldom.warp_in_extra_delay.get(),
        expected.seldom.warp_in_extra_delay.get()
    );
    assert_eq!(
        (actual.position.rx(), actual.position.ry()),
        (expected.position.rx(), expected.position.ry())
    );
}

#[test]
fn active_chrono_warp_state7_balloon_hover_deployed_unit_without_target_plans_stop() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || {
        let (mut sim, rules, id) =
            teleport_active_chrono_fixture_with_ini("BalloonHover=yes\n", |warp, frame| {
                warp.set_state(7);
                warp.set_bytes(false, true);
                warp.start_timer(frame, 0);
            });
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.mission_leaf.set_unit_deployed(1);
        entity
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(12, 10)));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (planned, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        (
            plans.planned_teleport(0).cloned(),
            plans.deferred().to_vec(),
        )
    };
    assert_eq!(deferred, vec![0]);
    assert!(
        matches!(planned, Some(TeleportStepPlan::ChronoFinish { .. })),
        "State 7 plans and replays the BalloonHover NULL destination stop at commit"
    );
    let planned = planned.unwrap();
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(actual.navigation.nav_com().is_none());
    assert!(actual.active_chrono_warp().is_none());

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(actual.navigation.nav_com(), expected.navigation.nav_com());
    assert_eq!(
        actual.seldom.warp_in_extra_delay.get(),
        expected.seldom.warp_in_extra_delay.get()
    );
}

#[test]
fn active_chrono_warp_state7_balloon_hover_keeping_target_plans_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || {
        let (mut sim, rules, id) =
            teleport_active_chrono_fixture_with_ini("BalloonHover=yes\n", |warp, frame| {
                warp.set_state(7);
                warp.set_bytes(false, true);
                warp.start_timer(frame, 0);
            });
        {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity.mission_leaf.set_unit_deployed(1);
            entity
                .navigation
                .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(12, 10)));
        }
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .expect("chrono test attack target")
            .set_for_test(Some(crate::sim::combat::TargetKind::Cell(12, 10)));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let planned = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        assert_eq!(plans.deferred(), &[0]);
        plans.planned_teleport(0).cloned()
    };
    let planned = planned.expect("State 7 plans and keeps the BalloonHover attack mission");
    assert!(matches!(planned, TeleportStepPlan::ChronoFinish { .. }));
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(actual.active_chrono_warp().is_none());
    assert!(actual.navigation.nav_com().is_some());
    assert_eq!(
        sim.substrate
            .entities
            .mission(id)
            .map(|mission| mission.known_current()),
        Some(crate::sim::mission::MissionType::Attack)
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(actual.navigation.nav_com(), expected.navigation.nav_com());
    assert_eq!(
        sim.substrate.entities.mission(id),
        serial.substrate.entities.mission(serial_id)
    );
    assert_eq!(
        actual.seldom.warp_in_extra_delay.get(),
        expected.seldom.warp_in_extra_delay.get()
    );
}

#[test]
fn active_chrono_warp_state7_deploying_infantry_plans_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || -> (Simulation, RuleSet, u64) {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[InfantryTypes]\n0=CHRONOINF\n\
             [CHRONOINF]\nStrength=100\nSpeed=10\nSight=5\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xB5);
        let id = sim
            .spawn_object("CHRONOINF", "Americans", 10, 10, 0, &rules)
            .expect("chrono infantry");
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .mission_leaf
            .set_infantry_doing_verified(0x1C)
            .unwrap();
        let frame = sim.session.binary_frame();
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Teleport);
        let mut warp = crate::sim::movement::teleport_movement::ChronoWarp::new(
            DriveCoord {
                x: 12 * 256 + 128,
                y: 10 * 256 + 128,
                z: 0,
            },
            frame,
        );
        warp.set_state(7);
        warp.set_bytes(false, true);
        warp.start_timer(frame, 0);
        loco.teleport_runtime_mut()
            .expect("teleport runtime")
            .arm_chrono(warp);
        sim.substrate.entities.get_mut(id).unwrap().locomotor = Some(loco);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .set_archive_target(Some(crate::sim::combat::TargetKind::Entity(id)));
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let planned = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        assert_eq!(plans.deferred(), &[0]);
        plans.planned_teleport(0).cloned()
    };
    assert!(
        matches!(planned, Some(TeleportStepPlan::ChronoFinish { .. })),
        "a deploying human Infantry plans State 7 and replays the refused NULL destination"
    );
    let planned = planned.unwrap();
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(actual.active_chrono_warp().is_none());
    assert!(actual.chrono_warp().is_none());
    assert!(actual.archive_target().is_none());
    assert_eq!(
        actual.mission_leaf.as_infantry().unwrap().doing(),
        0x1C,
        "the refused NULL destination must leave the deploy doing untouched"
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.mission_leaf.as_infantry().unwrap().doing(),
        expected.mission_leaf.as_infantry().unwrap().doing()
    );
    assert_eq!(
        actual.seldom.warp_in_extra_delay.get(),
        expected.seldom.warp_in_extra_delay.get()
    );
    assert_eq!(
        (actual.position.rx(), actual.position.ry()),
        (expected.position.rx(), expected.position.ry())
    );
}

#[test]
fn active_chrono_warp_state7_non_deploying_infantry_plans_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || -> (Simulation, RuleSet, u64) {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[InfantryTypes]\n0=CHRONOINF\n\
             [CHRONOINF]\nStrength=100\nSpeed=10\nSight=5\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xB5);
        let id = sim
            .spawn_object("CHRONOINF", "Americans", 10, 10, 0, &rules)
            .expect("chrono infantry");
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .mission_leaf
            .set_infantry_doing_verified(0)
            .unwrap();
        let frame = sim.session.binary_frame();
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Teleport);
        let mut warp = crate::sim::movement::teleport_movement::ChronoWarp::new(
            DriveCoord {
                x: 12 * 256 + 128,
                y: 10 * 256 + 128,
                z: 0,
            },
            frame,
        );
        warp.set_state(7);
        warp.set_bytes(false, true);
        warp.start_timer(frame, 0);
        loco.teleport_runtime_mut()
            .expect("teleport runtime")
            .arm_chrono(warp);
        sim.substrate.entities.get_mut(id).unwrap().locomotor = Some(loco);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let planned = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        assert_eq!(plans.deferred(), &[0]);
        plans.planned_teleport(0).cloned()
    };
    assert!(
        matches!(planned, Some(TeleportStepPlan::ChronoFinish { .. })),
        "a non-deploying Infantry plans State 7 and replays its NULL destination at commit"
    );
    let planned = planned.unwrap();
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(actual.active_chrono_warp().is_none());
    assert!(actual.chrono_warp().is_none());

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(actual.navigation.nav_com(), expected.navigation.nav_com());
    assert_eq!(
        actual.mission_leaf.as_infantry().unwrap().doing(),
        expected.mission_leaf.as_infantry().unwrap().doing()
    );
    assert_eq!(
        actual.seldom.warp_in_extra_delay.get(),
        expected.seldom.warp_in_extra_delay.get()
    );
    assert_eq!(
        (actual.position.rx(), actual.position.ry()),
        (expected.position.rx(), expected.position.ry())
    );
}

#[test]
fn active_chrono_warp_state7_with_nav_com_plans_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || {
        let (mut sim, rules, id) = teleport_active_chrono_fixture(|warp, frame| {
            warp.set_state(7);
            warp.set_bytes(false, true);
            warp.start_timer(frame, 0);
        });
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(12, 10)));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let planned = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        assert_eq!(plans.deferred(), &[0]);
        plans.planned_teleport(0).cloned()
    };
    assert!(
        matches!(planned, Some(TeleportStepPlan::ChronoFinish { .. })),
        "a Unit with NavCom plans State 7 and clears it through the serial callback"
    );
    let planned = planned.unwrap();
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(actual.active_chrono_warp().is_none());
    assert!(actual.chrono_warp().is_none());
    assert!(actual.archive_target().is_none());
    assert!(actual.navigation.nav_com().is_none());

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(actual.navigation.nav_com(), expected.navigation.nav_com());
    assert_eq!(
        actual.seldom.warp_in_extra_delay.get(),
        expected.seldom.warp_in_extra_delay.get()
    );
    assert_eq!(
        (actual.position.rx(), actual.position.ry()),
        (expected.position.rx(), expected.position.ry())
    );
}

#[test]
fn active_chrono_warp_timer_expiry_with_empty_target_plans_reacquire() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || {
        let (mut sim, rules, id) = teleport_active_chrono_fixture(|warp, frame| {
            warp.set_state(1);
            warp.start_timer(frame, 0);
        });
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .expect("chrono test attack target")
            .set_for_test(None);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (planned, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        (
            plans.planned_teleport(0).cloned(),
            plans.deferred().to_vec(),
        )
    };
    assert_eq!(deferred, vec![0]);
    assert!(
        matches!(planned, Some(TeleportStepPlan::ChronoExpireReacquire)),
        "an expired chrono timer with an empty target plans the deferred passive scan"
    );
    let planned = planned.unwrap();
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        actual
            .active_chrono_warp()
            .map(|warp| (warp.state(), warp.warping_in())),
        Some((2, false))
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual
            .active_chrono_warp()
            .map(|warp| (warp.state(), warp.warping_in())),
        expected
            .active_chrono_warp()
            .map(|warp| (warp.state(), warp.warping_in()))
    );
    assert_eq!(
        sim.substrate.entities.mission(id),
        serial.substrate.entities.mission(serial_id)
    );
    assert_eq!(
        (actual.position.rx(), actual.position.ry()),
        (expected.position.rx(), expected.position.ry())
    );
}

#[test]
fn active_chrono_warp_state0_warping_in_expiry_with_empty_target_plans_reacquire() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let setup = || {
        let (mut sim, rules, id) = teleport_active_chrono_fixture(|warp, frame| {
            warp.set_state(0);
            warp.set_bytes(false, true);
            warp.start_timer(frame, 0);
        });
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .expect("chrono test attack target")
            .set_for_test(None);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (planned, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut committed = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed,
        );
        (
            plans.planned_teleport(0).cloned(),
            plans.deferred().to_vec(),
        )
    };
    assert_eq!(deferred, vec![0]);
    assert!(
        matches!(planned, Some(TeleportStepPlan::ChronoExpireReacquire)),
        "State 0 WarpingIn's expired timer with an empty target plans the deferred passive scan"
    );
    let planned = planned.unwrap();
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        actual
            .active_chrono_warp()
            .map(|warp| (warp.state(), warp.warping_in())),
        Some((0, false))
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual
            .active_chrono_warp()
            .map(|warp| (warp.state(), warp.warping_in())),
        expected
            .active_chrono_warp()
            .map(|warp| (warp.state(), warp.warping_in()))
    );
    assert_eq!(
        sim.substrate.entities.mission(id),
        serial.substrate.entities.mission(serial_id)
    );
}

#[test]
fn active_teleport_chrono_delay_expiry_with_empty_target_plans_reacquire() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let (mut sim, rules, id) = teleport_expiry_fixture();
    sim.substrate
        .entities
        .attack_target_mut_for_test(id)
        .expect("teleport attack target slot")
        .set_for_test(None);
    sim.session.commit_native_frame(0);
    sim.session.commit_native_frame(0);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (planned, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut candidates = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut candidates,
        );
        (
            plans.planned_teleport(0).cloned(),
            plans.deferred().to_vec(),
        )
    };
    assert_eq!(
        deferred,
        vec![0],
        "the expired empty-target Teleport runs its passive scan in deferred order"
    );
    let planned = planned.expect("expired empty-target ChronoDelay plans the reacquire");
    assert!(matches!(planned, TeleportStepPlan::ExpireReacquire));
    let warp_before = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .and_then(|loco| loco.teleport_runtime())
        .and_then(|runtime| runtime.warp());
    assert!(
        warp_before.is_some(),
        "planning must leave the warp for the ordered commit"
    );
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .expect("planned Teleport reacquire commit");

    let (mut serial, serial_rules, serial_id) = teleport_expiry_fixture();
    serial
        .substrate
        .entities
        .attack_target_mut_for_test(serial_id)
        .expect("teleport attack target slot")
        .set_for_test(None);
    serial.session.commit_native_frame(0);
    serial.session.commit_native_frame(0);
    serial
        .process_active_locomotor(
            serial_id,
            &serial_rules,
            &mut crate::sim::world::ObjectAiCtx {
                effects: crate::sim::world::FrameEffects::default(),
                overlay_registry: Some(serial_rules.overlay_registry()),
            },
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .and_then(|runtime| runtime.warp()),
        expected
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .and_then(|runtime| runtime.warp())
    );
    assert!(
        actual
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .and_then(|runtime| runtime.warp())
            .is_none()
    );
    let scan_timer = |sim: &Simulation, id: u64| {
        sim.substrate
            .entities
            .passive_scan(id)
            .map(|scan| (scan.timer().start_frame(), scan.timer().duration()))
    };
    assert_eq!(
        scan_timer(&sim, id),
        scan_timer(&serial, serial_id),
        "the passive scan timer shortening matches the serial timer check"
    );
    let mission = |sim: &Simulation, id: u64| {
        sim.substrate
            .entities
            .get_with_hot(id)
            .map(|(_, hot)| hot.mission().effective())
    };
    assert_eq!(
        mission(&sim, id),
        mission(&serial, serial_id),
        "the empty-target idle callback matches the serial timer check"
    );
    assert_eq!(
        sim.substrate
            .entities
            .attack_target(id)
            .and_then(|tar| tar.target()),
        serial
            .substrate
            .entities
            .attack_target(serial_id)
            .and_then(|tar| tar.target())
    );
}

fn teleport_relocate_fixture(reached: bool, duration: i32) -> (Simulation, RuleSet, u64) {
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=CHRONORELOC\n\
         [CHRONORELOC]\nStrength=100\nSpeed=10\nSight=5\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB6);
    let id = sim
        .spawn_object("CHRONORELOC", "Americans", 10, 10, 0, &rules)
        .expect("teleport test object");
    let destination = if reached {
        let entity = sim.substrate.entities.get(id).unwrap();
        crate::sim::movement::ground_pose::position_world_coord(&entity.position)
    } else {
        DriveCoord::cell(12, 10, 0)
    };
    let state = TeleportState::new(
        TeleportPhase::Relocate,
        Some(destination),
        crate::sim::timer::CdTimer::from_raw(crate::sim::timer::PAUSED_START_FRAME, duration),
    );
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Teleport);
    loco.teleport_runtime_mut()
        .expect("teleport runtime")
        .arm_warp(destination, state);
    sim.substrate.entities.get_mut(id).unwrap().locomotor = Some(loco);
    (sim, rules, id)
}

fn teleport_position_key(
    entity: &crate::sim::game_entity::GameEntity,
) -> (
    u16,
    u16,
    u8,
    Option<i32>,
    crate::util::fixed_math::SimFixed,
    crate::util::fixed_math::SimFixed,
) {
    let position = &entity.position;
    (
        position.rx(),
        position.ry(),
        position.z(),
        position.exact_z_leptons(),
        position.sub_x(),
        position.sub_y(),
    )
}

#[test]
fn active_teleport_relocate_plans_pure_and_matches_serial_in_deferred_order() {
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportStepPlan};
    for duration in [3, 0] {
        let (mut sim, rules, id) = teleport_relocate_fixture(false, duration);
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate::new(id, slot, false)];
        let before_pose = teleport_position_key(sim.substrate.entities.get(id).unwrap());
        let before_warp = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .and_then(|runtime| runtime.warp())
            .cloned();
        let (planned, deferred) = {
            let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
            let mut plans = compute_movement_batch(&view, &candidates);
            let mut candidates = candidates.to_vec();
            let mut rests = 0;
            plans.commit(
                &mut sim.substrate.entities,
                &mut sim.substrate.occupancy,
                &sim.substrate.hidden_occupation,
                &mut sim.substrate.raw_cell_occupation,
                &mut sim.path_batch,
                &mut rests,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                rules.ares_form(),
                sim.substrate.call_follow_ups.is_empty(),
                sim.session.binary_frame(),
                &mut sim.substrate.next_air_tracker_order,
                &mut candidates,
            );
            (
                plans.planned_teleport(0).cloned(),
                plans.deferred().to_vec(),
            )
        };
        assert_eq!(
            deferred,
            vec![0],
            "a planned Teleport relocation is published by the deferred loop"
        );
        let planned = planned.expect("Relocate plans before any wrapper callback");
        assert!(matches!(planned, TeleportStepPlan::Relocate { .. }));
        assert_eq!(
            teleport_position_key(sim.substrate.entities.get(id).unwrap()),
            before_pose,
            "parallel planning must not move the owner before the ordered commit"
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .locomotor
                .as_ref()
                .and_then(|loco| loco.teleport_runtime())
                .and_then(|runtime| runtime.warp())
                .cloned(),
            before_warp,
            "parallel planning must not touch the Teleport warp"
        );
        let mut ctx = crate::sim::world::ObjectAiCtx {
            effects: crate::sim::world::FrameEffects::default(),
            overlay_registry: Some(rules.overlay_registry()),
        };
        sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
            .expect("planned Teleport commit");

        let (mut serial, serial_rules, serial_id) = teleport_relocate_fixture(false, duration);
        let mut serial_ctx = crate::sim::world::ObjectAiCtx {
            effects: crate::sim::world::FrameEffects::default(),
            overlay_registry: Some(serial_rules.overlay_registry()),
        };
        serial
            .process_active_locomotor(serial_id, &serial_rules, &mut serial_ctx)
            .unwrap();

        let (actual, actual_status) = sim.substrate.entities.get_with_status(id).unwrap();
        let (expected, expected_status) = serial
            .substrate
            .entities
            .get_with_status(serial_id)
            .unwrap();
        assert_eq!(
            teleport_position_key(actual),
            teleport_position_key(expected),
            "duration {duration}: relocated pose matches serial"
        );
        assert_eq!(
            actual_status.on_bridge(),
            expected_status.on_bridge(),
            "duration {duration}: destination bridge flag matches serial"
        );
        let actual_runtime = actual
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime());
        let expected_runtime = expected
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime());
        assert_eq!(
            actual_runtime.and_then(|runtime| runtime.warp()),
            expected_runtime.and_then(|runtime| runtime.warp()),
            "duration {duration}: Teleport runtime matches serial"
        );
        assert_eq!(
            actual_runtime.map(|runtime| runtime.is_moving()),
            expected_runtime.map(|runtime| runtime.is_moving()),
            "duration {duration}: Teleport request flag matches serial"
        );
        if duration == 0 {
            assert!(
                actual_runtime.and_then(|runtime| runtime.warp()).is_none(),
                "a zero-delay relocation clears the warp in its own frame"
            );
        } else {
            assert_eq!(
                actual_runtime
                    .and_then(|runtime| runtime.warp())
                    .map(|warp| warp.phase()),
                Some(TeleportPhase::ChronoDelay),
                "a delayed relocation enters ChronoDelay"
            );
        }
    }
}

#[test]
fn active_teleport_reached_destination_clears_warp_and_matches_serial() {
    use crate::sim::movement::teleport_movement::TeleportStepPlan;
    let (mut sim, rules, id) = teleport_relocate_fixture(true, 3);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (planned, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let mut plans = compute_movement_batch(&view, &candidates);
        let mut candidates = candidates.to_vec();
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut candidates,
        );
        (
            plans.planned_teleport(0).cloned(),
            plans.deferred().to_vec(),
        )
    };
    assert_eq!(deferred, vec![0]);
    let planned = planned.expect("Reached plans before the wrapper's NULL assign");
    assert!(matches!(planned, TeleportStepPlan::Reached));
    let mut ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(rules.overlay_registry()),
    };
    sim.process_planned_teleport_locomotor(id, &rules, &mut ctx, &planned)
        .expect("planned Teleport reached commit");

    let (mut serial, serial_rules, serial_id) = teleport_relocate_fixture(true, 3);
    let mut serial_ctx = crate::sim::world::ObjectAiCtx {
        effects: crate::sim::world::FrameEffects::default(),
        overlay_registry: Some(serial_rules.overlay_registry()),
    };
    serial
        .process_active_locomotor(serial_id, &serial_rules, &mut serial_ctx)
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        teleport_position_key(actual),
        teleport_position_key(expected),
        "a reached Teleport keeps its pose like serial"
    );
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .and_then(|runtime| runtime.warp()),
        expected
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .and_then(|runtime| runtime.warp()),
        "a reached Teleport clears its armed warp like serial"
    );
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .map(|runtime| runtime.is_moving()),
        expected
            .locomotor
            .as_ref()
            .and_then(|loco| loco.teleport_runtime())
            .map(|runtime| runtime.is_moving()),
        "a reached Teleport retires its request like serial"
    );
}

#[test]
fn moving_air_movers_stay_deferred() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=JUMPJETMOV\n\
         [JUMPJETMOV]\nStrength=100\nSpeed=10\nSight=5\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB3);
    let id = sim
        .spawn_object("JUMPJETMOV", "Americans", 10, 10, 0, &rules)
        .expect("jumpjet");
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    {
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
        let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
        runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
            turn_rate: 4,
            speed: crate::util::fixed_math::SimFixed::from_num(14),
            climb: 5.0,
            crash: 5.0,
            height: 500,
            accel: 2.0,
            wobbles: 0.15,
            deviation: 40,
            no_wobbles: false,
        });
        *runtime = runtime
            .clone()
            .with_phase_for_test(
                crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE,
            )
            .with_moving_for_test(true);
        sim.substrate.entities.get_mut(id).unwrap().locomotor = Some(loco);
    }
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![false]);
    assert_eq!(
        deferred,
        vec![0],
        "an active Jumpjet still needs its ordered serial Process"
    );
}

fn rocket_tilt_fixture() -> (Simulation, RuleSet, u64) {
    use crate::util::native_x87::NativeF32Bits;
    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=ROCKETTILT\n\
         [ROCKETTILT]\nStrength=100\nSpeed=10\nSight=5\n",
    ))
    .unwrap();
    let block = &mut rules.missile_spawn.dmisl;
    block.tilt_frames = 10;
    block.pause_frames = 0;
    block.pitch_initial = NativeF32Bits::from_bits(0.25_f32.to_bits());
    block.pitch_final = NativeF32Bits::POSITIVE_ZERO;
    block.turn_rate = NativeF32Bits::from_bits(0.1_f32.to_bits());
    let mut sim = rival_arena(&rules, 0xB5);
    let id = sim
        .spawn_object("ROCKETTILT", "Americans", 10, 10, 0, &rules)
        .expect("rocket");
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Rocket));
    let runtime = entity
        .locomotor
        .as_mut()
        .unwrap()
        .rocket_runtime_mut()
        .unwrap();
    crate::sim::movement::rocket_movement::move_to(
        runtime,
        &rules.missile_spawn.dmisl,
        DriveCoord {
            x: 12 * 256 + 128,
            y: 12 * 256 + 128,
            z: 0,
        },
        sim.session.binary_frame(),
    );
    (sim, rules, id)
}

#[test]
fn active_rocket_tilt_is_pure_and_matches_serial() {
    let (mut sim, rules, id) = rocket_tilt_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true], "an active Rocket tilt is pure");
    assert!(
        deferred.is_empty(),
        "the tilt must not enter the serial loop"
    );
    let actual = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap();
    assert_ne!(
        actual.mission_state_for_test(),
        0,
        "the rocket must have entered its active tilt state"
    );

    let (mut serial, serial_rules, serial_id) = rocket_tilt_fixture();
    serial.process_rocket(
        serial_id,
        &serial_rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = serial
        .substrate
        .entities
        .get(serial_id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap();
    assert_eq!(actual, expected, "pure tilt must match serial Process");
}

fn rocket_stock_tilt_completion_fixture() -> (Simulation, RuleSet, u64) {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::util::native_x87::NativeF32Bits;
    let ini = clear_ground_ini(
        "[VehicleTypes]\n0=ROCKETTILT\n\
         [Animations]\n0=V3TAKOFF\n1=V3TRAIL\n\
         [ROCKETTILT]\nStrength=100\nSpeed=10\nSight=5\nAuxSound1=LaunchSound\n",
    );
    let art = IniFile::from_str("[V3TAKOFF]\nStart=0\n[V3TRAIL]\nStart=0\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut registry = ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("V3TAKOFF", 16);
    registry.bind_anim_frame_count_for_test("V3TRAIL", 16);
    rules.install_art_fixture(registry);
    let block = &mut rules.missile_spawn.dmisl;
    block.tilt_frames = 0;
    block.pause_frames = 0;
    block.pitch_initial = NativeF32Bits::POSITIVE_ZERO;
    block.pitch_final = NativeF32Bits::POSITIVE_ZERO;
    block.turn_rate = NativeF32Bits::POSITIVE_ZERO;
    let mut sim = rival_arena(&rules, 0xB5);
    let id = sim
        .spawn_object("ROCKETTILT", "Americans", 10, 10, 0, &rules)
        .expect("rocket");
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Rocket));
    let runtime = entity
        .locomotor
        .as_mut()
        .unwrap()
        .rocket_runtime_mut()
        .unwrap();
    crate::sim::movement::rocket_movement::move_to(
        runtime,
        &rules.missile_spawn.dmisl,
        DriveCoord {
            x: 12 * 256 + 128,
            y: 12 * 256 + 128,
            z: 0,
        },
        sim.session.binary_frame(),
    );
    (sim, rules, id)
}

#[test]
fn rocket_stock_tilt_effects_replay_in_deferred_order_and_match_serial() {
    let (mut sim, rules, id) = rocket_stock_tilt_completion_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut candidate_copy = candidates.to_vec();
    let mut rests = 0;
    let follow_ups_clear = sim.substrate.call_follow_ups.is_empty();
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        follow_ups_clear,
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut candidate_copy,
    );
    assert_eq!(candidate_copy[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_rocket(0)
        .expect("stock tilt effects are planned instead of run serially")
        .clone();
    assert!(
        matches!(
            plan.effects.as_slice(),
            [
                crate::sim::world::RocketEffect::Anim { name: takeoff, delay: 2, z_adjust: -10, .. },
                crate::sim::world::RocketEffect::AuxSound { .. },
                crate::sim::world::RocketEffect::Anim { name: trailer, delay: 0, z_adjust: 0, .. },
            ] if takeoff == "V3TAKOFF" && trailer == "V3TRAIL"
        ),
        "the planned effects keep native order: {:?}",
        plan.effects
    );
    let mut bridge_changed = false;
    let mut effects = crate::sim::world::FrameEffects::empty();
    assert!(
        crate::sim::world::apply_planned_rocket_step(
            &mut sim,
            id,
            slot,
            &plan,
            &rules,
            &mut bridge_changed,
            &mut effects,
        )
        .is_some()
    );
    let actual = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap();
    assert_eq!(actual.mission_state_for_test(), 3);
    let actual_anims: Vec<_> = sim
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim.clone())
        .collect();
    assert!(!actual_anims.is_empty(), "the takeoff puff is spawned");
    assert!(!sim.sound_events.is_empty(), "AuxSound1 is emitted");

    let (mut serial, serial_rules, serial_id) = rocket_stock_tilt_completion_fixture();
    serial.process_rocket(
        serial_id,
        &serial_rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = serial
        .substrate
        .entities
        .get(serial_id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap();
    assert_eq!(actual, expected, "planned tilt must match serial Process");
    let actual_owner = sim.substrate.entities.get(id).unwrap();
    let expected_owner = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual_owner.air_tracker_cell(),
        expected_owner.air_tracker_cell()
    );
    assert_eq!(
        actual_owner.air_spatial_bucket(),
        expected_owner.air_spatial_bucket()
    );
    let expected_anims: Vec<_> = serial
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim.clone())
        .collect();
    assert_eq!(
        actual_anims, expected_anims,
        "the same takeoff puff is spawned"
    );
    assert_eq!(
        rocket_sound_summary(&sim, &rules),
        rocket_sound_summary(&serial, &serial_rules),
        "the same AuxSound1 event is emitted"
    );
}

fn rocket_sound_summary(
    sim: &Simulation,
    rules: &RuleSet,
) -> Vec<(String, u16, u16, SimFixed, SimFixed, i32)> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            crate::sim::world::SimSoundEvent::VocAt {
                sound_id,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
                ..
            } => Some((
                sound_id
                    .resolve(Some(rules.sound_names()))
                    .unwrap_or_default()
                    .to_owned(),
                *rx,
                *ry,
                *sub_x,
                *sub_y,
                *world_z_leptons,
            )),
            _ => None,
        })
        .collect()
}

fn rocket_custom_tilt_fixture() -> (Simulation, RuleSet, u64) {
    use crate::util::native_x87::NativeF32Bits;
    let mut rules = {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        RuleSet::from_ini(&clear_ground_ini(
            "[AircraftTypes]\n0=ROCKETTILT\n\
             [ROCKETTILT]\nStrength=100\nSpeed=10\nSight=5\n\
             Missile.Custom=yes\nMissile.PauseFrames=0\nMissile.TiltFrames=0\n\
             Missile.PitchInitial=0\nMissile.PitchFinal=0\nMissile.TurnRate=0\n",
        ))
        .unwrap()
    };
    rules.set_ares_for_test(true);
    let block = &mut rules.missile_spawn.dmisl;
    block.tilt_frames = 0;
    block.pause_frames = 0;
    block.pitch_initial = NativeF32Bits::POSITIVE_ZERO;
    block.pitch_final = NativeF32Bits::POSITIVE_ZERO;
    block.turn_rate = NativeF32Bits::POSITIVE_ZERO;
    let mut sim = rival_arena(&rules, 0xB5);
    let id = sim
        .spawn_object("ROCKETTILT", "Americans", 10, 10, 0, &rules)
        .expect("custom rocket");
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Rocket));
    let runtime = entity
        .locomotor
        .as_mut()
        .unwrap()
        .rocket_runtime_mut()
        .unwrap();
    crate::sim::movement::rocket_movement::move_to(
        runtime,
        &rules.missile_spawn.dmisl,
        DriveCoord {
            x: 12 * 256 + 128,
            y: 12 * 256 + 128,
            z: 0,
        },
        sim.session.binary_frame(),
    );
    (sim, rules, id)
}

#[test]
fn rocket_custom_tilt_completion_tracker_add_and_silent_aux_sound_are_pure() {
    let (mut sim, rules, id) = rocket_custom_tilt_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "a Rocket tilt whose tracker add and aux sound are pure is pure"
    );
    assert!(deferred.is_empty());
    let actual = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap();
    assert_eq!(actual.mission_state_for_test(), 3, "the rocket climbs");

    let (mut serial, serial_rules, serial_id) = rocket_custom_tilt_fixture();
    serial.process_rocket(
        serial_id,
        &serial_rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = serial
        .substrate
        .entities
        .get(serial_id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap();
    assert_eq!(actual, expected, "pure tilt must match serial Process");
}

fn rocket_cmisl_pause_resubmit_fixture() -> (Simulation, RuleSet, u64) {
    use crate::util::native_x87::NativeF32Bits;
    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[AircraftTypes]\n0=ROCKETCM\n\
         [ROCKETCM]\nStrength=100\nSpeed=10\nSight=5\n",
    ))
    .unwrap();
    let block = &mut rules.missile_spawn.cmisl;
    block.type_name = "ROCKETCM".to_owned();
    block.pause_frames = 5;
    block.tilt_frames = 5;
    block.pitch_initial = NativeF32Bits::POSITIVE_ZERO;
    block.pitch_final = NativeF32Bits::POSITIVE_ZERO;
    block.turn_rate = NativeF32Bits::POSITIVE_ZERO;
    block.acceleration = NativeF32Bits::POSITIVE_ZERO;
    let mut sim = rival_arena(&rules, 0xB7);
    let id = sim
        .spawn_object("ROCKETCM", "Americans", 10, 10, 0, &rules)
        .expect("cmisl rocket");
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Rocket));
    let runtime = entity
        .locomotor
        .as_mut()
        .unwrap()
        .rocket_runtime_mut()
        .unwrap();
    crate::sim::movement::rocket_movement::move_to(
        runtime,
        &rules.missile_spawn.cmisl,
        DriveCoord {
            x: 12 * 256 + 128,
            y: 12 * 256 + 128,
            z: 0,
        },
        sim.session.binary_frame(),
    );
    (sim, rules, id)
}

#[test]
fn rocket_cmisl_pause_resubmit_mark_display_and_mark_are_deferred_in_order() {
    let (mut sim, rules, id) = rocket_cmisl_pause_resubmit_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut candidate_copy = candidates.to_vec();
    let mut rests = 0;
    let follow_ups_clear = sim.substrate.call_follow_ups.is_empty();
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        follow_ups_clear,
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut candidate_copy,
    );
    assert_eq!(candidate_copy[0].outcome, Motion::Skipped);
    assert_eq!(
        plans.deferred(),
        &[0],
        "the CMisl pause resubmit is planned rather than run serially"
    );
    let plan = plans
        .planned_rocket(0)
        .expect("CMisl pause mark/display effects are planned")
        .clone();
    assert!(
        matches!(
            plan.effects.as_slice(),
            [
                crate::sim::world::RocketEffect::Anim { name: takeoff, .. },
                crate::sim::world::RocketEffect::Mark { put: false },
                crate::sim::world::RocketEffect::SubmitDisplay,
                crate::sim::world::RocketEffect::Mark { put: true },
            ] if takeoff == "V3TAKOFF"
        ),
        "the planned effects keep native order: {:?}",
        plan.effects
    );
    assert_eq!(
        plan.location, None,
        "the pause resubmit keeps the old location, so every effect runs with no SetLocation between them"
    );
    let mut bridge_changed = false;
    let mut effects = crate::sim::world::FrameEffects::empty();
    assert!(
        crate::sim::world::apply_planned_rocket_step(
            &mut sim,
            id,
            slot,
            &plan,
            &rules,
            &mut bridge_changed,
            &mut effects,
        )
        .is_some()
    );

    let (mut serial, serial_rules, serial_id) = rocket_cmisl_pause_resubmit_fixture();
    serial.process_rocket(
        serial_id,
        &serial_rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let actual_runtime = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap()
        .clone();
    let expected_runtime = serial
        .substrate
        .entities
        .get(serial_id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap()
        .clone();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked(),
        "the deferred Mark(UP)/Mark(DOWN) pair leaves the same foot mark"
    );
    assert_eq!(
        sim.display_draw_order(Some(&rules)),
        serial.display_draw_order(Some(&serial_rules)),
        "SubmitDisplay rebuilds the same display order"
    );
    let actual_anims: Vec<_> = sim
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim.clone())
        .collect();
    let expected_anims: Vec<_> = serial
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim.clone())
        .collect();
    assert_eq!(actual_anims, expected_anims);
}

fn rocket_cruise_fixture(start_rx: u16, destination_rx: u16) -> (Simulation, RuleSet, u64) {
    rocket_cruise_fixture_with(start_rx, destination_rx, false, false)
}

fn rocket_cruise_fixture_with(
    start_rx: u16,
    destination_rx: u16,
    keep_marked: bool,
    open_topped: bool,
) -> (Simulation, RuleSet, u64) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    use crate::util::native_x87::NativeF32Bits;
    let open_topped_key = if open_topped { "OpenTopped=yes\n" } else { "" };
    let mut rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[VehicleTypes]\n0=ROCKETCRUISE\n\
         [ROCKETCRUISE]\nStrength=100\nSpeed=80\nSight=5\n{open_topped_key}"
    )))
    .unwrap();
    let block = &mut rules.missile_spawn.dmisl;
    block.tilt_frames = 10;
    block.pause_frames = 0;
    block.pitch_initial = NativeF32Bits::POSITIVE_ZERO;
    block.pitch_final = NativeF32Bits::POSITIVE_ZERO;
    block.turn_rate = NativeF32Bits::POSITIVE_ZERO;
    block.acceleration = NativeF32Bits::POSITIVE_ZERO;
    block.lazy_curve = false;
    let mut sim = rival_arena_with_size(&rules, 0xB6, 128);
    let id = sim
        .spawn_object("ROCKETCRUISE", "Americans", start_rx, 24, 0, &rules)
        .expect("rocket");
    if !keep_marked {
        sim.foot_mark_remove(id, &rules, Some(rules.overlay_registry()));
    }
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Rocket));
    entity.position.put_location(DriveCoord {
        x: i32::from(start_rx) * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    });
    let runtime = entity
        .locomotor
        .as_mut()
        .unwrap()
        .rocket_runtime_mut()
        .unwrap();
    crate::sim::movement::rocket_movement::move_to(
        runtime,
        &rules.missile_spawn.dmisl,
        DriveCoord {
            x: i32::from(destination_rx) * 256 + 128,
            y: 24 * 256 + 128,
            z: 0,
        },
        sim.session.binary_frame(),
    );
    runtime.set_cruise_for_test(sim.session.binary_frame(), 200.0, 10);
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    (sim, rules, id)
}

#[test]
fn active_rocket_cruise_updates_tracker_cell_pure_and_matches_serial() {
    let (mut sim, rules, id) = rocket_cruise_fixture(24, 28);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "cruise with a same-bucket tracker move is pure"
    );
    assert!(
        deferred.is_empty(),
        "the cruise frame must not enter the serial loop"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(actual.air_tracker_cell(), (25, 24));
    let actual_runtime = actual.locomotor.as_ref().unwrap().rocket_runtime().unwrap();

    let (mut serial, serial_rules, serial_id) = rocket_cruise_fixture(24, 28);
    serial.process_rocket(
        serial_id,
        &serial_rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap();
    assert_eq!(
        actual_runtime, expected_runtime,
        "pure cruise must match serial Process"
    );
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
}

#[test]
fn rocket_planned_step_declines_after_owner_uninit() {
    let (mut sim, rules, id) = rocket_cruise_fixture_with(24, 28, true, false);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let plan = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let runtime = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .rocket_runtime()
            .unwrap();
        crate::sim::world::plan_rocket_step(&view, id, runtime).expect("cruise plan")
    };
    assert!(plan.has_ordered_effects());
    sim.uninit_with_context(id, crate::sim::world::UninitContext::new(&rules));
    assert!(sim.object_is_pending_delete(id));
    let mut effects = crate::sim::world::FrameEffects::default();
    let mut bridge_state_changed = false;
    assert_eq!(
        crate::sim::world::apply_planned_rocket_step(
            &mut sim,
            id,
            slot,
            &plan,
            &rules,
            &mut bridge_state_changed,
            &mut effects
        ),
        None,
        "a deferred Rocket step must decline after its owner was uninitialized"
    );
    assert!(!bridge_state_changed);
}

#[test]
fn rocket_planned_step_declines_without_pose_writes_when_runtime_is_gone() {
    let (mut sim, rules, id) = rocket_cruise_fixture(24, 28);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let plan = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let runtime = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .rocket_runtime()
            .unwrap();
        crate::sim::world::plan_rocket_step(&view, id, runtime).expect("cruise plan")
    };
    assert!(
        plan.facing.is_some() || plan.tracker_cell.is_some(),
        "the plan carries pose or tracker writes"
    );
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Hover));
    let tracker_before = entity.air_tracker_cell();
    let facing_before = sim
        .substrate
        .entities
        .body_facing_current(id, sim.session.binary_frame());
    let mut effects = crate::sim::world::FrameEffects::default();
    let mut bridge_state_changed = false;
    assert_eq!(
        crate::sim::world::apply_planned_rocket_step(
            &mut sim,
            id,
            slot,
            &plan,
            &rules,
            &mut bridge_state_changed,
            &mut effects
        ),
        None
    );
    assert!(!bridge_state_changed);
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(entity.air_tracker_cell(), tracker_before);
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        facing_before
    );
}

#[test]
fn active_rocket_cruise_marked_location_replays_in_deferred_order_and_matches_serial() {
    let (mut sim, rules, id) = rocket_cruise_fixture_with(24, 28, true, false);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    let before_ground = sim.substrate.raw_cell_occupation.ground_bits(24, 24);
    let before_deck = sim.substrate.raw_cell_occupation.deck_bits(24, 24);
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_rocket(0)
        .expect("a marked Rocket SetLocation takes the ordered commit")
        .clone();
    assert!(plan.location_tail);
    assert!(plan.effects.is_empty());
    assert!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        "planning must not remove the Rocket mark"
    );
    assert_eq!(
        (
            sim.substrate.entities.get(id).unwrap().position.rx(),
            sim.substrate.entities.get(id).unwrap().position.ry(),
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .position
                .exact_z_leptons()
        ),
        (24, 24, Some(500)),
        "planning must not move the marked Rocket"
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(24, 24),
        before_ground
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.deck_bits(24, 24),
        before_deck
    );
    let mut bridge_changed = false;
    let ended = crate::sim::world::apply_planned_rocket_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut bridge_changed,
        &mut crate::sim::world::FrameEffects::empty(),
    )
    .expect("marked Rocket plan applies");
    assert!(!ended);
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());

    let (mut serial, serial_rules, serial_id) = rocket_cruise_fixture_with(24, 28, true, false);
    serial.process_rocket(
        serial_id,
        &serial_rules,
        &mut crate::sim::world::FrameEffects::empty(),
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(
        actual.locomotor.as_ref().unwrap().rocket_runtime().unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .rocket_runtime()
            .unwrap()
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    for (rx, ry) in [(24_u16, 24_u16), (25, 24)] {
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(rx, ry),
            serial.substrate.raw_cell_occupation.ground_bits(rx, ry),
            "ground occupation at ({rx}, {ry})"
        );
        assert_eq!(
            sim.substrate.raw_cell_occupation.deck_bits(rx, ry),
            serial.substrate.raw_cell_occupation.deck_bits(rx, ry),
            "deck occupation at ({rx}, {ry})"
        );
    }
}

#[test]
fn active_rocket_cruise_with_open_topped_passengers_replays_in_deferred_order_and_matches_serial() {
    let (mut sim, rules, id) = rocket_cruise_fixture_with(24, 28, false, true);
    let rider = sim
        .spawn_object("ROCKETCRUISE", "Americans", 26, 24, 0, &rules)
        .expect("rocket rider");
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .passenger_role_mut_for_test()
        .ensure_hold()
        .set_passengers_for_test(vec![rider]);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_rocket(0)
        .expect("a Rocket carrying OpenTopped passengers takes the ordered commit")
        .clone();
    assert!(plan.location_tail);
    assert_eq!(
        (
            sim.substrate.entities.get(rider).unwrap().position.rx(),
            sim.substrate.entities.get(rider).unwrap().position.ry()
        ),
        (26, 24),
        "planning must not move the rider"
    );
    let mut bridge_changed = false;
    let ended = crate::sim::world::apply_planned_rocket_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut bridge_changed,
        &mut crate::sim::world::FrameEffects::empty(),
    )
    .expect("passenger-carrying Rocket plan applies");
    assert!(!ended);

    let (mut serial, serial_rules, serial_id) = rocket_cruise_fixture_with(24, 28, false, true);
    let serial_rider = serial
        .spawn_object("ROCKETCRUISE", "Americans", 26, 24, 0, &serial_rules)
        .expect("serial rocket rider");
    serial
        .substrate
        .entities
        .get_mut(serial_id)
        .unwrap()
        .passenger_role_mut_for_test()
        .ensure_hold()
        .set_passengers_for_test(vec![serial_rider]);
    serial.process_rocket(
        serial_id,
        &serial_rules,
        &mut crate::sim::world::FrameEffects::empty(),
    );
    let actual_owner = sim.substrate.entities.get(id).unwrap();
    let expected_owner = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (
            actual_owner.position.rx(),
            actual_owner.position.ry(),
            actual_owner.position.exact_z_leptons()
        ),
        (
            expected_owner.position.rx(),
            expected_owner.position.ry(),
            expected_owner.position.exact_z_leptons()
        )
    );
    let actual_rider = sim.substrate.entities.get(rider).unwrap();
    let expected_rider = serial.substrate.entities.get(serial_rider).unwrap();
    assert_eq!(
        (
            actual_rider.position.rx(),
            actual_rider.position.ry(),
            actual_rider.position.exact_z_leptons()
        ),
        (
            expected_rider.position.rx(),
            expected_rider.position.ry(),
            expected_rider.position.exact_z_leptons()
        ),
        "the OpenTopped rider follows the Rocket's stepped location"
    );
}

#[test]
fn rocket_bucket_crossing_is_pure_and_matches_serial() {
    let (mut sim, rules, id) = rocket_cruise_fixture(29, 32);
    let before_order = sim.substrate.next_air_tracker_order.current();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "an AircraftTracker bucket move with no earlier deferred mover is pure"
    );
    assert!(
        deferred.is_empty(),
        "the bucket move must not enter the serial loop"
    );
    assert_eq!(
        sim.substrate.next_air_tracker_order.current(),
        before_order + 1,
        "the bucket move must consume one shared order"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(actual.air_tracker_cell(), (30, 24));
    let actual_runtime = actual.locomotor.as_ref().unwrap().rocket_runtime().unwrap();

    let (mut serial, serial_rules, serial_id) = rocket_cruise_fixture(29, 32);
    serial.process_rocket(
        serial_id,
        &serial_rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .rocket_runtime()
        .unwrap();
    assert_eq!(
        actual_runtime, expected_runtime,
        "pure bucket crossing must match serial Process"
    );
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(actual.air_spatial_bucket(), expected.air_spatial_bucket());
    assert_eq!(
        actual.air_spatial_enter_order(),
        expected.air_spatial_enter_order(),
        "pure bucket crossing must append with the same order"
    );
    assert_eq!(
        sim.substrate.next_air_tracker_order.current(),
        serial.substrate.next_air_tracker_order.current()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
}

fn spawn_moving_jumpjet(sim: &mut Simulation, rules: &RuleSet) -> u64 {
    let id = sim
        .spawn_object("ROCKETCRUISE", "Americans", 10, 10, 0, rules)
        .expect("jumpjet placeholder");
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
    runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
        turn_rate: 4,
        speed: crate::util::fixed_math::SimFixed::from_num(14),
        climb: 5.0,
        crash: 5.0,
        height: 500,
        accel: 2.0,
        wobbles: 0.15,
        deviation: 40,
        no_wobbles: false,
    });
    *runtime = runtime
        .clone()
        .with_phase_for_test(
            crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE,
        )
        .with_moving_for_test(true);
    sim.substrate.entities.get_mut(id).unwrap().locomotor = Some(loco);
    id
}

#[test]
fn rocket_bucket_crossing_before_later_deferred_mover_is_pure() {
    let (mut sim, rules, rocket_id) = rocket_cruise_fixture(29, 32);
    let jumpjet_id = spawn_moving_jumpjet(&mut sim, &rules);
    let jumpjet_slot = sim
        .substrate
        .entities
        .get_in_hot_slot(jumpjet_id)
        .unwrap()
        .0;
    let rocket_slot = sim.substrate.entities.get_in_hot_slot(rocket_id).unwrap().0;
    let candidates = [
        MoveCandidate::new(rocket_id, rocket_slot, false),
        MoveCandidate::new(jumpjet_id, jumpjet_slot, false),
    ];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true, false],
        "a bucket move before a later deferred mover keeps its serial order"
    );
    assert_eq!(deferred, vec![1]);
}

#[test]
fn rocket_bucket_crossing_after_earlier_deferred_mover_stays_deferred() {
    let (mut sim, rules, rocket_id) = rocket_cruise_fixture(29, 32);
    let jumpjet_id = spawn_moving_jumpjet(&mut sim, &rules);
    let jumpjet_slot = sim
        .substrate
        .entities
        .get_in_hot_slot(jumpjet_id)
        .unwrap()
        .0;
    let rocket_slot = sim.substrate.entities.get_in_hot_slot(rocket_id).unwrap().0;
    let candidates = [
        MoveCandidate::new(jumpjet_id, jumpjet_slot, false),
        MoveCandidate::new(rocket_id, rocket_slot, false),
    ];
    let before_order = sim.substrate.next_air_tracker_order.current();
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![false, false],
        "a bucket move after an earlier deferred mover waits for serial order"
    );
    assert_eq!(deferred, vec![0, 1]);
    assert_eq!(
        sim.substrate.next_air_tracker_order.current(),
        before_order,
        "the deferred bucket move must not consume its order during commit"
    );
}

fn rocket_dive_detonation_fixture() -> (Simulation, RuleSet, u64) {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::arena_fixture::rival_arena_with_size;
    use crate::util::native_x87::NativeF32Bits;
    let ini = clear_ground_ini(
        "[VehicleTypes]\n0=ROCKETDIVE\n1=ROCKETCRUISE\n\
         [Warheads]\n0=HE\n\
         [HE]\nAnimList=BOOM\nSpread=0\n\
         [Animations]\n0=BOOM\n\
         [ROCKETDIVE]\nStrength=100\nSpeed=80\nSight=5\n\
         [ROCKETCRUISE]\nStrength=100\nSpeed=80\nSight=5\n",
    );
    let art = IniFile::from_str("[BOOM]\nStart=0\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut registry = ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("BOOM", 16);
    rules.install_art_fixture(registry);
    let block = &mut rules.missile_spawn.dmisl;
    block.tilt_frames = 10;
    block.pause_frames = 0;
    block.pitch_initial = NativeF32Bits::POSITIVE_ZERO;
    block.pitch_final = NativeF32Bits::POSITIVE_ZERO;
    block.turn_rate = NativeF32Bits::POSITIVE_ZERO;
    block.acceleration = NativeF32Bits::POSITIVE_ZERO;
    block.lazy_curve = false;
    block.damage = 50;
    block.elite_damage = 50;
    block.warhead = "HE".to_owned();
    block.elite_warhead = "HE".to_owned();
    let mut sim = rival_arena_with_size(&rules, 0xB7, 64);
    let id = sim
        .spawn_object("ROCKETDIVE", "Americans", 24, 24, 0, &rules)
        .expect("rocket");
    sim.foot_mark_remove(id, &rules, Some(rules.overlay_registry()));
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Rocket));
    entity.position.put_location(DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    });
    let runtime = entity
        .locomotor
        .as_mut()
        .unwrap()
        .rocket_runtime_mut()
        .unwrap();
    crate::sim::movement::rocket_movement::move_to(
        runtime,
        &rules.missile_spawn.dmisl,
        DriveCoord {
            x: 28 * 256 + 128,
            y: 24 * 256 + 128,
            z: 0,
        },
        sim.session.binary_frame(),
    );
    runtime.set_mission_state_for_test(5);
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    (sim, rules, id)
}

#[test]
fn active_rocket_dive_detonation_replays_in_deferred_order_and_matches_serial() {
    let (mut sim, rules, id) = rocket_dive_detonation_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut candidate_copy = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    let follow_ups_clear = sim.substrate.call_follow_ups.is_empty();
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        follow_ups_clear,
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut candidate_copy,
    );
    assert_eq!(candidate_copy[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_rocket(0)
        .expect("a clean Rocket detonation is planned")
        .clone();
    assert!(
        matches!(
            plan.effects.as_slice(),
            [
                crate::sim::world::RocketEffect::TrackerRemove,
                crate::sim::world::RocketEffect::Explosion { .. },
                crate::sim::world::RocketEffect::CombatLight { .. },
                crate::sim::world::RocketEffect::AreaDamage { .. },
                crate::sim::world::RocketEffect::Uninit,
            ]
        ),
        "detonation keeps native order: {:?}",
        plan.effects
    );
    assert!(
        sim.substrate.entities.is_object_alive(id),
        "planning keeps the owner alive until the ordered commit"
    );
    assert!(
        sim.combat_light_requests.is_empty(),
        "planning emits no combat light"
    );
    let mut bridge_changed = false;
    let mut effects = crate::sim::world::FrameEffects::empty();
    let ended = crate::sim::world::apply_planned_rocket_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut bridge_changed,
        &mut effects,
    )
    .expect("detonation plan applies");
    assert!(ended, "UnInit ends the rocket's movement turn");
    assert!(!sim.substrate.entities.is_object_alive(id));
    assert_eq!(
        sim.combat_light_requests.len(),
        1,
        "deferred detonation emits its combat light"
    );

    let (mut serial, serial_rules, serial_id) = rocket_dive_detonation_fixture();
    let serial_outcome = serial.process_rocket(
        serial_id,
        &serial_rules,
        &mut crate::sim::world::FrameEffects::empty(),
    );
    assert_eq!(
        bridge_changed, serial_outcome.bridge_state_changed,
        "detonation area damage reports the same bridge change"
    );
    assert_eq!(
        sim.substrate.entities.is_object_alive(id),
        serial.substrate.entities.is_object_alive(serial_id)
    );
    assert_eq!(
        sim.combat_light_requests.len(),
        serial.combat_light_requests.len(),
        "detonation emits the same combat light request"
    );
    let actual_anims: Vec<_> = sim
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim.clone())
        .collect();
    let expected_anims: Vec<_> = serial
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim.clone())
        .collect();
    assert!(
        !actual_anims.is_empty(),
        "the HE warhead's AnimList spawns an explosion animation"
    );
    assert_eq!(
        actual_anims, expected_anims,
        "detonation spawns the same effects"
    );
    assert_eq!(
        sim.substrate.entities.get(id).is_some(),
        serial.substrate.entities.get(serial_id).is_some(),
        "both paths leave the same UnInit object state"
    );
}

#[test]
fn rocket_dive_detonation_after_earlier_deferred_mover_stays_serial() {
    let (mut sim, rules, rocket_id) = rocket_dive_detonation_fixture();
    let jumpjet_id = spawn_moving_jumpjet(&mut sim, &rules);
    let jumpjet_slot = sim
        .substrate
        .entities
        .get_in_hot_slot(jumpjet_id)
        .unwrap()
        .0;
    let rocket_slot = sim.substrate.entities.get_in_hot_slot(rocket_id).unwrap().0;
    let candidates = [
        MoveCandidate::new(jumpjet_id, jumpjet_slot, false),
        MoveCandidate::new(rocket_id, rocket_slot, false),
    ];
    let mut candidate_copy = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    let follow_ups_clear = sim.substrate.call_follow_ups.is_empty();
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        follow_ups_clear,
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut candidate_copy,
    );
    assert_eq!(candidate_copy[0].outcome, Motion::Skipped);
    assert_eq!(candidate_copy[1].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0, 1]);
    assert!(
        plans.planned_rocket(1).is_none(),
        "an earlier deferred mover keeps the detonation in the serial loop"
    );
    assert!(
        sim.substrate.entities.is_object_alive(rocket_id),
        "commit leaves the unplanned detonation to the ordered loop"
    );
    assert!(sim.combat_light_requests.is_empty());
}

fn hover_idle_fixture() -> (Simulation, RuleSet, u64) {
    use crate::util::native_x87::NativeF64Bits;
    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=HOVERIDLE\n\
         [HOVERIDLE]\nStrength=100\nSpeed=10\nSight=5\n",
    ))
    .unwrap();
    rules.general.hover_height = 100;
    rules.general.hover_bob = NativeF64Bits::from_bits(0.2_f64.to_bits());
    rules.general.gravity = 6;
    rules.general.hover_dampen = NativeF64Bits::from_bits(0.95_f64.to_bits());
    let mut sim = rival_arena(&rules, 0xC1);
    let id = sim
        .spawn_object("HOVERIDLE", "Americans", 24, 24, 0, &rules)
        .expect("hover unit");
    sim.substrate.entities.get_mut(id).unwrap().locomotor =
        Some(LocomotorState::for_test_kind(LocomotorKind::Hover));
    (sim, rules, id)
}

#[test]
fn idle_hover_altitude_is_pure_and_matches_serial() {
    let (mut sim, rules, id) = hover_idle_fixture();
    let before = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .hover_runtime()
        .unwrap()
        .clone();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "a stationary Hover altitude step is pure"
    );
    assert!(
        deferred.is_empty(),
        "the Hover must not enter the serial loop"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_hover = actual.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    assert_ne!(
        *actual_hover, before,
        "the altitude controller must advance"
    );

    let (mut serial, serial_rules, serial_id) = hover_idle_fixture();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        *actual_hover,
        *expected
            .locomotor
            .as_ref()
            .unwrap()
            .hover_runtime()
            .unwrap(),
        "pure Hover altitude must match serial Process"
    );
    assert_eq!(
        actual.position.exact_z_leptons(),
        expected.position.exact_z_leptons()
    );
}

#[test]
fn idle_hover_defers_to_the_serial_wrapper_when_call_follow_ups_are_pending() {
    let (mut sim, rules, id) = hover_idle_fixture();
    sim.substrate.call_follow_ups.team_add(0, id);
    let before = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .hover_runtime()
        .unwrap()
        .clone();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![false]);
    assert_eq!(deferred, vec![0]);
    assert_eq!(
        *sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .hover_runtime()
            .unwrap(),
        before,
        "pending follow-ups must leave the idle Hover for the serial wrapper"
    );
}

#[test]
fn moving_hover_stays_deferred() {
    let (mut sim, rules, id) = hover_idle_fixture();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .hover_runtime_mut()
        .unwrap()
        .assign_destination(Some(DriveCoord {
            x: 25 * 256,
            y: 24 * 256,
            z: 0,
        }));
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![false]);
    assert_eq!(deferred, vec![0]);
}

#[test]
fn ending_shove_turn_over_ground_is_pure_and_matches_serial() {
    let (mut sim, rules, id) = hover_idle_fixture();
    {
        let loco = sim
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        loco.set_powered_for_test(true);
        loco.hover_runtime_mut()
            .unwrap()
            .set_shove_for_test(true, 1);
    }
    let frame = sim.session.binary_frame();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "an ending shove turn over ground is pure"
    );
    assert!(deferred.is_empty());
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_hover = actual.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    assert!(!actual_hover.is_shove_turning());
    assert_eq!(actual_hover.shove_steps(), 0);

    let (mut serial, serial_rules, serial_id) = hover_idle_fixture();
    {
        let loco = serial
            .substrate
            .entities
            .get_mut(serial_id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        loco.set_powered_for_test(true);
        loco.hover_runtime_mut()
            .unwrap()
            .set_shove_for_test(true, 1);
    }
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        *actual_hover,
        *expected
            .locomotor
            .as_ref()
            .unwrap()
            .hover_runtime()
            .unwrap(),
        "pure ending shove turn must match serial Process"
    );
    assert_eq!(
        sim.substrate.entities.body_facing_current(id, frame),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, frame),
        "pure ending shove turn must snap body facing"
    );
    assert_eq!(
        actual.position.exact_z_leptons(),
        expected.position.exact_z_leptons()
    );
}

#[test]
fn ending_shove_turn_over_water_drops_as_bomb_in_deferred_order_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 200,
        y: 24 * 256 + 128 - 200,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = hover_moving_fixture(start, head);
        {
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            let cell = terrain.cell_mut_for_test(24, 24).unwrap();
            cell.land_type = 2;
            cell.base_land_type = 2;
        }
        {
            let loco = sim
                .substrate
                .entities
                .get_mut(id)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap();
            loco.hover_runtime_mut()
                .unwrap()
                .set_shove_for_test(true, 1);
        }
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(
        plans.deferred(),
        &[0],
        "a shove turn ending over water stays deferred for ordered DropAsBomb"
    );
    let plan = plans
        .planned_hover(0)
        .expect("the water-ending shove records DropAsBomb for deferred commit")
        .clone();
    assert!(plan.drop_as_bomb);
    assert!(
        !sim.substrate.entities.get(id).unwrap().is_falling_down(),
        "planning must not run DropAsBomb"
    );
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(actual.is_falling_down());
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );
    let actual_hover = actual
        .locomotor
        .as_ref()
        .unwrap()
        .hover_runtime()
        .unwrap()
        .clone();
    let actual_on_bridge = sim.substrate.entities.status(id).unwrap().on_bridge();

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert!(expected.is_falling_down());
    assert_eq!(
        actual_xyz,
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual_hover,
        *expected
            .locomotor
            .as_ref()
            .unwrap()
            .hover_runtime()
            .unwrap()
    );
    assert_eq!(
        actual_on_bridge,
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .on_bridge()
    );
}

#[test]
fn powered_shove_turn_is_pure_and_matches_serial() {
    let (mut sim, rules, id) = hover_idle_fixture();
    {
        let loco = sim
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        loco.set_powered_for_test(true);
        loco.hover_runtime_mut()
            .unwrap()
            .set_shove_for_test(true, 3);
    }
    let frame = sim.session.binary_frame();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true], "a powered shove turn is pure");
    assert!(
        deferred.is_empty(),
        "a powered shove turn must not enter the serial loop"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_hover = actual.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    assert_eq!(actual_hover.shove_steps(), 2);
    assert!(actual_hover.is_shove_turning());

    let (mut serial, serial_rules, serial_id) = hover_idle_fixture();
    {
        let loco = serial
            .substrate
            .entities
            .get_mut(serial_id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        loco.set_powered_for_test(true);
        loco.hover_runtime_mut()
            .unwrap()
            .set_shove_for_test(true, 3);
    }
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        *actual_hover,
        *expected
            .locomotor
            .as_ref()
            .unwrap()
            .hover_runtime()
            .unwrap(),
        "pure shove turn must match serial Process"
    );
    assert_eq!(
        sim.substrate.entities.body_facing_current(id, frame),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, frame),
        "pure shove turn must snap body facing"
    );
    assert_eq!(
        actual.position.exact_z_leptons(),
        expected.position.exact_z_leptons()
    );
}

fn jumpjet_translate_fixture(
    start: DriveCoord,
    destination: DriveCoord,
) -> (Simulation, RuleSet, u64) {
    jumpjet_translate_fixture_with(start, destination, false)
}

fn jumpjet_sensor_fixture(
    start: DriveCoord,
    destination: DriveCoord,
) -> (Simulation, RuleSet, u64) {
    jumpjet_translate_fixture_with(start, destination, true)
}

fn jumpjet_translate_fixture_with(
    start: DriveCoord,
    destination: DriveCoord,
    sensors: bool,
) -> (Simulation, RuleSet, u64) {
    jumpjet_translate_fixture_with_flags(start, destination, sensors, false)
}

fn jumpjet_translate_fixture_with_flags(
    start: DriveCoord,
    destination: DriveCoord,
    sensors: bool,
    open_topped: bool,
) -> (Simulation, RuleSet, u64) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let sensor_key = if sensors { "SensorsSight=5\n" } else { "" };
    let open_topped_key = if open_topped { "OpenTopped=yes\n" } else { "" };
    let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[VehicleTypes]\n0=ROCKETCRUISE\n\
         [ROCKETCRUISE]\nStrength=100\nSpeed=80\nSight=5\n{sensor_key}{open_topped_key}"
    )))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = sim
        .spawn_object("ROCKETCRUISE", "Americans", 24, 24, 0, &rules)
        .expect("jumpjet");
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
    runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
        turn_rate: 4,
        speed: crate::util::fixed_math::SimFixed::from_num(14),
        climb: 5.0,
        crash: 5.0,
        height: 500,
        accel: 2.0,
        wobbles: 0.15,
        deviation: 40,
        no_wobbles: false,
    });
    let mut flight = runtime.flight();
    flight.facing_mut().snap(
        crate::util::direction_tables::facing16_between(
            [start.x, start.y],
            [destination.x, destination.y],
        ),
        0,
    );
    flight.set_target_height_for_test(500);
    flight.set_current_speed_bits_for_test(14.0_f64.to_bits());
    *runtime = runtime
        .clone()
        .with_phase_for_test(
            crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE,
        )
        .with_moving_for_test(true)
        .with_destination_for_test(destination)
        .with_flight_for_test(flight);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(loco);
    entity.position.put_location(start);
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    (sim, rules, id)
}

fn jumpjet_deploy_hold_fixture() -> (Simulation, RuleSet, u64, (i16, i16)) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=ROCKETCRUISE\n\
         [ROCKETCRUISE]\nStrength=100\nSpeed=80\nSight=5\n\
         IsSimpleDeployer=yes\nDeployToLand=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = sim
        .spawn_object("ROCKETCRUISE", "Americans", 24, 24, 0, &rules)
        .expect("jumpjet");
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: start.x,
        y: start.y,
        z: 0,
    };
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
    runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
        turn_rate: 4,
        speed: crate::util::fixed_math::SimFixed::from_num(14),
        climb: 5.0,
        crash: 5.0,
        height: 500,
        accel: 2.0,
        wobbles: 0.15,
        deviation: 40,
        no_wobbles: false,
    });
    let mut flight = runtime.flight();
    flight.facing_mut().snap(0, 0);
    flight.set_target_height_for_test(500);
    flight.set_current_speed_bits_for_test(0.0_f64.to_bits());
    *runtime = runtime
        .clone()
        .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD)
        .with_moving_for_test(true)
        .with_destination_for_test(destination)
        .with_flight_for_test(flight);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(loco);
    entity.position.put_location(start);
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    (sim, rules, id, (24, 24))
}

fn jumpjet_translate_follows_fixture(
    start: DriveCoord,
    destination: DriveCoord,
) -> (Simulation, RuleSet, u64, u64) {
    let (mut sim, rules, id) =
        jumpjet_translate_fixture_with_flags(start, destination, false, true);
    let rider = sim
        .spawn_object("ROCKETCRUISE", "Americans", 26, 24, 0, &rules)
        .expect("jumpjet open-topped rider");
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .passenger_role_mut_for_test()
        .ensure_hold()
        .set_passengers_for_test(vec![rider]);
    (sim, rules, id, rider)
}

fn jumpjet_hold_fixture() -> (Simulation, RuleSet, u64, (i16, i16)) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=ROCKETCRUISE\n\
         [ROCKETCRUISE]\nStrength=100\nSpeed=80\nSight=5\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = sim
        .spawn_object("ROCKETCRUISE", "Americans", 24, 24, 0, &rules)
        .expect("jumpjet");
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: start.x,
        y: start.y,
        z: 0,
    };
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
    runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
        turn_rate: 4,
        speed: crate::util::fixed_math::SimFixed::from_num(14),
        climb: 5.0,
        crash: 5.0,
        height: 500,
        accel: 2.0,
        wobbles: 0.15,
        deviation: 40,
        no_wobbles: false,
    });
    let mut flight = runtime.flight();
    flight.facing_mut().snap(0, 0);
    flight.set_target_height_for_test(500);
    flight.set_current_speed_bits_for_test(0.0_f64.to_bits());
    *runtime = runtime
        .clone()
        .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD)
        .with_moving_for_test(true)
        .with_destination_for_test(destination)
        .with_flight_for_test(flight);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(loco);
    entity.position.put_location(start);
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    let cell = (24, 24);
    assert!(sim.substrate.set_cell_air_slot(cell, Some(id)));
    (sim, rules, id, cell)
}

fn jumpjet_infantry_hold_target_fixture() -> (Simulation, RuleSet, u64, u64) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[InfantryTypes]\n0=E1\n\
         [E1]\nStrength=100\nSpeed=60\nSight=5\nJumpJet=yes\nJumpJetTurn=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = sim
        .spawn_object("E1", "Americans", 24, 24, 0, &rules)
        .expect("jumpjet infantry");
    let target = sim
        .spawn_object("E1", "Americans", 28, 24, 0, &rules)
        .expect("target infantry");
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: start.x,
        y: start.y,
        z: 0,
    };
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
    runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
        turn_rate: 4,
        speed: crate::util::fixed_math::SimFixed::from_num(14),
        climb: 5.0,
        crash: 5.0,
        height: 500,
        accel: 2.0,
        wobbles: 0.15,
        deviation: 40,
        no_wobbles: false,
    });
    let mut flight = runtime.flight();
    flight.facing_mut().snap(0, 0);
    flight.set_target_height_for_test(500);
    flight.set_current_speed_bits_for_test(0.0_f64.to_bits());
    *runtime = runtime
        .clone()
        .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD)
        .with_moving_for_test(true)
        .with_destination_for_test(destination)
        .with_flight_for_test(flight);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(loco);
    entity.position.put_location(start);
    sim.substrate
        .entities
        .attack_target_mut_for_test(id)
        .unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(target)));
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    assert!(sim.substrate.set_cell_air_slot((24, 24), Some(id)));
    (sim, rules, id, target)
}

fn jumpjet_descend_fixture_rules() -> RuleSet {
    RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=ROCKETCRUISE\n\
         [ROCKETCRUISE]\nStrength=100\nSpeed=80\nSight=5\n",
    ))
    .unwrap()
}

fn jumpjet_deploy_descend_fixture_rules() -> RuleSet {
    RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=ROCKETCRUISE\n\
         [ROCKETCRUISE]\nStrength=100\nSpeed=80\nSight=5\nIsSimpleDeployer=yes\n\
         [AudioVisual]\nDeployDir=2\n",
    ))
    .unwrap()
}

fn spawn_descending_jumpjet(sim: &mut Simulation, rules: &RuleSet) -> u64 {
    spawn_descending_jumpjet_with_latched(sim, rules, true)
}

fn spawn_descending_jumpjet_with_latched(
    sim: &mut Simulation,
    rules: &RuleSet,
    latched: bool,
) -> u64 {
    let id = sim
        .spawn_object("ROCKETCRUISE", "Americans", 24, 24, 0, rules)
        .expect("jumpjet");
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: start.x,
        y: start.y,
        z: 0,
    };
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
    runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
        turn_rate: 4,
        speed: crate::util::fixed_math::SimFixed::from_num(14),
        climb: 5.0,
        crash: 5.0,
        height: 500,
        accel: 2.0,
        wobbles: 0.15,
        deviation: 40,
        no_wobbles: false,
    });
    let mut flight = runtime.flight();
    flight.facing_mut().snap(0, 0);
    flight.set_target_height_for_test(0);
    flight.set_current_speed_bits_for_test(0.0_f64.to_bits());
    *runtime = runtime
        .clone()
        .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_DESCEND)
        .with_moving_for_test(true)
        .with_destination_for_test(destination)
        .with_flight_for_test(flight)
        .with_landing_latched_for_test(latched);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(loco);
    entity.position.put_location(start);
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    id
}

fn jumpjet_descend_fixture() -> (Simulation, RuleSet, u64) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = jumpjet_descend_fixture_rules();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = spawn_descending_jumpjet(&mut sim, &rules);
    (sim, rules, id)
}

fn jumpjet_takeoff_fixture() -> (Simulation, RuleSet, u64) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = jumpjet_descend_fixture_rules();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = sim
        .spawn_object("ROCKETCRUISE", "Americans", 24, 24, 0, &rules)
        .expect("jumpjet");
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let destination = DriveCoord {
        x: start.x,
        y: start.y,
        z: 0,
    };
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
    runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
        turn_rate: 4,
        speed: crate::util::fixed_math::SimFixed::from_num(14),
        climb: 5.0,
        crash: 5.0,
        height: 500,
        accel: 2.0,
        wobbles: 0.15,
        deviation: 40,
        no_wobbles: false,
    });
    let mut flight = runtime.flight();
    flight.facing_mut().snap(0x4000, 0);
    flight.set_target_height_for_test(0);
    flight.set_current_speed_bits_for_test(0.0_f64.to_bits());
    *runtime = runtime
        .clone()
        .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_GROUND)
        .with_moving_for_test(true)
        .with_destination_for_test(destination)
        .with_flight_for_test(flight);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(loco);
    entity.position.put_location(start);
    sim.substrate
        .entities
        .body_facing_mut(id)
        .unwrap()
        .snap(0x2000, 0);
    sim.substrate.aircraft_tracker_remove(id);
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().air_tracker_cell(),
        (0, 0)
    );
    (sim, rules, id)
}

fn jumpjet_ascend_fixture() -> (Simulation, RuleSet, u64) {
    jumpjet_ascend_fixture_at(
        50,
        DriveCoord {
            x: 24 * 256 + 128,
            y: 24 * 256 + 128,
            z: 0,
        },
    )
}

fn jumpjet_ascend_gate_fixture() -> (Simulation, RuleSet, u64) {
    jumpjet_ascend_fixture_at(
        125,
        DriveCoord {
            x: 24 * 256 + 128,
            y: 24 * 256 + 128,
            z: 0,
        },
    )
}

fn jumpjet_ascend_cruise_fixture() -> (Simulation, RuleSet, u64) {
    jumpjet_ascend_fixture_at(
        495,
        DriveCoord {
            x: 24 * 256 + 128,
            y: 24 * 256 + 128,
            z: 0,
        },
    )
}

fn jumpjet_ascend_fixture_at(z: i32, destination: DriveCoord) -> (Simulation, RuleSet, u64) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = jumpjet_descend_fixture_rules();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = sim
        .spawn_object("ROCKETCRUISE", "Americans", 24, 24, 0, &rules)
        .expect("jumpjet");
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z,
    };
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
    runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
        turn_rate: 4,
        speed: crate::util::fixed_math::SimFixed::from_num(14),
        climb: 5.0,
        crash: 5.0,
        height: 500,
        accel: 2.0,
        wobbles: 0.15,
        deviation: 40,
        no_wobbles: false,
    });
    let mut flight = runtime.flight();
    flight.facing_mut().snap(0, 0);
    flight.set_target_height_for_test(500);
    flight.set_current_speed_bits_for_test(0.0_f64.to_bits());
    *runtime = runtime
        .clone()
        .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_ASCEND)
        .with_moving_for_test(true)
        .with_destination_for_test(destination)
        .with_flight_for_test(flight);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(loco);
    entity.position.put_location(start);
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    (sim, rules, id)
}

fn jumpjet_descend_crossing_fixture() -> (Simulation, RuleSet, u64) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = jumpjet_descend_fixture_rules();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = sim
        .spawn_object("ROCKETCRUISE", "Americans", 24, 24, 0, &rules)
        .expect("jumpjet");
    let start = DriveCoord {
        x: 24 * 256 + 250,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 25 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
    runtime.link(&crate::rules::jumpjet_params::JumpjetParams {
        turn_rate: 4,
        speed: crate::util::fixed_math::SimFixed::from_num(14),
        climb: 5.0,
        crash: 5.0,
        height: 500,
        accel: 2.0,
        wobbles: 0.15,
        deviation: 40,
        no_wobbles: false,
    });
    let mut flight = runtime.flight();
    flight.facing_mut().snap(
        crate::util::direction_tables::facing16_between(
            [start.x, start.y],
            [destination.x, destination.y],
        ),
        0,
    );
    flight.set_target_height_for_test(0);
    flight.set_current_speed_bits_for_test(10.0_f64.to_bits());
    *runtime = runtime
        .clone()
        .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_DESCEND)
        .with_moving_for_test(true)
        .with_destination_for_test(destination)
        .with_flight_for_test(flight)
        .with_landing_latched_for_test(true);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.locomotor = Some(loco);
    entity.position.put_location(start);
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    (sim, rules, id)
}

fn jumpjet_deploy_descend_fixture() -> (Simulation, RuleSet, u64) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = jumpjet_deploy_descend_fixture_rules();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = spawn_descending_jumpjet(&mut sim, &rules);
    (sim, rules, id)
}

fn jumpjet_first_descend_fixture(enter: bool) -> (Simulation, RuleSet, u64) {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = jumpjet_descend_fixture_rules();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let id = spawn_descending_jumpjet_with_latched(&mut sim, &rules, false);
    if enter {
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Enter),
                0,
            );
    }
    (sim, rules, id)
}

#[test]
fn active_jumpjet_descend_mark_pair_replays_in_deferred_order_and_matches_serial() {
    let (mut sim, rules, id) = jumpjet_descend_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a latched mid-air descent records its Mark pair")
        .clone();
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_DESCEND
    );
    assert_eq!(step.location.z, 495);
    assert!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        "planning must not remove the cell mark"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .position
            .exact_z_leptons(),
        Some(500),
        "planning must not commit the descent altitude"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());

    let (mut serial, serial_rules, serial_id) = jumpjet_descend_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
    assert_eq!(actual.foot_speed, expected.foot_speed);
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(24, 24),
        serial.substrate.raw_cell_occupation.ground_bits(24, 24)
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.deck_bits(24, 24),
        serial.substrate.raw_cell_occupation.deck_bits(24, 24)
    );
}

#[test]
fn active_jumpjet_descend_deploy_facing_replays_in_deferred_order_and_matches_serial() {
    let (mut sim, rules, id) = jumpjet_deploy_descend_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let runtime = |sim: &Simulation, id: u64| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .clone()
    };
    let initial_runtime = runtime(&sim, id);
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a latched descent of a simple deployer records its deploy facing")
        .clone();
    assert_ne!(step.runtime, initial_runtime);
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert_eq!(step.location.z, 495);
    assert_eq!(
        runtime(&sim, id),
        initial_runtime,
        "planning must not change the Jumpjet runtime"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .position
            .exact_z_leptons(),
        Some(500)
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id) = jumpjet_deploy_descend_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(runtime(&sim, id), runtime(&serial, serial_id));
    assert_eq!(actual.foot_speed, expected.foot_speed);
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(24, 24),
        serial.substrate.raw_cell_occupation.ground_bits(24, 24)
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.deck_bits(24, 24),
        serial.substrate.raw_cell_occupation.deck_bits(24, 24)
    );
}

#[test]
fn active_jumpjet_enter_first_descend_mark_pair_replays_in_deferred_order_and_matches_serial() {
    let (mut sim, rules, id) = jumpjet_first_descend_fixture(true);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let runtime = |sim: &Simulation, id: u64| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .clone()
    };
    assert!(!runtime(&sim, id).landing_latched());
    let ground_before = sim.substrate.raw_cell_occupation.ground_bits(24, 24);
    let deck_before = sim.substrate.raw_cell_occupation.deck_bits(24, 24);
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("an Enter first descent records its Mark pair without landing admission")
        .clone();
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert_eq!(step.location.z, 495);
    assert!(!step.runtime.landing_latched());
    assert!(
        !runtime(&sim, id).landing_latched(),
        "planning must not latch a landing"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .position
            .exact_z_leptons(),
        Some(500),
        "planning must not commit the descent altitude"
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(24, 24),
        ground_before
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.deck_bits(24, 24),
        deck_before
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id) = jumpjet_first_descend_fixture(true);
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(runtime(&sim, id), runtime(&serial, serial_id));
    assert_eq!(actual.foot_speed, expected.foot_speed);
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(24, 24),
        serial.substrate.raw_cell_occupation.ground_bits(24, 24)
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.deck_bits(24, 24),
        serial.substrate.raw_cell_occupation.deck_bits(24, 24)
    );
}

#[test]
fn jumpjet_first_descend_admission_after_lifted_mark_stays_serial() {
    let (mut sim, rules, id) = jumpjet_first_descend_fixture(false);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let ground_before = sim.substrate.raw_cell_occupation.ground_bits(24, 24);
    let deck_before = sim.substrate.raw_cell_occupation.deck_bits(24, 24);
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    assert!(
        plans.planned_jumpjet(0).is_none(),
        "unanchored first descent admission reads the lifted-mark cell list, so it stays serial"
    );
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(entity.position.exact_z_leptons(), Some(500));
    assert!(
        !entity
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .landing_latched()
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(24, 24),
        ground_before
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.deck_bits(24, 24),
        deck_before
    );
}

#[test]
fn jumpjet_descend_after_earlier_deferred_mover_stays_serial() {
    use crate::sim::arena_fixture::rival_arena_with_size;
    let rules = jumpjet_descend_fixture_rules();
    let mut sim = rival_arena_with_size(&rules, 0xC7, 128);
    let descend_id = spawn_descending_jumpjet(&mut sim, &rules);
    let deferred_id = spawn_moving_jumpjet(&mut sim, &rules);
    let descend_slot = sim
        .substrate
        .entities
        .get_in_hot_slot(descend_id)
        .unwrap()
        .0;
    let deferred_slot = sim
        .substrate
        .entities
        .get_in_hot_slot(deferred_id)
        .unwrap()
        .0;
    let candidates = [
        MoveCandidate::new(deferred_id, deferred_slot, false),
        MoveCandidate::new(descend_id, descend_slot, false),
    ];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(committed_candidates[1].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0, 1]);
    assert!(
        plans.planned_jumpjet(1).is_none(),
        "an earlier deferred mover keeps the descent Mark pair in the serial loop"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(descend_id)
            .unwrap()
            .position
            .exact_z_leptons(),
        Some(500)
    );
    assert!(
        sim.substrate
            .entities
            .status(descend_id)
            .unwrap()
            .cell_marked()
    );
}

#[test]
fn active_jumpjet_hold_arrival_releases_air_slot_in_deferred_order_and_matches_serial() {
    let (mut sim, rules, id, cell) = jumpjet_hold_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a Hold arrival records its air-slot release and planning notify")
        .clone();
    assert_eq!(step.release_air_slots, vec![cell]);
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_DESCEND
    );
    assert_eq!(
        sim.substrate.air_slots.holder(cell.0 as u16, cell.1 as u16),
        Some(id),
        "planning must not release the air slot"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        sim.substrate.air_slots.holder(cell.0 as u16, cell.1 as u16),
        None
    );

    let (mut serial, serial_rules, serial_id, serial_cell) = jumpjet_hold_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert_eq!(
        serial
            .substrate
            .air_slots
            .holder(serial_cell.0 as u16, serial_cell.1 as u16),
        None
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
}

#[test]
fn active_jumpjet_hold_deployer_replays_tail_unmark_and_matches_serial() {
    let (mut sim, rules, id, _) = jumpjet_deploy_hold_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(sim.substrate.occupancy.contains_entity(24, 24, id));
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a deployer's Hold arrival records its tail unmark")
        .clone();
    assert!(!step.mark_remove);
    assert!(!step.mark_put);
    assert!(step.tail_mark_remove);
    assert!(step.arrival_notify);
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(!sim.substrate.occupancy.contains_entity(24, 24, id));

    let (mut serial, serial_rules, serial_id, _) = jumpjet_deploy_hold_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
}

#[test]
fn active_jumpjet_hold_balloon_hover_replays_tail_unmark_and_matches_serial() {
    let setup = || {
        let (mut sim, rules, id, cell) = jumpjet_hold_fixture();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .set_balloon_hover_for_test(true);
        (sim, rules, id, cell)
    };
    let (mut sim, rules, id, _cell) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(sim.substrate.occupancy.contains_entity(24, 24, id));
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a hovering unit's Hold arrival records its tail unmark")
        .clone();
    assert!(!step.mark_remove);
    assert!(!step.mark_put);
    assert!(step.tail_mark_remove);
    assert!(step.arrival_notify);
    assert!(step.release_air_slots.is_empty());
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(sim.substrate.air_slots.holder(24, 24), Some(id));
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(!sim.substrate.occupancy.contains_entity(24, 24, id));

    let (mut serial, serial_rules, serial_id, serial_cell) = setup();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.air_slots.holder(24, 24),
        serial
            .substrate
            .air_slots
            .holder(serial_cell.0 as u16, serial_cell.1 as u16)
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
}

#[test]
fn active_jumpjet_hold_reopen_releases_air_slots_in_deferred_order_and_matches_serial() {
    use crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE;
    let setup = || {
        let (mut sim, rules, id, cell) = jumpjet_hold_fixture();
        let destination = DriveCoord {
            x: 28 * 256 + 128,
            y: 24 * 256 + 128,
            z: 0,
        };
        {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            let runtime = entity
                .locomotor
                .as_mut()
                .unwrap()
                .jumpjet_runtime_mut()
                .unwrap();
            *runtime = runtime.clone().with_destination_for_test(destination);
        }
        Simulation::aircraft_tracker_update_cell(&sim.session, &mut sim.substrate, id, (23, 24));
        assert!(sim.substrate.set_cell_air_slot(cell, None));
        assert!(sim.substrate.set_cell_air_slot((23, 24), Some(id)));
        (sim, rules, id, cell)
    };
    let (mut sim, rules, id, cell) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("reopening a Hold cruise records both air-slot releases")
        .clone();
    assert_eq!(step.runtime.phase(), STATE_TRANSLATE);
    assert_eq!(step.release_air_slots, vec![(23, 24), cell]);
    assert_eq!(
        sim.substrate.air_slots.holder(23, 24),
        Some(id),
        "planning must not release the cached tracker slot"
    );
    assert_eq!(
        sim.substrate.air_slots.holder(cell.0 as u16, cell.1 as u16),
        None,
        "planning must not release the current cell slot"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(sim.substrate.air_slots.holder(23, 24), None);

    let (mut serial, serial_rules, serial_id, serial_cell) = setup();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert_eq!(serial.substrate.air_slots.holder(23, 24), None);
    assert_eq!(
        serial
            .substrate
            .air_slots
            .holder(serial_cell.0 as u16, serial_cell.1 as u16),
        None
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    let frame = sim.session.binary_frame();
    assert_eq!(
        sim.substrate.entities.body_facing_current(id, frame),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, frame),
    );
}

#[test]
fn active_jumpjet_hold_crossing_replays_tail_unmark_and_matches_serial() {
    let setup = || {
        let (mut sim, rules, id, _cell) = jumpjet_hold_fixture();
        let destination = DriveCoord {
            x: 28 * 256 + 128,
            y: 24 * 256 + 128,
            z: 0,
        };
        let loco = sim
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        let runtime = loco.jumpjet_runtime_mut().unwrap();
        let mut flight = runtime.flight();
        flight.set_current_speed_bits_for_test(300.0_f64.to_bits());
        flight.facing_mut().snap(0x4000, 0);
        *runtime = runtime
            .clone()
            .with_destination_for_test(destination)
            .with_flight_for_test(flight);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a moving Hold crossing plans its tail unmark")
        .clone();
    assert_eq!((step.location.x / 256, step.location.y / 256), (25, 24));
    assert!(step.tail_mark_remove && !step.mark_remove);
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (actual.position.rx(), actual.position.ry()),
        (25, 24),
        "the fixture must cross out of its Hold cell",
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(25, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(25, 24, serial_id)
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
}

#[test]
fn active_jumpjet_infantry_hold_target_facing_is_pure_and_matches_serial() {
    let (mut sim, rules, id, _target) = jumpjet_infantry_hold_target_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let frame = sim.session.binary_frame();
    let initial_runtime = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap()
        .clone();
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true], "a target-facing Hold frame is pure");
    assert!(
        deferred.is_empty(),
        "a target-facing Hold frame must not enter the serial loop"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_ne!(
        actual_runtime, &initial_runtime,
        "the target-facing snap must change the Jumpjet facing"
    );

    let (mut serial, serial_rules, serial_id, _) = jumpjet_infantry_hold_target_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.body_facing_current(id, frame),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, frame)
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(24, 24),
        serial.substrate.raw_cell_occupation.ground_bits(24, 24)
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.deck_bits(24, 24),
        serial.substrate.raw_cell_occupation.deck_bits(24, 24)
    );
}

#[test]
fn active_jumpjet_same_cell_translate_with_open_topped_followers_replays_in_deferred_order_and_matches_serial()
 {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 25 * 256 + 200,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id, rider) = jumpjet_translate_follows_fixture(start, destination);
    let rider_before = {
        let rider_entity = sim.substrate.entities.get(rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a same-cell Jumpjet translation with followers records its location tail")
        .clone();
    assert!(step.follows_tail);
    let rider_planned = {
        let rider_entity = sim.substrate.entities.get(rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    assert_eq!(
        rider_planned, rider_before,
        "planning must not move the open-topped rider"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );
    let rider_actual = {
        let rider_entity = sim.substrate.entities.get(rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    assert_eq!(
        rider_actual, actual_xyz,
        "the deferred follower tail moves the rider with the Jumpjet"
    );

    let (mut serial, serial_rules, serial_id, serial_rider) =
        jumpjet_translate_follows_fixture(start, destination);
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_xyz = (
        expected.position.rx(),
        expected.position.ry(),
        expected.position.exact_z_leptons(),
    );
    let serial_rider_entity = serial.substrate.entities.get(serial_rider).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().jumpjet_runtime(),
        expected.locomotor.as_ref().unwrap().jumpjet_runtime()
    );
    assert_eq!(actual_xyz, expected_xyz);
    assert_eq!(
        rider_actual,
        (
            serial_rider_entity.position.rx(),
            serial_rider_entity.position.ry(),
            serial_rider_entity.position.exact_z_leptons()
        )
    );
}

#[test]
fn active_jumpjet_same_cell_translate_is_pure_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 25 * 256 + 200,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = jumpjet_translate_fixture(start, destination);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "same-cell Jumpjet translation is pure"
    );
    assert!(
        deferred.is_empty(),
        "same-cell Jumpjet translation must not enter serial loop"
    );
    let frame = sim.session.binary_frame();
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = jumpjet_translate_fixture(start, destination);
    let mut effects = crate::sim::world::FrameEffects::default();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut effects,
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.body_facing_current(id, frame),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, frame)
    );
}

#[test]
fn selected_jumpjet_visibility_tail_replays_in_deferred_order_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 25 * 256 + 200,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = jumpjet_translate_fixture(start, destination);
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .set_owner_for_test(russians);
    sim.session.set_current_house_for_test(Some(americans));
    sim.fog = crate::sim::vision::FogState::new(32, 32);
    sim.substrate.entities.set_selected_for_test(id, true);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a selected Jumpjet over shroud records its visibility tail")
        .clone();
    assert!(step.visibility_tail);
    assert!(
        sim.substrate.entities.is_selected(id),
        "planning must not deselect the Jumpjet"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(!sim.substrate.entities.is_selected(id));

    let (mut serial, serial_rules, serial_id) = jumpjet_translate_fixture(start, destination);
    let serial_americans = serial.interner.intern("Americans");
    let serial_russians = serial.interner.intern("Russians");
    serial
        .substrate
        .entities
        .get_mut(serial_id)
        .unwrap()
        .set_owner_for_test(serial_russians);
    serial
        .session
        .set_current_house_for_test(Some(serial_americans));
    serial.fog = crate::sim::vision::FogState::new(32, 32);
    serial
        .substrate
        .entities
        .set_selected_for_test(serial_id, true);
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert!(!serial.substrate.entities.is_selected(serial_id));
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual.locomotor.as_ref().unwrap().jumpjet_runtime(),
        expected.locomotor.as_ref().unwrap().jumpjet_runtime()
    );
}

#[test]
fn active_jumpjet_cell_crossing_is_pure_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 250,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 26 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = jumpjet_translate_fixture(start, destination);
    sim.foot_mark_remove(id, &rules, Some(rules.overlay_registry()));
    sim.substrate
        .entities
        .status_mut(id)
        .unwrap()
        .set_in_playfield_for_test(true);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "side-effect-free Jumpjet cell crossing is pure"
    );
    assert!(
        deferred.is_empty(),
        "Jumpjet cell crossing must not enter serial loop"
    );
    let frame = sim.session.binary_frame();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        (actual.position.rx(), actual.position.ry()),
        (25, 24),
        "the step must actually cross into the next cell"
    );
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = jumpjet_translate_fixture(start, destination);
    serial.foot_mark_remove(
        serial_id,
        &serial_rules,
        Some(serial_rules.overlay_registry()),
    );
    serial
        .substrate
        .entities
        .status_mut(serial_id)
        .unwrap()
        .set_in_playfield_for_test(true);
    let mut effects = crate::sim::world::FrameEffects::default();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut effects,
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(actual.air_spatial_bucket(), expected.air_spatial_bucket());
    assert_eq!(
        actual.air_spatial_enter_order(),
        expected.air_spatial_enter_order()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.body_facing_current(id, frame),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, frame)
    );
}

#[test]
fn active_jumpjet_marked_cell_crossing_plans_ordered_tail_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 250,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 26 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = jumpjet_translate_fixture(start, destination);
    sim.substrate
        .entities
        .status_mut(id)
        .unwrap()
        .set_in_playfield_for_test(true);
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(sim.substrate.occupancy.contains_entity(24, 24, id));
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a marked Jumpjet crossing records its ordered cell-change tail")
        .clone();
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(sim.substrate.occupancy.contains_entity(24, 24, id));
    assert_eq!(sim.substrate.entities.get(id).unwrap().position.rx(), 24);
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let frame = sim.session.binary_frame();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        (actual.position.rx(), actual.position.ry()),
        (25, 24),
        "the marked Jumpjet must cross into the next cell"
    );
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = jumpjet_translate_fixture(start, destination);
    serial
        .substrate
        .entities
        .status_mut(serial_id)
        .unwrap()
        .set_in_playfield_for_test(true);
    let mut effects = crate::sim::world::FrameEffects::default();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut effects,
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(actual.air_spatial_bucket(), expected.air_spatial_bucket());
    assert_eq!(
        actual.air_spatial_enter_order(),
        expected.air_spatial_enter_order()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
    assert_eq!(
        sim.substrate.entities.body_facing_current(id, frame),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, frame)
    );
}

#[test]
fn active_jumpjet_ground_takeoff_plans_tracker_add_and_matches_serial() {
    let (mut sim, rules, id) = jumpjet_takeoff_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().air_tracker_cell(),
        (0, 0)
    );
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a landed take-off records its tracker add")
        .clone();
    assert!(step.tracker_add);
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_ASCEND
    );
    assert_eq!(step.facing, Some(0x4000));
    assert_eq!(
        step.runtime
            .flight()
            .facing()
            .current(sim.session.binary_frame()),
        0x4000
    );
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().air_tracker_cell(),
        (0, 0),
        "planning must not add the air tracker"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(actual.air_tracker_cell(), (24, 24));
    assert_eq!(
        sim.substrate.entities.body_facing_current(id, 0),
        Some(0x4000)
    );
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = jumpjet_takeoff_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(actual.air_spatial_bucket(), expected.air_spatial_bucket());
    assert_eq!(
        actual.air_spatial_enter_order(),
        expected.air_spatial_enter_order()
    );
    assert_eq!(
        sim.substrate.entities.body_facing_current(id, 0),
        serial.substrate.entities.body_facing_current(serial_id, 0)
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
}

#[test]
fn active_jumpjet_ascend_frame_replays_mark_pair_and_matches_serial() {
    let (mut sim, rules, id) = jumpjet_ascend_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(sim.substrate.occupancy.contains_entity(24, 24, id));
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a mid-air ascend frame records its lifted Mark pair")
        .clone();
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_ASCEND
    );
    assert_eq!(step.location.z, 55);
    assert!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        "planning must not remove the cell mark"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .position
            .exact_z_leptons(),
        Some(50),
        "planning must not commit the climb altitude"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (24, 24, Some(55))
    );
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(sim.substrate.occupancy.contains_entity(24, 24, id));
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = jumpjet_ascend_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
}

#[test]
fn active_jumpjet_ascend_gate_same_cell_transition_replays_tail_mark_and_matches_serial() {
    let (mut sim, rules, id) = jumpjet_ascend_gate_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(sim.substrate.occupancy.contains_entity(24, 24, id));
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("the ascend gate's same-cell transition records its tail unmark")
        .clone();
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert!(step.tail_mark_remove);
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE
    );
    assert_eq!(step.location.z, 130);
    assert!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        "planning must not remove the cell mark"
    );
    assert!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        "planning must not unlink the owner from its cell"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (24, 24, Some(130))
    );
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(
        !sim.substrate.occupancy.contains_entity(24, 24, id),
        "the gate's tail unmark leaves the byte set but unlinks the cell list"
    );
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = jumpjet_ascend_gate_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
}

#[test]
fn active_jumpjet_ascend_gate_crossing_away_plans_facing_and_speed_and_matches_serial() {
    let setup = || {
        jumpjet_ascend_fixture_at(
            125,
            DriveCoord {
                x: 26 * 256 + 128,
                y: 24 * 256 + 128,
                z: 0,
            },
        )
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("an ascend gate crossing away from the destination plans its speed and facing")
        .clone();
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_ASCEND
    );
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert!(!step.tail_mark_remove);
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual_runtime,
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
}

#[test]
fn active_jumpjet_ascend_cruise_claim_plans_air_slot_and_matches_serial() {
    let (mut sim, rules, id) = jumpjet_ascend_cruise_fixture();
    let initial_layer = sim.display_layers().layer_of(id).unwrap();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert_eq!(sim.substrate.air_slots.holder(24, 24), None);
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("the ascend cruise gate records its slot claim and tail unmark")
        .clone();
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert!(step.tail_mark_remove);
    assert_eq!(step.claim_air_slot, Some((24, 24)));
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD
    );
    assert_eq!(step.location.z, 500);
    assert_eq!(
        sim.substrate.air_slots.holder(24, 24),
        None,
        "planning must not claim the air slot"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual_layer = sim.display_layers().layer_of(id).unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (24, 24, Some(500))
    );
    assert_eq!(sim.substrate.air_slots.holder(24, 24), Some(id));
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(!sim.substrate.occupancy.contains_entity(24, 24, id));
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = jumpjet_ascend_cruise_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected_layer = serial.display_layers().layer_of(serial_id).unwrap();
    assert_ne!(
        expected_layer, initial_layer,
        "the cruise gate frame must exercise a display-layer change"
    );
    assert_eq!(
        actual_layer, expected_layer,
        "the planned Jumpjet step must run the display-layer tail"
    );
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(sim.substrate.air_slots.holder(24, 24), Some(id));
    assert_eq!(
        sim.substrate.air_slots.holder(24, 24),
        serial.substrate.air_slots.holder(24, 24)
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
}

#[test]
fn active_jumpjet_descend_cell_crossing_replays_mark_pair_and_matches_serial() {
    let (mut sim, rules, id) = jumpjet_descend_crossing_fixture();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(sim.substrate.occupancy.contains_entity(24, 24, id));
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a descending Jumpjet crossing records its lifted Mark pair")
        .clone();
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_DESCEND
    );
    assert_eq!(step.location.x, 25 * 256 + 1);
    assert_eq!(step.location.z, 495);
    assert!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        "planning must not remove the cell mark"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .position
            .exact_z_leptons(),
        Some(500),
        "planning must not commit the descent altitude"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!((actual.position.rx(), actual.position.ry()), (25, 24));
    assert_eq!(actual.position.exact_z_leptons(), Some(495));
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(!sim.substrate.occupancy.contains_entity(24, 24, id));
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = jumpjet_descend_crossing_fixture();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(25, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(25, 24, serial_id)
    );
}

#[test]
fn active_jumpjet_cell_crossing_with_sensor_already_at_destination_is_pure() {
    let start = DriveCoord {
        x: 24 * 256 + 250,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 26 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = jumpjet_sensor_fixture(start, destination);
    sim.foot_mark_remove(id, &rules, Some(rules.overlay_registry()));
    sim.substrate
        .entities
        .status_mut(id)
        .unwrap()
        .set_in_playfield_for_test(true);
    // The recorded sensor deposit already sits in the cell the step enters,
    // so the airborne refresh returns before remove/add.
    sim.fog.set_unit_sensor_center(id, (25, 24));
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "a Jumpjet crossing whose sensor deposit already equals the destination is pure"
    );
    assert!(deferred.is_empty());
    assert_eq!(
        (
            sim.substrate.entities.get(id).unwrap().position.rx(),
            sim.substrate.entities.get(id).unwrap().position.ry()
        ),
        (25, 24)
    );
    assert_eq!(sim.fog.unit_sensor_center(id), Some((25, 24)));
}

#[test]
fn active_jumpjet_bucket_crossing_updates_tracker_pure_and_matches_serial() {
    let start = DriveCoord {
        x: 35 * 256 + 250,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 37 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = jumpjet_translate_fixture(start, destination);
    sim.foot_mark_remove(id, &rules, Some(rules.overlay_registry()));
    sim.substrate
        .entities
        .status_mut(id)
        .unwrap()
        .set_in_playfield_for_test(true);
    let before_bucket = sim.substrate.entities.get(id).unwrap().air_spatial_bucket();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true]);
    assert!(
        deferred.is_empty(),
        "a Jumpjet tracker bucket crossing appends purely at commit"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(actual.air_tracker_cell(), (36, 24));
    assert_ne!(actual.air_spatial_bucket(), before_bucket);
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = jumpjet_translate_fixture(start, destination);
    serial.foot_mark_remove(
        serial_id,
        &serial_rules,
        Some(serial_rules.overlay_registry()),
    );
    serial
        .substrate
        .entities
        .status_mut(serial_id)
        .unwrap()
        .set_in_playfield_for_test(true);
    let mut effects = crate::sim::world::FrameEffects::default();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut effects,
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_runtime = expected
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(actual.air_tracker_cell(), expected.air_tracker_cell());
    assert_eq!(actual.air_spatial_bucket(), expected.air_spatial_bucket());
    assert_eq!(
        actual.air_spatial_enter_order(),
        expected.air_spatial_enter_order()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
}

#[test]
fn active_jumpjet_cell_crossing_with_cell_list_link_stays_deferred() {
    let start = DriveCoord {
        x: 24 * 256 + 250,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 26 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = jumpjet_translate_fixture(start, destination);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![false]);
    assert_eq!(
        deferred,
        vec![0],
        "a cell-crossing Jumpjet still linked in its old cell runs foot pick-up serially"
    );
}

#[test]
fn active_jumpjet_cell_crossing_promotes_in_deferred_order_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 250,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 26 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, mut rules, id) = jumpjet_translate_fixture(start, destination);
    rules.general.fix_original_bugs = true;
    sim.foot_mark_remove(id, &rules, Some(rules.overlay_registry()));
    sim.substrate
        .entities
        .status_mut(id)
        .unwrap()
        .set_in_playfield_for_test(false);
    assert!(!sim.substrate.entities.status(id).unwrap().in_playfield());
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a Jumpjet crossing outside the playfield records its promotion tail")
        .clone();
    assert!(step.cell_tail);
    assert!(!step.visibility_tail);
    assert!(!sim.substrate.entities.status(id).unwrap().in_playfield());
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.substrate.entities.status(id).unwrap().in_playfield());

    let (mut serial, mut serial_rules, serial_id) = jumpjet_translate_fixture(start, destination);
    serial_rules.general.fix_original_bugs = true;
    serial.foot_mark_remove(
        serial_id,
        &serial_rules,
        Some(serial_rules.overlay_registry()),
    );
    serial
        .substrate
        .entities
        .status_mut(serial_id)
        .unwrap()
        .set_in_playfield_for_test(false);
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert!(
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .in_playfield()
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual.locomotor.as_ref().unwrap().jumpjet_runtime(),
        expected.locomotor.as_ref().unwrap().jumpjet_runtime()
    );
}

#[test]
fn active_jumpjet_arrival_replays_in_deferred_order_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 24 * 256 + 140,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = jumpjet_translate_fixture(start, destination);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a collision-free Jumpjet arrival records its planning notify")
        .clone();
    assert!(step.arrival_notify);
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_DESCEND
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE,
        "planning must not commit the arrival phase"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id) = jumpjet_translate_fixture(start, destination);
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
}

#[test]
fn active_jumpjet_water_destination_claims_air_slot_and_matches_serial() {
    let setup = || {
        let (mut sim, rules, id) = jumpjet_descend_fixture();
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        let cell = terrain.cell_mut_for_test(24, 24).unwrap();
        cell.land_type = 2;
        cell.base_land_type = 2;
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let cell = (24, 24);
    assert_eq!(sim.substrate.air_slots.holder(24, 24), None);
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a water destination records its hold claim and tail unmark")
        .clone();
    assert_eq!(
        step.runtime.phase(),
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD
    );
    assert_eq!(step.claim_air_slot, Some(cell));
    assert!(step.mark_remove);
    assert!(step.mark_put);
    assert!(step.tail_mark_remove);
    assert_eq!(
        sim.substrate.air_slots.holder(cell.0 as u16, cell.1 as u16),
        None,
        "planning must not claim the air slot"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        sim.substrate.air_slots.holder(cell.0 as u16, cell.1 as u16),
        Some(id)
    );
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    assert!(!sim.substrate.occupancy.contains_entity(24, 24, id));
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_runtime = actual
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual_runtime,
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.air_slots.holder(24, 24),
        serial.substrate.air_slots.holder(24, 24)
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.occupancy.contains_entity(24, 24, id),
        serial
            .substrate
            .occupancy
            .contains_entity(24, 24, serial_id)
    );
}

#[test]
fn active_jumpjet_targeted_arrival_claims_air_slot_in_deferred_order_and_matches_serial() {
    use crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 500,
    };
    let destination = DriveCoord {
        x: 24 * 256 + 140,
        y: 24 * 256 + 128,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = jumpjet_translate_fixture(start, destination);
        let target = sim
            .spawn_object("ROCKETCRUISE", "Americans", 26, 24, 0, &rules)
            .expect("attack target");
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(target)));
        (sim, rules, id, target)
    };
    let (mut sim, rules, id, _) = setup();
    let cell = (24, 24);
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_jumpjet(0)
        .expect("a targeted arrival records its air-slot claim and mark removal")
        .clone();
    assert_eq!(step.runtime.phase(), STATE_HOLD);
    assert_eq!(step.claim_air_slot, Some(cell));
    assert!(!step.mark_remove);
    assert!(!step.mark_put);
    assert!(step.tail_mark_remove);
    assert_eq!(
        sim.substrate.air_slots.holder(cell.0 as u16, cell.1 as u16),
        None,
        "planning must not claim the air slot"
    );
    assert!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        "planning must not remove the cell mark"
    );
    assert!(crate::sim::world::apply_planned_jumpjet_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        sim.substrate.air_slots.holder(cell.0 as u16, cell.1 as u16),
        Some(id)
    );
    assert!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        "applying replays the direct marked-byte restore after the Mark removal"
    );

    let (mut serial, serial_rules, serial_id, _) = setup();
    serial
        .tick_air_movement_with_cell_lists_one(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert_eq!(
        serial
            .substrate
            .air_slots
            .holder(cell.0 as u16, cell.1 as u16),
        Some(serial_id)
    );
    assert!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        "the serial host restores the marked status byte after the Mark removal"
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked(),
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame()),
    );
}

fn mech_turn_fixture(already_turning: bool) -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MECH\n[MECH]\nStrength=400\nSpeed=5\nROT=5\nSpeedType=Track\nMovementZone=Normal\nLocomotor={55D141B8-DB94-11D1-AC98-006008055BB5}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB5);
    let id = sim
        .spawn_object("MECH", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let frame = sim.session.binary_frame();
    {
        let (entity, facing) = sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
        *facing = FacingClass::new(0, 5);
        if already_turning {
            facing.set(0x4000, frame);
        }
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .set_step_head(Some(DriveCoord {
                x: 10 * 256 + 128 + 200,
                y: 10 * 256 + 128,
                z: 0,
            }));
    }
    (sim, rules, id)
}

#[test]
fn mech_hull_turn_wait_is_pure_noop() {
    let (mut sim, rules, id) = mech_turn_fixture(true);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "a Mech waiting behind its rotating hull is pure"
    );
    assert!(deferred.is_empty());
    let (mut serial, serial_rules, serial_id) = mech_turn_fixture(true);
    serial
        .process_ground_locomotor_for_test(
            serial_id,
            Some(&serial_rules),
            None,
            Some(&serial_rules.overlay_registry()),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(actual.foot_speed, expected.foot_speed);
    assert_eq!(
        sim.substrate.entities.body_facing_at(slot),
        serial.substrate.entities.body_facing_at(
            serial
                .substrate
                .entities
                .get_in_hot_slot(serial_id)
                .unwrap()
                .0
        )
    );
}

#[test]
fn mech_turn_start_is_pure_and_matches_serial() {
    let (mut sim, rules, id) = mech_turn_fixture(false);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "a Mech starting its hull turn is pure"
    );
    assert!(deferred.is_empty());
    let (mut serial, serial_rules, serial_id) = mech_turn_fixture(false);
    let serial_slot = serial
        .substrate
        .entities
        .get_in_hot_slot(serial_id)
        .unwrap()
        .0;
    serial
        .process_ground_locomotor_for_test(
            serial_id,
            Some(&serial_rules),
            None,
            Some(&serial_rules.overlay_registry()),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(actual.foot_speed, expected.foot_speed);
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.body_facing_at(slot),
        serial.substrate.entities.body_facing_at(serial_slot)
    );
}

fn mech_same_cell_fixture() -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MECH\n[MECH]\nStrength=400\nSpeed=5\nROT=5\nSpeedType=Track\nMovementZone=Normal\nLocomotor={55D141B8-DB94-11D1-AC98-006008055BB5}\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xB5);
    let id = sim
        .spawn_object("MECH", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let current = crate::sim::movement::ground_pose::position_world_coord(
        &sim.substrate.entities.get(id).unwrap().position,
    );
    let facing = crate::util::direction_tables::facing16_from_delta(200, 0);
    {
        let (entity, body_facing) = sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
        *body_facing = FacingClass::new(facing, 5);
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .set_step_head(Some(DriveCoord {
                x: current.x.wrapping_add(200),
                y: current.y,
                z: current.z,
            }));
    }
    sim.substrate.entities.suspend_foot_occupation(id);
    (sim, rules, id)
}

#[test]
fn mech_same_cell_step_is_pure_and_matches_serial() {
    let (mut sim, rules, id) = mech_same_cell_fixture();
    let start_xyz = crate::sim::movement::ground_pose::position_world_coord(
        &sim.substrate.entities.get(id).unwrap().position,
    );
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true], "a Mech same-cell step is pure");
    assert!(deferred.is_empty());
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_xyz = crate::sim::movement::ground_pose::position_world_coord(&actual.position);
    assert_ne!(actual_xyz, start_xyz);
    let actual_foot_speed = actual.foot_speed.clone();

    let (mut serial, serial_rules, serial_id) = mech_same_cell_fixture();
    let serial_slot = serial
        .substrate
        .entities
        .get_in_hot_slot(serial_id)
        .unwrap()
        .0;
    serial
        .process_ground_locomotor_for_test(
            serial_id,
            Some(&serial_rules),
            None,
            Some(&serial_rules.overlay_registry()),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual_xyz,
        crate::sim::movement::ground_pose::position_world_coord(&expected.position)
    );
    assert_eq!(actual_foot_speed, expected.foot_speed);
    assert_eq!(
        sim.substrate.entities.body_facing_at(slot),
        serial.substrate.entities.body_facing_at(serial_slot)
    );
}

fn hover_serial_only_type_fixture(extra: &str) -> (Simulation, RuleSet, u64) {
    use crate::util::native_x87::NativeF64Bits;
    let mut rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[VehicleTypes]\n0=HOVERIDLE\n\
         [HOVERIDLE]\nStrength=100\nSpeed=10\nSight=5\n{extra}"
    )))
    .unwrap();
    rules.general.hover_height = 100;
    rules.general.hover_bob = NativeF64Bits::from_bits(0.2_f64.to_bits());
    rules.general.gravity = 6;
    rules.general.hover_dampen = NativeF64Bits::from_bits(0.95_f64.to_bits());
    rules.general.hover_acceleration = NativeF64Bits::from_bits(0.03_f64.to_bits());
    rules.general.hover_brake = NativeF64Bits::from_bits(0.03_f64.to_bits());
    let mut sim = rival_arena(&rules, 0xC1);
    let id = sim
        .spawn_object("HOVERIDLE", "Americans", 24, 24, 0, &rules)
        .expect("hover unit");
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 4,
        y: 24 * 256 + 128,
        z: 0,
    };
    let destination = DriveCoord {
        x: 24 * 256 + 128 + 2,
        y: 24 * 256 + 128,
        z: 0,
    };
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.position.put_location(start);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Hover));
    entity
        .foot_speed
        .set_speed_fraction_native_bits(NativeF64Bits::ONE.bits());
    {
        let loco = entity.locomotor.as_mut().unwrap();
        loco.set_powered_for_test(true);
        let hover = loco.hover_runtime_mut().unwrap();
        hover.assign_destination(Some(destination));
        hover.set_head(Some(head));
        hover.set_speed_request_for_test(NativeF64Bits::ONE);
        for _ in 0..40 {
            hover.ramp_speed(false, &rules);
        }
    }
    sim.substrate.entities.suspend_foot_occupation(id);
    (sim, rules, id)
}

#[test]
fn active_balloon_hover_and_teleporter_in_cell_destinations_stay_deferred() {
    for extra in ["BalloonHover=yes\n", "Teleporter=yes\n"] {
        let (mut sim, rules, id) = hover_serial_only_type_fixture(extra);
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate::new(id, slot, false)];
        let (admitted, deferred) = {
            let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
            let plans = compute_movement_batch(&view, &candidates);
            assert!(
                plans.planned_hover(0).is_none(),
                "{extra} must keep the in-cell destination stop serial"
            );
            let mut rests = 0;
            commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
        };
        assert_eq!(admitted, vec![false], "{extra}");
        assert_eq!(deferred, vec![0], "{extra}");
    }
}

fn hover_moving_fixture(start: DriveCoord, head: DriveCoord) -> (Simulation, RuleSet, u64) {
    let (mut sim, mut rules, id) = hover_idle_fixture();
    rules.general.hover_acceleration =
        crate::util::native_x87::NativeF64Bits::from_bits(0.03_f64.to_bits());
    rules.general.hover_brake =
        crate::util::native_x87::NativeF64Bits::from_bits(0.03_f64.to_bits());
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.position.put_location(start);
    entity
        .foot_speed
        .set_speed_fraction_native_bits(crate::util::native_x87::NativeF64Bits::ONE.bits());
    let loco = entity.locomotor.as_mut().unwrap();
    loco.set_powered_for_test(true);
    let hover = loco.hover_runtime_mut().unwrap();
    hover.assign_destination(Some(head));
    hover.set_head(Some(head));
    hover.set_speed_request_for_test(crate::util::native_x87::NativeF64Bits::ONE);
    for _ in 0..40 {
        hover.ramp_speed(false, &rules);
    }
    sim.substrate.entities.suspend_foot_occupation(id);
    (sim, rules, id)
}

fn hover_moving_follows_fixture(
    start: DriveCoord,
    head: DriveCoord,
) -> (Simulation, RuleSet, u64, u64) {
    use crate::util::native_x87::NativeF64Bits;
    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=HOVERIDLE\n\
         [HOVERIDLE]\nStrength=100\nSpeed=10\nSight=5\nOpenTopped=yes\n",
    ))
    .unwrap();
    rules.general.hover_height = 100;
    rules.general.hover_bob = NativeF64Bits::from_bits(0.2_f64.to_bits());
    rules.general.gravity = 6;
    rules.general.hover_dampen = NativeF64Bits::from_bits(0.95_f64.to_bits());
    rules.general.hover_acceleration = NativeF64Bits::from_bits(0.03_f64.to_bits());
    rules.general.hover_brake = NativeF64Bits::from_bits(0.03_f64.to_bits());
    let mut sim = rival_arena(&rules, 0xC1);
    let id = sim
        .spawn_object("HOVERIDLE", "Americans", 24, 24, 0, &rules)
        .expect("hover unit");
    let rider = sim
        .spawn_object("HOVERIDLE", "Americans", 26, 24, 0, &rules)
        .expect("open-topped rider");
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.position.put_location(start);
    entity
        .foot_speed
        .set_speed_fraction_native_bits(NativeF64Bits::ONE.bits());
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Hover));
    let loco = entity.locomotor.as_mut().unwrap();
    loco.set_powered_for_test(true);
    let hover = loco.hover_runtime_mut().unwrap();
    hover.assign_destination(Some(head));
    hover.set_head(Some(head));
    hover.set_speed_request_for_test(NativeF64Bits::ONE);
    for _ in 0..40 {
        hover.ramp_speed(false, &rules);
    }
    entity
        .passenger_role_mut_for_test()
        .ensure_hold()
        .set_passengers_for_test(vec![rider]);
    sim.substrate.entities.suspend_foot_occupation(id);
    (sim, rules, id, rider)
}

#[test]
fn active_hover_same_cell_step_is_pure_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 200,
        y: 24 * 256 + 128 - 200,
        z: 0,
    };
    let (mut sim, rules, id) = hover_moving_fixture(start, head);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true], "a same-cell Hover step is pure");
    assert!(
        deferred.is_empty(),
        "a same-cell Hover step must not enter the serial loop"
    );
    let frame = sim.session.binary_frame();
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_hover = actual.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    let actual_body_facing = sim.substrate.entities.body_facing_current(id, frame);
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );

    let (mut serial, serial_rules, serial_id) = hover_moving_fixture(start, head);
    let serial_frame = serial.session.binary_frame();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_hover = expected
        .locomotor
        .as_ref()
        .unwrap()
        .hover_runtime()
        .unwrap();
    assert_eq!(actual_hover, expected_hover);
    assert_eq!(
        actual_xyz,
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual_body_facing,
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial_frame)
    );
}

#[test]
fn first_hover_move_frame_releases_occupation_in_deferred_order_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 200,
        y: 24 * 256 + 128 - 200,
        z: 0,
    };
    let (mut sim, rules, id) = hover_moving_fixture(start, head);
    sim.substrate.entities.resume_foot_occupation(id);
    Simulation::track_raw_mark_at(
        &mut sim.substrate,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        id,
        start,
        true,
        rules.ares_form(),
    );
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let start_cell = coord_cell(start);
    let start_key = RawCellKey::Real(start_cell.0 as u16, start_cell.1 as u16);
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("the first Hover moving frame records its occupation release")
        .clone();
    assert!(
        sim.substrate.entities.foot_occupation_enabled_at(slot),
        "planning must not release the location claim"
    );
    assert_ne!(
        sim.substrate
            .raw_cell_occupation
            .bits_at(start_key, MovementLayer::Ground)
            & VEHICLE_OCCUPATION_BIT,
        0
    );
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(!sim.substrate.entities.foot_occupation_enabled_at(slot));
    assert_eq!(
        sim.substrate
            .raw_cell_occupation
            .bits_at(start_key, MovementLayer::Ground)
            & VEHICLE_OCCUPATION_BIT,
        0,
        "the deferred release must clear the start cell's vehicle occupation bit"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_hover = actual.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    let actual_body_facing = sim
        .substrate
        .entities
        .body_facing_current(id, sim.session.binary_frame());
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );

    let (mut serial, serial_rules, serial_id) = hover_moving_fixture(start, head);
    serial.substrate.entities.resume_foot_occupation(serial_id);
    Simulation::track_raw_mark_at(
        &mut serial.substrate,
        &serial.map.path_grid,
        &serial.map.resolved_terrain,
        serial_id,
        start,
        true,
        serial_rules.ares_form(),
    );
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let serial_slot = serial
        .substrate
        .entities
        .get_in_hot_slot(serial_id)
        .unwrap()
        .0;
    assert!(
        !serial
            .substrate
            .entities
            .foot_occupation_enabled_at(serial_slot)
    );
    assert_eq!(
        serial
            .substrate
            .raw_cell_occupation
            .bits_at(start_key, MovementLayer::Ground)
            & VEHICLE_OCCUPATION_BIT,
        0
    );
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_hover = expected
        .locomotor
        .as_ref()
        .unwrap()
        .hover_runtime()
        .unwrap();
    assert_eq!(actual_hover, expected_hover);
    assert_eq!(
        actual_xyz,
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual_body_facing,
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
}

#[test]
fn active_hover_same_cell_step_with_open_topped_followers_replays_in_deferred_order_and_matches_serial()
 {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 200,
        y: 24 * 256 + 128 - 200,
        z: 0,
    };
    let (mut sim, rules, id, rider) = hover_moving_follows_fixture(start, head);
    let rider_before = {
        let rider_entity = sim.substrate.entities.get(rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("a same-cell Hover step with followers records its location tail")
        .clone();
    assert!(plan.follows_tail);
    let rider_planned = {
        let rider_entity = sim.substrate.entities.get(rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    assert_eq!(
        rider_planned, rider_before,
        "planning must not move the open-topped rider"
    );
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let frame = sim.session.binary_frame();
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );
    let actual_hover = actual.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    let actual_body_facing = sim.substrate.entities.body_facing_current(id, frame);
    let rider_actual = {
        let rider_entity = sim.substrate.entities.get(rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    assert_eq!(
        rider_actual, actual_xyz,
        "the deferred follower tail moves the rider with the Hover"
    );

    let (mut serial, serial_rules, serial_id, serial_rider) =
        hover_moving_follows_fixture(start, head);
    let serial_frame = serial.session.binary_frame();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    let expected_xyz = (
        expected.position.rx(),
        expected.position.ry(),
        expected.position.exact_z_leptons(),
    );
    let expected_hover = expected
        .locomotor
        .as_ref()
        .unwrap()
        .hover_runtime()
        .unwrap();
    let serial_rider_entity = serial.substrate.entities.get(serial_rider).unwrap();
    assert_eq!(actual_hover, expected_hover);
    assert_eq!(actual_xyz, expected_xyz);
    assert_eq!(
        actual_body_facing,
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial_frame)
    );
    assert_eq!(
        rider_actual,
        (
            serial_rider_entity.position.rx(),
            serial_rider_entity.position.ry(),
            serial_rider_entity.position.exact_z_leptons()
        )
    );
}

#[test]
fn active_hover_same_cell_step_with_fix_enabled_is_pure_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 200,
        y: 24 * 256 + 128 - 200,
        z: 0,
    };
    let (mut sim, mut rules, id) = hover_moving_fixture(start, head);
    rules.general.fix_original_bugs = true;
    assert!(rules.blocks_hover_slide_into_impassable());
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "a same-cell Hover step stays pure with FixOriginalBugs"
    );
    assert!(deferred.is_empty());
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );
    let actual_hover = actual.locomotor.as_ref().unwrap().hover_runtime().unwrap();

    let (mut serial, mut serial_rules, serial_id) = hover_moving_fixture(start, head);
    serial_rules.general.fix_original_bugs = true;
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual_xyz,
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual_hover,
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .hover_runtime()
            .unwrap()
    );
}

#[test]
fn active_hover_same_cell_step_with_shove_turn_is_pure_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 200,
        y: 24 * 256 + 128 - 200,
        z: 0,
    };
    let (mut sim, rules, id) = hover_moving_fixture(start, head);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .hover_runtime_mut()
        .unwrap()
        .set_shove_for_test(true, 3);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "a same-cell Hover step with a shove turn is pure"
    );
    assert!(deferred.is_empty());
    let frame = sim.session.binary_frame();
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );
    let actual_hover = actual.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    let actual_body_facing = sim.substrate.entities.body_facing_current(id, frame);

    let (mut serial, serial_rules, serial_id) = hover_moving_fixture(start, head);
    serial
        .substrate
        .entities
        .get_mut(serial_id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .hover_runtime_mut()
        .unwrap()
        .set_shove_for_test(true, 3);
    let serial_frame = serial.session.binary_frame();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual_xyz,
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual_hover,
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .hover_runtime()
            .unwrap()
    );
    assert_eq!(
        actual_body_facing,
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial_frame)
    );
    assert!(actual_hover.is_shove_turning());
    assert_eq!(
        actual_hover.shove_steps(),
        2,
        "the shove turn paid one step"
    );
}

#[test]
fn active_hover_cell_crossing_replays_in_deferred_order_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128,
        y: 23 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = hover_moving_fixture(start, head);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let old_key = RawCellKey::Real(24, 24);
    let new_key = RawCellKey::Real(24, 23);
    assert_ne!(
        sim.substrate
            .raw_cell_occupation
            .bits_at(old_key, MovementLayer::Ground)
            & VEHICLE_OCCUPATION_BIT,
        0
    );
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("a cross-cell Hover step records its Mark pair and destination cell")
        .clone();
    assert!(plan.cross_cell);
    assert_eq!(
        plan.location.map(coord_cell),
        Some((24, 23)),
        "the planned step crosses to the head's cell"
    );
    assert_eq!(
        sim.substrate
            .raw_cell_occupation
            .bits_at(old_key, MovementLayer::Ground)
            & VEHICLE_OCCUPATION_BIT,
        0x20,
        "planning must not remove the old cell's Mark"
    );
    assert_eq!(
        sim.substrate
            .raw_cell_occupation
            .bits_at(new_key, MovementLayer::Ground)
            & VEHICLE_OCCUPATION_BIT,
        0,
        "planning must not add the new cell's Mark"
    );
    assert_eq!(
        coord_cell(crate::sim::movement::ground_pose::position_world_coord(
            &sim.substrate.entities.get(id).unwrap().position
        )),
        (24, 24)
    );
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        coord_cell(crate::sim::movement::ground_pose::position_world_coord(
            &sim.substrate.entities.get(id).unwrap().position
        )),
        (24, 23),
        "the deferred commit moves the Hover into the destination cell"
    );

    let (mut serial, serial_rules, serial_id) = hover_moving_fixture(start, head);
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    for key in [old_key, new_key] {
        for layer in [MovementLayer::Ground, MovementLayer::Bridge] {
            assert_eq!(
                sim.substrate.raw_cell_occupation.bits_at(key, layer),
                serial.substrate.raw_cell_occupation.bits_at(key, layer)
            );
        }
    }
}

#[test]
fn active_hover_simple_arrival_resumes_occupation_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 4,
        y: 24 * 256 + 128,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = hover_moving_fixture(start, head);
        let hover = sim
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .hover_runtime_mut()
            .unwrap();
        hover.assign_destination(None);
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    assert!(!sim.substrate.entities.foot_occupation_enabled_at(slot));
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("a coasting arrival records its occupation resume and cleared head")
        .clone();
    assert!(plan.resume_occupation);
    assert_eq!(plan.release_occupation, None);
    assert!(plan.runtime.head().is_none());
    assert!(
        !sim.substrate.entities.foot_occupation_enabled_at(slot),
        "planning must not resume the location claim"
    );
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(
        sim.substrate.entities.foot_occupation_enabled_at(slot),
        "the deferred arrival resumes the location claim"
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    assert_eq!(
        sim.substrate.entities.foot_occupation_enabled_at(slot),
        serial.substrate.entities.foot_occupation_enabled_at(
            serial
                .substrate
                .entities
                .get_in_hot_slot(serial_id)
                .unwrap()
                .0
        )
    );
}

#[test]
fn active_hover_arrival_with_away_radio_contact_plans_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 4,
        y: 24 * 256 + 128,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = hover_moving_fixture(start, head);
        let contact = sim
            .spawn_object("HOVERIDLE", "Americans", 26, 24, 0, &rules)
            .expect("radio contact unit");
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .hover_runtime_mut()
            .unwrap()
            .assign_destination(None);
        entity.seldom.radio_contacts.set_capacity(1);
        entity.seldom.radio_contacts.set_slot(0, contact);
        (sim, rules, id, contact)
    };
    let (mut sim, rules, id, contact) = setup();
    assert!(sim.substrate.entities.is_object_alive(contact));
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &mut sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("an away radio contact still lets the arrival step")
        .clone();
    assert!(plan.resume_occupation);
    assert!(!plan.stop_at_destination);
    assert!(plan.runtime.head().is_none());
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id, _) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    assert_eq!(
        sim.substrate.entities.foot_occupation_enabled_at(slot),
        serial.substrate.entities.foot_occupation_enabled_at(
            serial
                .substrate
                .entities
                .get_in_hot_slot(serial_id)
                .unwrap()
                .0
        )
    );
}

#[test]
fn active_hover_in_cell_destination_arrival_stops_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 4,
        y: 24 * 256 + 128,
        z: 0,
    };
    let destination = DriveCoord {
        x: 24 * 256 + 128 + 2,
        y: 24 * 256 + 128,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = hover_moving_fixture(start, head);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        assert!(entity.navigation.nav_com().is_none());
        let hover = entity
            .locomotor
            .as_mut()
            .unwrap()
            .hover_runtime_mut()
            .unwrap();
        hover.assign_destination(Some(destination));
        assert_ne!(hover.destination(), hover.head());
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &mut sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("an in-cell destination arrival records its stop")
        .clone();
    assert!(plan.resume_occupation);
    assert!(plan.stop_at_destination);
    assert_eq!(plan.release_occupation, None);
    assert!(plan.runtime.destination().is_none());
    assert!(plan.runtime.head().is_none());
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    assert_eq!(
        sim.substrate.entities.foot_occupation_enabled_at(slot),
        serial.substrate.entities.foot_occupation_enabled_at(
            serial
                .substrate
                .entities
                .get_in_hot_slot(serial_id)
                .unwrap()
                .0
        )
    );
}

#[test]
fn active_hover_in_cell_destination_with_navcom_replays_null_destination() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 4,
        y: 24 * 256 + 128,
        z: 0,
    };
    let destination = DriveCoord {
        x: 24 * 256 + 128 + 2,
        y: 24 * 256 + 128,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = hover_moving_fixture(start, head);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        let hover = entity
            .locomotor
            .as_mut()
            .unwrap()
            .hover_runtime_mut()
            .unwrap();
        hover.assign_destination(Some(destination));
        entity
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(26, 24)));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &mut sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("a NavCom-bearing in-cell destination arrival records its stop")
        .clone();
    assert!(plan.stop_at_destination);
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .nav_com()
            .is_some(),
        "planning must leave the NavCom untouched"
    );
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .nav_com()
            .is_none()
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    assert_eq!(
        sim.substrate.entities.foot_occupation_enabled_at(slot),
        serial.substrate.entities.foot_occupation_enabled_at(
            serial
                .substrate
                .entities
                .get_in_hot_slot(serial_id)
                .unwrap()
                .0
        )
    );
}

#[test]
fn active_hover_in_cell_restart_sets_full_speed_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 100,
        y: 24 * 256 + 128,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = hover_moving_fixture(start, head);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        let hover = entity
            .locomotor
            .as_mut()
            .unwrap()
            .hover_runtime_mut()
            .unwrap();
        hover.assign_destination(None);
        hover.set_head(Some(head));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("a stopped Hover facing its in-cell head records the restart")
        .clone();
    assert!(plan.set_full_speed);
    assert_eq!(plan.release_head, Some(head));
    assert!(plan.runtime.head().is_none());
    assert!(!plan.cross_cell);
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .foot_speed
            .native_applied_fraction()
            .bits()
            == crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO.bits(),
        "planning must not set the owner's speed fraction"
    );
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .foot_speed
            .native_applied_fraction()
            .bits(),
        crate::util::native_x87::NativeF64Bits::ONE.bits(),
        "the deferred restart sets the owner's speed fraction to one"
    );

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    let raw = |s: &Simulation, owner: u64| {
        let cell = coord_cell(crate::sim::movement::ground_pose::position_world_coord(
            &s.substrate.entities.get(owner).unwrap().position,
        ));
        s.substrate.raw_cell_occupation.bits_at(
            RawCellKey::Real(cell.0 as u16, cell.1 as u16),
            MovementLayer::Ground,
        )
    };
    assert_eq!(raw(&sim, id), raw(&serial, serial_id));
}

#[test]
fn active_hover_in_cell_destination_restart_stops_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 + 128 + 4,
        y: 24 * 256 + 128,
        z: 0,
    };
    let destination = DriveCoord {
        x: 24 * 256 + 128 + 2,
        y: 24 * 256 + 128,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = hover_moving_fixture(start, head);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        let hover = entity
            .locomotor
            .as_mut()
            .unwrap()
            .hover_runtime_mut()
            .unwrap();
        hover.assign_destination(Some(destination));
        hover.set_head(Some(head));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &mut sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("a stopped Hover restarting at its in-cell destination records the stop")
        .clone();
    assert!(plan.stop_at_destination);
    assert!(plan.set_full_speed);
    assert_eq!(plan.release_head, Some(head));
    assert!(plan.runtime.destination().is_none());
    assert!(plan.runtime.head().is_none());
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .foot_speed
            .native_applied_fraction()
            .bits(),
        serial
            .substrate
            .entities
            .get(serial_id)
            .unwrap()
            .foot_speed
            .native_applied_fraction()
            .bits()
    );
}

#[test]
fn active_hover_in_cell_destination_restart_with_away_head_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 26 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let destination = DriveCoord {
        x: 24 * 256 + 128 + 2,
        y: 24 * 256 + 128,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = hover_moving_fixture(start, head);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        let hover = entity
            .locomotor
            .as_mut()
            .unwrap()
            .hover_runtime_mut()
            .unwrap();
        hover.assign_destination(Some(destination));
        hover.set_head(Some(head));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &mut sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("a stopped Hover with an away head still records the in-cell destination stop")
        .clone();
    assert!(plan.stop_at_destination);
    assert!(plan.set_full_speed);
    assert_eq!(plan.release_head, None);
    assert!(plan.runtime.destination().is_none());
    assert_eq!(plan.runtime.head(), Some(head));
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
}

#[test]
fn active_hover_in_cell_destination_restart_arrival_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 4,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 24 * 256 - 4,
        y: 24 * 256 + 128,
        z: 0,
    };
    let destination = DriveCoord {
        x: 24 * 256 + 6,
        y: 24 * 256 + 128,
        z: 0,
    };
    let setup = || {
        let (mut sim, rules, id) = hover_moving_fixture(start, head);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        let hover = entity
            .locomotor
            .as_mut()
            .unwrap()
            .hover_runtime_mut()
            .unwrap();
        hover.assign_destination(Some(destination));
        hover.set_head(Some(head));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &mut sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("a stopped Hover restarting through an away-head arrival plans the step")
        .clone();
    assert!(plan.stop_at_destination);
    assert!(plan.set_full_speed);
    assert!(plan.resume_occupation);
    assert_eq!(plan.release_head, None);
    assert!(plan.runtime.destination().is_none());
    assert!(plan.runtime.head().is_none());
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    let serial_slot = serial
        .substrate
        .entities
        .get_in_hot_slot(serial_id)
        .unwrap()
        .0;
    assert_eq!(
        sim.substrate.entities.foot_occupation_enabled_at(slot),
        serial
            .substrate
            .entities
            .foot_occupation_enabled_at(serial_slot)
    );
}

#[test]
fn active_hover_pinned_refused_slide_plans_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 255,
        y: 24 * 256 + 128,
        z: 100,
    };
    let head = DriveCoord {
        x: 26 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let prepare = || {
        use crate::rules::terrain_rules::LandType;
        let (mut sim, mut rules, id) = hover_moving_fixture(start, head);
        rules.general.fix_original_bugs = true;
        assert!(rules.blocks_hover_slide_into_impassable());
        let rock = rules
            .terrain_rules
            .semantics_for_land_type(LandType::Rock.as_index())
            .expect("Rock land semantics");
        let mut terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
        let cell = terrain.cell_mut_for_test(25, 24).unwrap();
        cell.land_type = LandType::Rock.as_index();
        cell.speed_costs = rock.speed_costs;
        cell.ground_walk_blocked = rock.ground_blocked;
        cell.base_ground_walk_blocked = rock.ground_blocked;
        cell.base_build_blocked = !rock.buildable;
        cell.base_land_type = cell.land_type;
        cell.base_speed_costs = cell.speed_costs;
        cell.zone_type = crate::map::resolved_terrain::recalc_zone_type(
            false,
            None,
            cell.land_type,
            cell.speed_costs.wheel,
            None,
        );
        sim.install_resolved_terrain_for_new_map(terrain);
        assert!(sim.rebuild_dynamic_navigation(&rules));
        (sim, rules, id)
    };
    let (mut sim, rules, id) = prepare();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &mut sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let plan = plans
        .planned_hover(0)
        .expect("a pinned refused Hover step records its stop")
        .clone();
    assert!(plan.refused_stop.is_some());
    assert!(!plan.cross_cell);
    assert!(crate::sim::movement::hover::apply_planned_hover_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let (mut serial, serial_rules, serial_id) = prepare();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actual = sim.substrate.entities.get(id).unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().hover_runtime(),
        expected.locomotor.as_ref().unwrap().hover_runtime()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(id, sim.session.binary_frame()),
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, serial.session.binary_frame())
    );
    let mark = |s: &Simulation, _owner: u64, cell: (u16, u16)| {
        s.substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Real(cell.0, cell.1), MovementLayer::Ground)
    };
    assert_eq!(mark(&sim, id, (25, 24)), mark(&serial, serial_id, (25, 24)));
    assert_eq!(mark(&sim, id, (26, 24)), mark(&serial, serial_id, (26, 24)));
}

fn tunnel_moving_fixture(
    state: crate::sim::movement::tunnel_movement::TunnelState,
    start: DriveCoord,
    destination: DriveCoord,
    dig_timer_frames: i32,
) -> (Simulation, RuleSet, u64) {
    tunnel_moving_fixture_with_mark(state, start, destination, dig_timer_frames, false)
}

fn tunnel_marked_fixture(
    state: crate::sim::movement::tunnel_movement::TunnelState,
    start: DriveCoord,
    destination: DriveCoord,
    dig_timer_frames: i32,
) -> (Simulation, RuleSet, u64) {
    tunnel_moving_fixture_with_mark(state, start, destination, dig_timer_frames, true)
}

fn tunnel_moving_fixture_with_mark(
    state: crate::sim::movement::tunnel_movement::TunnelState,
    start: DriveCoord,
    destination: DriveCoord,
    dig_timer_frames: i32,
    keep_marked: bool,
) -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=TUNNELMOVE\n\
         [TUNNELMOVE]\nStrength=300\nSpeed=10\nROT=8\nSight=5\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xD1);
    let id = sim
        .spawn_object("TUNNELMOVE", "Americans", 24, 24, 0, &rules)
        .expect("tunnel");
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.position.put_location(start);
        entity
            .foot_speed
            .set_speed_fraction_native_bits(crate::util::native_x87::NativeF64Bits::ONE.bits());
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Tunnel);
        let runtime = loco.tunnel_runtime_mut().expect("tunnel runtime");
        runtime.set_state(state);
        runtime.set_destination(destination);
        if dig_timer_frames > 0 {
            runtime.start_dig_timer(0, dig_timer_frames);
        }
        entity.locomotor = Some(loco);
    }
    if !keep_marked {
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(false);
    }
    (sim, rules, id)
}

fn tunnel_follows_fixture(
    state: crate::sim::movement::tunnel_movement::TunnelState,
    start: DriveCoord,
    destination: DriveCoord,
) -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=TUNNELMOVE\n\
         [TUNNELMOVE]\nStrength=300\nSpeed=10\nROT=8\nSight=5\nOpenTopped=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0xD2);
    let id = sim
        .spawn_object("TUNNELMOVE", "Americans", 24, 24, 0, &rules)
        .expect("tunnel");
    let rider = sim
        .spawn_object("TUNNELMOVE", "Americans", 26, 24, 0, &rules)
        .expect("open-topped rider");
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.position.put_location(start);
        entity
            .foot_speed
            .set_speed_fraction_native_bits(crate::util::native_x87::NativeF64Bits::ONE.bits());
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Tunnel);
        let runtime = loco.tunnel_runtime_mut().expect("tunnel runtime");
        runtime.set_state(state);
        runtime.set_destination(destination);
        entity.locomotor = Some(loco);
        entity
            .passenger_role_mut_for_test()
            .ensure_hold()
            .set_passengers_for_test(vec![rider]);
    }
    sim.substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(false);
    (sim, rules, id, rider)
}

#[test]
fn tunnel_location_step_with_open_topped_followers_replays_in_deferred_order_and_matches_serial() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z,
    };
    let destination = DriveCoord {
        x: 30 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id, rider) =
        tunnel_follows_fixture(TunnelState::Digging, start, destination);
    let rider_before = {
        let rider_entity = sim.substrate.entities.get(rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_tunnel(0)
        .expect("an unmarked Tunnel with followers records its location tail");
    assert!(step.follows_tail);
    let rider_planned = {
        let rider_entity = sim.substrate.entities.get(rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    assert_eq!(
        rider_planned, rider_before,
        "planning must not move the open-topped rider"
    );
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut false,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = {
        let entity = sim.substrate.entities.get(id).unwrap();
        (
            entity.position.rx(),
            entity.position.ry(),
            entity.position.exact_z_leptons(),
        )
    };
    let actual_runtime = *sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap();
    let rider_actual = {
        let rider_entity = sim.substrate.entities.get(rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    assert_eq!(
        rider_actual, actual,
        "the deferred follower tail moves the open-topped rider with the Tunnel"
    );

    let (mut serial, serial_rules, serial_id, serial_rider) =
        tunnel_follows_fixture(TunnelState::Digging, start, destination);
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = {
        let entity = serial.substrate.entities.get(serial_id).unwrap();
        (
            entity.position.rx(),
            entity.position.ry(),
            entity.position.exact_z_leptons(),
        )
    };
    let serial_rider_actual = {
        let rider_entity = serial.substrate.entities.get(serial_rider).unwrap();
        (
            rider_entity.position.rx(),
            rider_entity.position.ry(),
            rider_entity.position.exact_z_leptons(),
        )
    };
    assert_eq!(actual, expected);
    assert_eq!(rider_actual, serial_rider_actual);
    let expected_runtime = *serial
        .substrate
        .entities
        .get(serial_id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
}

#[test]
fn active_tunnel_underground_travel_is_pure_and_matches_serial() {
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z,
    };
    let destination = DriveCoord {
        x: 30 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = tunnel_moving_fixture(
        crate::sim::movement::tunnel_movement::TunnelState::Digging,
        start,
        destination,
        0,
    );
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true], "underground Tunnel travel is pure");
    assert!(
        deferred.is_empty(),
        "an unmarked Tunnel travel step must not enter the serial loop"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );
    let actual_runtime = *actual.locomotor.as_ref().unwrap().tunnel_runtime().unwrap();

    let (mut serial, serial_rules, serial_id) = tunnel_moving_fixture(
        crate::sim::movement::tunnel_movement::TunnelState::Digging,
        start,
        destination,
        0,
    );
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual_xyz,
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual_runtime,
        *expected
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
    );
}

#[test]
fn active_tunnel_dug_in_depth_transition_replays_in_deferred_order_and_matches_serial() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z,
    };
    let destination = DriveCoord {
        x: 30 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = tunnel_moving_fixture(TunnelState::DugIn, start, destination, 0);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_tunnel(0)
        .expect("a Tunnel reaching depth records its Mark(UP)+Digging transition");
    assert!(step.dug_in_at_depth);
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
            .state(),
        TunnelState::DugIn,
        "planning must not change the Tunnel state"
    );
    let mut effects = crate::sim::world::FrameEffects::default();
    let mut bridge_state_changed = false;
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut bridge_state_changed,
        &mut effects
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_state = actual
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap()
        .state();
    let actual_runtime = *actual.locomotor.as_ref().unwrap().tunnel_runtime().unwrap();
    assert_eq!(actual_state, TunnelState::Digging);
    assert!(!sim.substrate.entities.status(id).unwrap().cell_marked());

    let (mut serial, serial_rules, serial_id) =
        tunnel_moving_fixture(TunnelState::DugIn, start, destination, 0);
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
            .state(),
        TunnelState::Digging
    );
    assert_eq!(
        actual_runtime,
        *expected
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
    );
    assert_eq!(
        (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons()
        ),
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
}

#[test]
fn marked_tunnel_location_frames_replay_mark_pair_deferred_and_match_serial() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let center = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z,
    };
    let dest = DriveCoord {
        x: 30 * 256 + 128,
        y: center.y,
        z: 0,
    };
    let cases = [
        (
            TunnelState::DugIn,
            DriveCoord { z: -100, ..center },
            center,
            "DugIn sink",
        ),
        (TunnelState::Digging, center, dest, "Digging step"),
        (
            TunnelState::PreDigOut,
            DriveCoord { z: -200, ..center },
            center,
            "PreDigOut rise",
        ),
    ];
    for (state, start, destination, label) in cases {
        let (mut sim, rules, id) = tunnel_marked_fixture(state, start, destination, 0);
        assert!(
            sim.substrate.entities.status(id).unwrap().cell_marked(),
            "{label}: fixture starts marked"
        );
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate::new(id, slot, false)];
        let mut committed_candidates = candidates.to_vec();
        let mut plans = {
            let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
            compute_movement_batch(&view, &candidates)
        };
        let mut rests = 0;
        plans.commit(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.substrate.call_follow_ups.is_empty(),
            sim.session.binary_frame(),
            &mut sim.substrate.next_air_tracker_order,
            &mut committed_candidates,
        );
        assert_eq!(
            committed_candidates[0].outcome,
            Motion::Skipped,
            "{label}: a marked Tunnel SetLocation keeps the deferred slot"
        );
        assert_eq!(plans.deferred(), &[0], "{label}");
        let step = *plans
            .planned_tunnel(0)
            .unwrap_or_else(|| panic!("{label}: marked location step must be planned"));
        assert!(step.marked_location, "{label}");
        assert!(!step.follows_tail, "{label}");
        let planned_entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            (
                planned_entity.position.rx(),
                planned_entity.position.ry(),
                planned_entity.position.exact_z_leptons()
            ),
            (
                (start.x / 256) as u16,
                (start.y / 256) as u16,
                Some(start.z)
            ),
            "{label}: planning must not move the Tunnel"
        );
        assert!(
            sim.substrate.entities.status(id).unwrap().cell_marked(),
            "{label}: planning must not remove the mark"
        );
        let mut bridge_state_changed = false;
        assert!(crate::sim::movement::apply_planned_tunnel_step(
            &mut sim,
            id,
            slot,
            &step,
            &rules,
            None,
            &mut bridge_state_changed,
            &mut crate::sim::world::FrameEffects::default()
        ));

        let (mut serial, serial_rules, serial_id) =
            tunnel_marked_fixture(state, start, destination, 0);
        serial.process_tunnel_locomotor(
            serial_id,
            &serial_rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let actual = sim.substrate.entities.get(id).unwrap();
        let expected = serial.substrate.entities.get(serial_id).unwrap();
        assert_eq!(
            (
                actual.position.rx(),
                actual.position.ry(),
                actual.position.exact_z_leptons()
            ),
            (
                expected.position.rx(),
                expected.position.ry(),
                expected.position.exact_z_leptons()
            ),
            "{label}: position matches serial"
        );
        assert_eq!(
            actual.locomotor.as_ref().unwrap().tunnel_runtime().unwrap(),
            expected
                .locomotor
                .as_ref()
                .unwrap()
                .tunnel_runtime()
                .unwrap(),
            "{label}: runtime matches serial"
        );
        assert_eq!(
            sim.substrate.entities.status(id).unwrap().cell_marked(),
            serial
                .substrate
                .entities
                .status(serial_id)
                .unwrap()
                .cell_marked(),
            "{label}: mark state matches serial"
        );
        for (rx, ry) in [(24_u16, 24_u16), (25, 24)] {
            assert_eq!(
                sim.substrate.raw_cell_occupation.ground_bits(rx, ry),
                serial.substrate.raw_cell_occupation.ground_bits(rx, ry),
                "{label}: ground occupation at ({rx}, {ry})"
            );
            assert_eq!(
                sim.substrate.raw_cell_occupation.deck_bits(rx, ry),
                serial.substrate.raw_cell_occupation.deck_bits(rx, ry),
                "{label}: deck occupation at ({rx}, {ry})"
            );
        }
    }
}

#[test]
fn marked_tunnel_dug_in_depth_transition_replays_mark_remove_and_matches_serial() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z,
    };
    let (mut sim, rules, id) = tunnel_marked_fixture(TunnelState::DugIn, start, start, 0);
    assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = *plans
        .planned_tunnel(0)
        .expect("a marked DugIn at depth records its Mark(UP)+Digging transition");
    assert!(step.dug_in_at_depth);
    let mut bridge_state_changed = false;
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut bridge_state_changed,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(!sim.substrate.entities.status(id).unwrap().cell_marked());
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
            .state(),
        TunnelState::Digging
    );

    let (mut serial, serial_rules, serial_id) =
        tunnel_marked_fixture(TunnelState::DugIn, start, start, 0);
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual.locomotor.as_ref().unwrap().tunnel_runtime().unwrap(),
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
    );
    assert_eq!(
        sim.substrate.entities.status(id).unwrap().cell_marked(),
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .cell_marked()
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(24, 24),
        serial.substrate.raw_cell_occupation.ground_bits(24, 24)
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.deck_bits(24, 24),
        serial.substrate.raw_cell_occupation.deck_bits(24, 24)
    );
}

#[test]
fn active_tunnel_pre_dig_out_ground_transition_replays_in_deferred_order_and_matches_serial() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let destination = DriveCoord {
        x: 30 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = tunnel_moving_fixture(TunnelState::PreDigOut, start, destination, 0);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = plans
        .planned_tunnel(0)
        .expect("a PreDigOut Tunnel at ground records its DiggingOut transition");
    assert!(step.pre_dig_out_ground);
    assert!(
        !sim.substrate.entities.status(id).unwrap().cell_marked(),
        "planning must not touch the foot mark"
    );
    let mut effects = crate::sim::world::FrameEffects::default();
    let mut bridge_state_changed = false;
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut bridge_state_changed,
        &mut effects
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_state = actual
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap()
        .state();
    let actual_runtime = *actual.locomotor.as_ref().unwrap().tunnel_runtime().unwrap();
    assert_eq!(actual_state, TunnelState::DiggingOut);

    let (mut serial, serial_rules, serial_id) =
        tunnel_moving_fixture(TunnelState::PreDigOut, start, destination, 0);
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        expected
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
            .state(),
        TunnelState::DiggingOut
    );
    assert_eq!(
        actual_runtime,
        *expected
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
    );
    assert_eq!(
        actual.foot_speed.native_applied_fraction().bits(),
        expected.foot_speed.native_applied_fraction().bits()
    );
}

#[test]
fn selected_tunnel_deselect_tail_replays_in_deferred_order_and_matches_serial() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z,
    };
    let destination = DriveCoord {
        x: 30 * 256 + 128,
        y: 24 * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id) = tunnel_moving_fixture(TunnelState::Digging, start, destination, 0);
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .set_owner_for_test(russians);
    sim.session.set_current_house_for_test(Some(americans));
    sim.fog = crate::sim::vision::FogState::new(32, 32);
    sim.substrate.entities.set_selected_for_test(id, true);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(plans.deferred(), &[0]);
    let step = *plans
        .planned_tunnel(0)
        .expect("a selected Tunnel records its Process tail for deferred commit");
    assert!(step.run_tail);
    assert!(
        sim.substrate.entities.is_selected(id),
        "planning must not deselect the Tunnel"
    );
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut false,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(!sim.substrate.entities.is_selected(id));
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );
    let actual_runtime = *actual.locomotor.as_ref().unwrap().tunnel_runtime().unwrap();

    let (mut serial, serial_rules, serial_id) =
        tunnel_moving_fixture(TunnelState::Digging, start, destination, 0);
    let serial_americans = serial.interner.intern("Americans");
    let serial_russians = serial.interner.intern("Russians");
    serial
        .substrate
        .entities
        .get_mut(serial_id)
        .unwrap()
        .set_owner_for_test(serial_russians);
    serial
        .session
        .set_current_house_for_test(Some(serial_americans));
    serial.fog = crate::sim::vision::FogState::new(32, 32);
    serial
        .substrate
        .entities
        .set_selected_for_test(serial_id, true);
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(!serial.substrate.entities.is_selected(serial_id));
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert_eq!(
        actual_xyz,
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual_runtime,
        *expected
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
    );
}

#[test]
fn active_tunnel_timer_waits_are_pure_and_match_serial() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    for state in [
        TunnelState::DiggingIn,
        TunnelState::DiggingOut,
        TunnelState::DugOut,
    ] {
        let start = DriveCoord {
            x: 24 * 256 + 128,
            y: 24 * 256 + 128,
            z: 100,
        };
        let (mut sim, rules, id) = tunnel_moving_fixture(state, start, start, 100);
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate::new(id, slot, false)];
        let (admitted, deferred) = {
            let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
            let plans = compute_movement_batch(&view, &candidates);
            let mut rests = 0;
            commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
        };
        assert_eq!(admitted, vec![true], "{state:?} timer wait is pure");
        assert!(
            deferred.is_empty(),
            "{state:?} timer wait must not enter the serial loop"
        );
        let actual = sim.substrate.entities.get(id).unwrap();
        let actual_xyz = (
            actual.position.rx(),
            actual.position.ry(),
            actual.position.exact_z_leptons(),
        );
        let actual_runtime = *actual.locomotor.as_ref().unwrap().tunnel_runtime().unwrap();

        let (mut serial, serial_rules, serial_id) = tunnel_moving_fixture(state, start, start, 100);
        serial.process_tunnel_locomotor(
            serial_id,
            &serial_rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let expected = serial.substrate.entities.get(serial_id).unwrap();
        assert_eq!(
            actual_xyz,
            (
                expected.position.rx(),
                expected.position.ry(),
                expected.position.exact_z_leptons()
            ),
            "{state:?}"
        );
        assert_eq!(
            actual_runtime,
            *expected
                .locomotor
                .as_ref()
                .unwrap()
                .tunnel_runtime()
                .unwrap(),
            "{state:?}"
        );
    }
}

#[test]
fn active_tunnel_pre_dig_out_rise_is_pure_and_effect_boundary_stays_deferred() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: -200,
    };
    let (mut sim, rules, id) = tunnel_moving_fixture(TunnelState::PreDigOut, start, start, 0);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(
        admitted,
        vec![true],
        "PreDigOut rise below the effect height is pure"
    );
    assert!(deferred.is_empty());
    let actual_z = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .position
        .exact_z_leptons();
    let (mut serial, serial_rules, serial_id) =
        tunnel_moving_fixture(TunnelState::PreDigOut, start, start, 0);
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected_z = serial
        .substrate
        .entities
        .get(serial_id)
        .unwrap()
        .position
        .exact_z_leptons();
    assert_eq!(actual_z, expected_z);
    assert!(actual_z > Some(start.z), "the rise moved toward the ground");

    // Starting below -50 with a step that crosses -50 spawns DIG_OUT effects
    // in the deferred slot, in the same order and shape as the serial path.
    let crossing = DriveCoord { z: -60, ..start };
    let (mut sim, mut rules, id) =
        tunnel_moving_fixture(TunnelState::PreDigOut, crossing, crossing, 0);
    rules.general.dig_sound = Some("DigOutSound".to_string());
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(
        plans.deferred(),
        &[0],
        "crossing the surface-effect height is committed in deferred order"
    );
    let step = *plans
        .planned_tunnel(0)
        .expect("the crossing frame is planned for ordered commit");
    assert!(step.surface_dig_out);
    assert!(
        sim.sound_events.is_empty(),
        "planning the crossing does not emit its DIG_OUT effects"
    );
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut false,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        sim.sound_events.iter().count(),
        1,
        "the deferred crossing emits its DIG_OUT sound"
    );
    let actual_z = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .position
        .exact_z_leptons();
    let (mut serial, mut serial_rules, serial_id) =
        tunnel_moving_fixture(TunnelState::PreDigOut, crossing, crossing, 0);
    serial_rules.general.dig_sound = Some("DigOutSound".to_string());
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected_z = serial
        .substrate
        .entities
        .get(serial_id)
        .unwrap()
        .position
        .exact_z_leptons();
    assert_eq!(actual_z, expected_z);
    assert_eq!(
        sim.sound_events.iter().count(),
        serial.sound_events.iter().count(),
        "the deferred crossing matches the serial effect count"
    );
}

#[test]
fn active_tunnel_turn_and_end_state_transitions_are_pure() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    // PreDigIn facing the destination: only Do_Turn's body facing write.
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let destination = DriveCoord {
        x: start.x + 1000,
        ..start
    };
    let (mut sim, rules, id) = tunnel_moving_fixture(TunnelState::PreDigIn, start, destination, 0);
    sim.substrate
        .entities
        .body_facing_mut(id)
        .unwrap()
        .snap(0, 0);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true], "PreDigIn turn is pure");
    assert!(deferred.is_empty());
    let actual_facing = sim.substrate.entities.body_facing_current(id, 0);
    let (mut serial, serial_rules, serial_id) =
        tunnel_moving_fixture(TunnelState::PreDigIn, start, destination, 0);
    serial
        .substrate
        .entities
        .body_facing_mut(serial_id)
        .unwrap()
        .snap(0, 0);
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        actual_facing,
        serial.substrate.entities.body_facing_current(serial_id, 0)
    );

    // Entering a dug state only flips the runtime state when height < 0.
    for state in [TunnelState::PreDigIn, TunnelState::DiggingIn] {
        let below = DriveCoord {
            x: 24 * 256 + 128,
            y: 24 * 256 + 128,
            z: -100,
        };
        let (mut sim, rules, id) = tunnel_moving_fixture(state, below, destination, 0);
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate::new(id, slot, false)];
        let (admitted, deferred) = {
            let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
            let plans = compute_movement_batch(&view, &candidates);
            let mut rests = 0;
            commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
        };
        assert_eq!(admitted, vec![true], "{state:?} below-ground state flip");
        assert!(deferred.is_empty());
        let actual = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            actual
                .locomotor
                .as_ref()
                .unwrap()
                .tunnel_runtime()
                .unwrap()
                .state(),
            TunnelState::DugIn
        );
        let (mut serial, serial_rules, serial_id) =
            tunnel_moving_fixture(state, below, destination, 0);
        serial.process_tunnel_locomotor(
            serial_id,
            &serial_rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let expected = serial.substrate.entities.get(serial_id).unwrap();
        assert_eq!(
            *actual.locomotor.as_ref().unwrap().tunnel_runtime().unwrap(),
            *expected
                .locomotor
                .as_ref()
                .unwrap()
                .tunnel_runtime()
                .unwrap()
        );
    }

    // DugOut's finished timer runs tunnel_end_move: Idle plus nav stop.
    let (mut sim, rules, id) = tunnel_moving_fixture(TunnelState::DugOut, start, start, 0);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(25, 24)));
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let (admitted, deferred) = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        let plans = compute_movement_batch(&view, &candidates);
        let mut rests = 0;
        commit(&mut sim, rules.ares_form(), &candidates, plans, &mut rests)
    };
    assert_eq!(admitted, vec![true], "DugOut end move is pure");
    assert!(deferred.is_empty());
    let actual = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        actual
            .locomotor
            .as_ref()
            .unwrap()
            .tunnel_runtime()
            .unwrap()
            .state(),
        TunnelState::Idle
    );
    assert!(actual.navigation.nav_com().is_none());
}

#[test]
fn active_tunnel_arrival_and_finished_timer_stay_deferred() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: crate::sim::movement::tunnel_movement::TUNNEL_DEPTH_Z,
    };
    let destination = DriveCoord {
        x: start.x + 10,
        y: start.y,
        z: 0,
    };
    let (mut sim, mut rules, id) =
        tunnel_moving_fixture(TunnelState::Digging, start, destination, 0);
    rules.general.dig_sound = Some("SurfaceSound".to_string());
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(
        plans.deferred(),
        &[0],
        "a Tunnel travel arrival commits in deferred order"
    );
    let step = *plans
        .planned_tunnel(0)
        .expect("the Digging arrival frame is planned for ordered commit");
    assert!(step.digging_arrival);
    assert!(
        sim.sound_events.is_empty(),
        "planning the Digging arrival does not emit its effects"
    );
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut false,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_state = actual
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap()
        .state();
    let actual_position = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );

    let (mut serial, mut serial_rules, serial_id) =
        tunnel_moving_fixture(TunnelState::Digging, start, destination, 0);
    serial_rules.general.dig_sound = Some("SurfaceSound".to_string());
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let serial_entity = serial.substrate.entities.get(serial_id).unwrap();
    let serial_state = serial_entity
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap()
        .state();
    let serial_position = (
        serial_entity.position.rx(),
        serial_entity.position.ry(),
        serial_entity.position.exact_z_leptons(),
    );
    assert_eq!(actual_state, serial_state);
    assert_eq!(actual_position, serial_position);

    let (mut sim, mut rules, id) = tunnel_moving_fixture(
        TunnelState::DiggingIn,
        DriveCoord { z: 100, ..start },
        start,
        0,
    );
    rules.general.dig_sound = Some("DigInSound".to_string());
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(
        plans.deferred(),
        &[0],
        "a finished Tunnel dig-in timer commits in deferred order"
    );
    let step = *plans
        .planned_tunnel(0)
        .expect("the finished dig-in timer is planned for ordered commit");
    assert!(step.finish_digging_in);
    assert!(step.speed_fraction_full);
    assert_eq!(step.state, Some(TunnelState::DugIn));
    assert!(
        sim.sound_events.is_empty(),
        "planning the finished dig-in timer does not emit its effects"
    );
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut false,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        sim.sound_events.iter().count(),
        1,
        "the deferred dig-in completion emits its DIG_IN sound"
    );
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_state = actual
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap()
        .state();
    let actual_fraction = actual.foot_speed.applied_fraction();

    let (mut serial, mut serial_rules, serial_id) = tunnel_moving_fixture(
        TunnelState::DiggingIn,
        DriveCoord { z: 100, ..start },
        start,
        0,
    );
    serial_rules.general.dig_sound = Some("DigInSound".to_string());
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let serial_entity = serial.substrate.entities.get(serial_id).unwrap();
    let serial_state = serial_entity
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap()
        .state();
    assert_eq!(actual_state, TunnelState::DugIn);
    assert_eq!(actual_state, serial_state);
    assert_eq!(actual_fraction, serial_entity.foot_speed.applied_fraction());
    assert_eq!(
        sim.sound_events.iter().count(),
        serial.sound_events.iter().count(),
        "the deferred dig-in completion matches the serial effect count"
    );
}

#[test]
fn active_tunnel_pre_dig_in_completion_starts_digging_in_in_deferred_order() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let destination = DriveCoord {
        x: start.x + 1000,
        ..start
    };
    let aligned = crate::sim::movement::tunnel_movement::facing_toward(start, destination);
    let (mut sim, mut rules, id) =
        tunnel_moving_fixture(TunnelState::PreDigIn, start, destination, 0);
    rules.general.dig_sound = Some("DigInSound".to_string());
    sim.substrate
        .entities
        .body_facing_mut(id)
        .unwrap()
        .snap(aligned, 0);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(
        plans.deferred(),
        &[0],
        "PreDigIn finishing its turn commits in deferred order"
    );
    let step = *plans
        .planned_tunnel(0)
        .expect("the PreDigIn completion frame is planned for ordered commit");
    assert!(step.start_digging_in);
    assert!(step.dig_timer_frames.is_some());
    assert_eq!(step.state, Some(TunnelState::DiggingIn));
    assert!(
        sim.sound_events.is_empty(),
        "planning the PreDigIn completion does not emit its DIG_IN sound"
    );
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut false,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        sim.sound_events.iter().count(),
        1,
        "the deferred PreDigIn completion emits its DIG_IN sound"
    );
    let actual_runtime = *sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap();
    assert_eq!(actual_runtime.state(), TunnelState::DiggingIn);

    let (mut serial, mut serial_rules, serial_id) =
        tunnel_moving_fixture(TunnelState::PreDigIn, start, destination, 0);
    serial_rules.general.dig_sound = Some("DigInSound".to_string());
    serial
        .substrate
        .entities
        .body_facing_mut(serial_id)
        .unwrap()
        .snap(aligned, 0);
    serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let expected_runtime = *serial
        .substrate
        .entities
        .get(serial_id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap();
    assert_eq!(actual_runtime, expected_runtime);
    assert_eq!(
        sim.sound_events.iter().count(),
        serial.sound_events.iter().count(),
        "the deferred PreDigIn completion matches the serial effect count"
    );
}

#[test]
fn active_tunnel_digging_out_timer_end_runs_arrival_in_deferred_order() {
    use crate::sim::movement::tunnel_movement::TunnelState;
    let start = DriveCoord {
        x: 24 * 256 + 128,
        y: 24 * 256 + 128,
        z: 100,
    };
    let destination = DriveCoord {
        x: start.x + 10,
        y: start.y,
        z: 0,
    };
    let (mut sim, rules, id) =
        tunnel_moving_fixture(TunnelState::DiggingOut, start, destination, 0);
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(
        plans.deferred(),
        &[0],
        "a finished Tunnel dig-out timer commits in deferred order"
    );
    let step = *plans
        .planned_tunnel(0)
        .expect("the DiggingOut arrival frame is planned for ordered commit");
    assert!(step.digging_out_arrival);
    let mut bridge_state_changed = false;
    assert!(crate::sim::movement::apply_planned_tunnel_step(
        &mut sim,
        id,
        slot,
        &step,
        &rules,
        None,
        &mut bridge_state_changed,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let actual = sim.substrate.entities.get(id).unwrap();
    let actual_state = actual
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap()
        .state();
    let actual_position = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );

    let (mut serial, serial_rules, serial_id) =
        tunnel_moving_fixture(TunnelState::DiggingOut, start, destination, 0);
    let serial_outcome = serial.process_tunnel_locomotor(
        serial_id,
        &serial_rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let serial_entity = serial.substrate.entities.get(serial_id).unwrap();
    let serial_state = serial_entity
        .locomotor
        .as_ref()
        .unwrap()
        .tunnel_runtime()
        .unwrap()
        .state();
    let serial_position = (
        serial_entity.position.rx(),
        serial_entity.position.ry(),
        serial_entity.position.exact_z_leptons(),
    );
    assert_eq!(actual_state, serial_state);
    assert_eq!(actual_position, serial_position);
    assert_eq!(
        bridge_state_changed, serial_outcome.bridge_state_changed,
        "the deferred DiggingOut arrival publishes its bridge-state change"
    );
}

#[test]
fn idle_shove_turn_over_water_drops_as_bomb_in_deferred_order_and_matches_serial() {
    let setup = || {
        let (mut sim, rules, id) = hover_idle_fixture();
        {
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            let cell = terrain.cell_mut_for_test(24, 24).unwrap();
            cell.land_type = 2;
            cell.base_land_type = 2;
        }
        {
            let loco = sim
                .substrate
                .entities
                .get_mut(id)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap();
            loco.hover_runtime_mut()
                .unwrap()
                .set_shove_for_test(true, 1);
        }
        (sim, rules, id)
    };
    let (mut sim, rules, id) = setup();
    let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
    let candidates = [MoveCandidate::new(id, slot, false)];
    let mut committed_candidates = candidates.to_vec();
    let mut plans = {
        let view = move_view(&sim, &rules, &sim.map.shared_cell_dummy);
        compute_movement_batch(&view, &candidates)
    };
    let mut rests = 0;
    plans.commit(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.substrate.call_follow_ups.is_empty(),
        sim.session.binary_frame(),
        &mut sim.substrate.next_air_tracker_order,
        &mut committed_candidates,
    );
    assert_eq!(committed_candidates[0].outcome, Motion::Skipped);
    assert_eq!(
        plans.deferred(),
        &[0],
        "an idle shove turn ending over water stays deferred for ordered DropAsBomb"
    );
    let plan = plans
        .planned_hover_idle(0)
        .expect("the idle water-ending shove records DropAsBomb for deferred commit")
        .clone();
    assert!(plan.drop_as_bomb);
    assert!(
        !sim.substrate.entities.get(id).unwrap().is_falling_down(),
        "planning must not run DropAsBomb"
    );
    assert!(crate::sim::movement::hover::apply_planned_hover_idle_step(
        &mut sim,
        id,
        slot,
        &plan,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let frame = sim.session.binary_frame();
    let actual = sim.substrate.entities.get(id).unwrap();
    assert!(actual.is_falling_down());
    let actual_xyz = (
        actual.position.rx(),
        actual.position.ry(),
        actual.position.exact_z_leptons(),
    );
    let actual_hover = actual
        .locomotor
        .as_ref()
        .unwrap()
        .hover_runtime()
        .unwrap()
        .clone();
    let actual_on_bridge = sim.substrate.entities.status(id).unwrap().on_bridge();
    let actual_facing = sim.substrate.entities.body_facing_current(id, frame);

    let (mut serial, serial_rules, serial_id) = setup();
    serial
        .process_hover_locomotor(
            serial_id,
            &serial_rules,
            Some(serial_rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let expected = serial.substrate.entities.get(serial_id).unwrap();
    assert!(expected.is_falling_down());
    assert_eq!(
        actual_xyz,
        (
            expected.position.rx(),
            expected.position.ry(),
            expected.position.exact_z_leptons()
        )
    );
    assert_eq!(
        actual_hover,
        *expected
            .locomotor
            .as_ref()
            .unwrap()
            .hover_runtime()
            .unwrap()
    );
    assert_eq!(
        actual_on_bridge,
        serial
            .substrate
            .entities
            .status(serial_id)
            .unwrap()
            .on_bridge()
    );
    assert_eq!(
        actual_facing,
        serial
            .substrate
            .entities
            .body_facing_current(serial_id, frame)
    );
}
