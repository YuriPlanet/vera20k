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
        sim.session.binary_frame(),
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
        !matches!(
            plans_with_occupant("E1", 0xA9),
            MovePlan::Pure { .. }
        ),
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


// The same native walker inputs as walk_cross_cell_commits_occupancy_pure_when_cells_clean,
// except the successful phase's steps are strictly within their own cells.
fn spatial_pose_fixture(second_crosses: bool) -> (Simulation, RuleSet, [MoveCandidate; 2]) {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nSpeed=6\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
    )).unwrap();
    let mut sim = rival_arena(&rules, 0xA7);
    sim.map.overlay_grid = Some(OverlayGrid::new(32,32));
    let mut ids = Vec::new();
    for (idx, x) in [10u16,20u16].into_iter().enumerate() {
        let id = sim.spawn_object("E1", "Americans", x, 10, 0, &rules).unwrap();
        for cell in [(x,10),(x+1,10)] {
            crate::sim::world::recalculate_track_cell(
                sim.playfield_bounds(), &mut sim.map.zone_grid, &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells, &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid, cell, Some(rules.overlay_registry()),
            );
        }
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        let offset = if idx == 1 && second_crosses { 250 } else { 64 };
        entity.position.put_location(DriveCoord {
            x: i32::from(x)*256 + offset, y: 10*256+128, z: 0,
        });
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
        loco.set_walk_destination(Some(DriveCoord::cell(x+2,10,0)));
        loco.set_step_head(Some(DriveCoord::cell(x+1,10,0)));
        entity.locomotor = Some(loco);
        ids.push(id);
    }
    let candidates = [ids[0],ids[1]].map(|id|
        MoveCandidate::new(id, sim.substrate.entities.slot_of(id).unwrap(), false));
    (sim, rules, candidates)
}

fn spatial_pose_plan(sim: &Simulation, rules: &RuleSet, candidates: &[MoveCandidate]) -> MovementScratch {
    let dummy = crate::sim::world::effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(), &sim.map.shared_cell_dummy,
    );
    compute_movement_batch(&move_view(sim,rules,&dummy), candidates)
}

fn spatial_regional_pose_plan(
    sim: &Simulation, rules: &RuleSet, candidates: &[MoveCandidate],
    directory: &crate::sim::world::spatial_contract::OwnerDirectory,
) -> RegionalPosePlan {
    let dummy = crate::sim::world::effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(), &sim.map.shared_cell_dummy,
    );
    RegionalPosePlan::prepare(&move_view(sim,rules,&dummy), candidates,
        directory, sim.session.binary_frame()).unwrap()
}

#[test]
fn spatial_native_pose_phase_uses_two_physical_owners_and_matches_original_commit() {
    use crate::sim::world::spatial_contract::{OwnershipEpoch, RegionId};
    use crate::sim::world::spatial_entity_owners::RegionEntityOwners;
    let (mut partitioned, rules, candidates) = spatial_pose_fixture(false);
    let mut ordinary = partitioned.clone();
    let ordinary_candidates = candidates.map(|c|
        MoveCandidate::new(c.id, ordinary.substrate.entities.slot_of(c.id).unwrap(), false));
    let native_plan = spatial_pose_plan(&ordinary,&rules,&ordinary_candidates);
    let epoch = OwnershipEpoch(1);
    let directory = crate::sim::world::spatial_contract::propose_native_vertical_split(&partitioned,epoch,16).unwrap();
    let region_plan = spatial_regional_pose_plan(&partitioned,&rules,&candidates,&directory);
    assert_eq!(region_plan.scratch.pages().iter().flat_map(|p| p.actions.iter())
        .filter(|a| matches!(a,Action::Local(..))).count(), 2,
        "NOT_COVERED: native planner did not produce two local pose writes");
    let before = candidates.map(|c| super::super::ground_pose::position_world_coord(
        &partitioned.substrate.entities.get(c.id).unwrap().position));
    assert_eq!(directory.owner(candidates[0].id),Some(RegionId(0)));
    assert_eq!(directory.owner(candidates[1].id),Some(RegionId(1)));
    let source = std::mem::take(&mut partitioned.substrate.entities);
    let mut owners = RegionEntityOwners::split(source,directory).unwrap();
    let mut rests = 0;
    ordinary.substrate.entities.begin_pass();
    let (admitted,deferred) = commit(&mut ordinary,rules.ares_form(),
        &ordinary_candidates,native_plan,&mut rests);
    assert_eq!(admitted,vec![true,true]);
    assert!(deferred.is_empty());
    assert_eq!(region_plan.commit(&mut owners),Ok(2));
    for (idx,c) in candidates.iter().enumerate() {
        let owner = owners.directory().owner(c.id).unwrap();
        let store = owners.region(owner).unwrap();
        let after = super::super::ground_pose::position_world_coord(&store.get(c.id).unwrap().position);
        assert_ne!(after,before[idx],"native movement must actually change pose");
        assert_eq!(after,super::super::ground_pose::position_world_coord(
            &ordinary.substrate.entities.get(c.id).unwrap().position));
        assert_eq!(store.hot_of(c.id),ordinary.substrate.entities.hot_of(c.id));
    }
    assert!(partitioned.substrate.entities.is_empty());
    partitioned.substrate.entities = owners.into_comparison_store();
    assert_eq!(crate::util::save_codec::serialize(&partitioned.substrate.entities).unwrap(),
        crate::util::save_codec::serialize(&ordinary.substrate.entities).unwrap());
    assert_eq!(ordinary.state_hash(),partitioned.state_hash());
    eprintln!("f2_native_pose_phase actual_planner=true owners=2 local_pose_writes=2 moved_actors=2 rejoined_hash_equal=true");
    // No frame advance after rejoin: old occupancy/reader handles remain retired.
}

#[test]
fn spatial_native_pose_phase_refuses_mixed_ordered_plan_before_any_write() {
    use crate::sim::world::spatial_contract::{OwnershipEpoch, ContractError};
    use crate::sim::world::spatial_entity_owners::RegionEntityOwners;
    let (mut sim,rules,candidates) = spatial_pose_fixture(true);
    let epoch = OwnershipEpoch(1);
    let directory = crate::sim::world::spatial_contract::propose_native_vertical_split(&sim,epoch,16).unwrap();
    let plan = spatial_regional_pose_plan(&sim,&rules,&candidates,&directory);
    let parallel = spatial_regional_pose_plan(&sim,&rules,&candidates,&directory);
    assert!(plan.scratch.pages().iter().any(|p| p.actions.iter().any(|a| matches!(a,Action::Local(..)))));
    assert!(plan.scratch.pages().iter().any(|p| p.actions.iter().any(|a| matches!(a,Action::Ordered(..)))),
        "NOT_COVERED: native planner did not produce an ordered cell crossing");
    let before = crate::util::save_codec::serialize(&sim.substrate.entities).unwrap();
    let source = std::mem::take(&mut sim.substrate.entities);
    let mut owners = RegionEntityOwners::split(source,directory).unwrap();
    assert_eq!(plan.commit(&mut owners), Err(ContractError::UnsupportedNativeState));
    assert_eq!(parallel.commit_parallel(&mut owners).err(),Some(ContractError::UnsupportedNativeState));
    let joined = owners.into_comparison_store();
    assert_eq!(crate::util::save_codec::serialize(&joined).unwrap(),before);
    eprintln!("f2_native_pose_mixed_refused actual_planner=true no_partial_write=true");
}

#[test]
fn spatial_native_pose_phase_rejects_changed_ownership_epoch() {
    use crate::sim::world::spatial_contract::{OwnershipEpoch, ContractError};
    use crate::sim::world::spatial_entity_owners::RegionEntityOwners;
    let (mut sim,rules,candidates) = spatial_pose_fixture(false);
    let old = crate::sim::world::spatial_contract::propose_native_vertical_split(&sim,OwnershipEpoch(1),16).unwrap();
    let plan = spatial_regional_pose_plan(&sim,&rules,&candidates,&old);
    let new = crate::sim::world::spatial_contract::propose_native_vertical_split(&sim,OwnershipEpoch(2),16).unwrap();
    let before = crate::util::save_codec::serialize(&sim.substrate.entities).unwrap();
    let source = std::mem::take(&mut sim.substrate.entities);
    let mut owners = RegionEntityOwners::split(source,new).unwrap();
    assert_eq!(plan.commit(&mut owners),Err(ContractError::WrongStamp));
    assert_eq!(crate::util::save_codec::serialize(&owners.into_comparison_store()).unwrap(),before);
}


#[test]
fn spatial_native_walk_phase_commits_mixed_plan_on_physical_owners() {
    use crate::sim::world::spatial_contract::{OwnershipEpoch,RegionId};
    use crate::sim::world::spatial_entity_owners::RegionEntityOwners;
    let (mut partitioned,rules,candidates)=spatial_pose_fixture(true);
    let mut ordinary=partitioned.clone();
    let ordinary_candidates=candidates.map(|c|
        MoveCandidate::new(c.id,ordinary.substrate.entities.slot_of(c.id).unwrap(),false));
    let native_plan=spatial_pose_plan(&ordinary,&rules,&ordinary_candidates);
    let dir=crate::sim::world::spatial_contract::propose_native_vertical_split(&partitioned,OwnershipEpoch(1),16).unwrap();
    let region_plan=spatial_regional_pose_plan(&partitioned,&rules,&candidates,&dir);
    let source=std::mem::take(&mut partitioned.substrate.entities);
    let mut owners=RegionEntityOwners::split(source,dir).unwrap();
    let (a,b)=(candidates[0].id,candidates[1].id);
    assert_eq!(owners.directory().owner(a),Some(RegionId(0)));
    assert_eq!(owners.directory().owner(b),Some(RegionId(1)));
    let before_a=super::super::ground_pose::position_world_coord(
        &owners.region(RegionId(0)).unwrap().get(a).unwrap().position);
    let mut rests=0;
    ordinary.substrate.entities.begin_pass();
    let (admitted,deferred)=commit(&mut ordinary,rules.ares_form(),
        &ordinary_candidates,native_plan,&mut rests);
    assert_eq!(admitted,vec![true,true]);
    assert!(deferred.is_empty());
    assert_eq!(region_plan.commit_walk_regions(&mut owners,
        &mut partitioned.substrate.occupancy,&partitioned.substrate.hidden_occupation),Ok((1,1)));
    assert!(partitioned.substrate.entities.is_empty());
    let a_pos=&owners.region(RegionId(0)).unwrap().get(a).unwrap().position;
    assert_ne!(before_a,super::super::ground_pose::position_world_coord(a_pos));
    let b_pos=&owners.region(RegionId(1)).unwrap().get(b).unwrap().position;
    assert_eq!((b_pos.rx(),b_pos.ry()),(21,10));
    assert!(partitioned.substrate.occupancy.get(20,10).is_none_or(|cell|
        cell.iter_layer(MovementLayer::Ground).all(|occ|occ.entity_id!=b)));
    let dest=partitioned.substrate.occupancy.get(21,10).unwrap();
    let occ=dest.iter_layer(MovementLayer::Ground).find(|occ|occ.entity_id==b).unwrap();
    assert!(occ.slot.is_none(),"a regional slot leaked into global occupancy");
    let reference=ordinary.substrate.occupancy.get(21,10).unwrap()
        .iter_layer(MovementLayer::Ground).find(|occ|occ.entity_id==b).unwrap();
    assert_eq!(occ.sub_cell,reference.sub_cell);
    partitioned.substrate.entities=owners.into_comparison_store();
    assert_eq!(crate::util::save_codec::serialize(&partitioned.substrate.entities).unwrap(),
        crate::util::save_codec::serialize(&ordinary.substrate.entities).unwrap());
    assert_eq!(crate::util::save_codec::serialize(&partitioned.substrate.occupancy).unwrap(),
        crate::util::save_codec::serialize(&ordinary.substrate.occupancy).unwrap());
    assert_eq!(ordinary.state_hash(),partitioned.state_hash());
    eprintln!("f2_native_walk_phase owners=2 local=1 ordered_walk=1 occupancy_unlinked=true occupancy_linked=true regional_slot_leak=false rejoined_hash_equal=true");
    // Comparison only: existing global slot hints/read caches remain retired.
}

#[test]
fn spatial_native_walk_phase_refuses_missing_source_occupancy_before_any_write() {
    use crate::sim::world::spatial_contract::{OwnershipEpoch,ContractError};
    use crate::sim::world::spatial_entity_owners::RegionEntityOwners;
    let (mut sim,rules,candidates)=spatial_pose_fixture(true);
    let dir=crate::sim::world::spatial_contract::propose_native_vertical_split(&sim,OwnershipEpoch(1),16).unwrap();
    let plan=spatial_regional_pose_plan(&sim,&rules,&candidates,&dir);
    let source=std::mem::take(&mut sim.substrate.entities);
    let before=crate::util::save_codec::serialize(&source).unwrap();
    let mut owners=RegionEntityOwners::split(source,dir).unwrap();
    // Inject a stale coordinator cell list after planning, not a fake actor.
    sim.substrate.occupancy.remove_on_layer(20,10,candidates[1].id,MovementLayer::Ground);
    let occupancy_before=crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap();
    assert_eq!(plan.commit_walk_regions(&mut owners,&mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation),Err(ContractError::UnsupportedNativeState));
    assert_eq!(crate::util::save_codec::serialize(&owners.into_comparison_store()).unwrap(),before);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap(),occupancy_before);
    eprintln!("f2_native_walk_stale_source_refused no_partial_actor_write=true no_partial_cell_write=true");
}


#[test]
fn spatial_native_regional_cell_reader_survives_real_walk_without_rejoin() {
    use crate::map::entities::EntityCategory;
    use crate::sim::world::spatial_contract::{OwnershipEpoch,RegionId,ContractError};
    use crate::sim::world::spatial_entity_owners::{RegionEntityOwners,RegionalCellLists,RegionalCellMember};
    let (mut sim,rules,candidates)=spatial_pose_fixture(true);
    let (a,b)=(candidates[0].id,candidates[1].id);
    let dir=crate::sim::world::spatial_contract::propose_native_vertical_split(&sim,OwnershipEpoch(1),16).unwrap();
    let plan=spatial_regional_pose_plan(&sim,&rules,&candidates,&dir);
    let ground=MovementLayer::Ground;
    let infantry=EntityCategory::Infantry;
    let original_a=sim.substrate.occupancy.first_category_on_layer(
        10,10,ground,infantry,&sim.substrate.entities);
    let original_b=sim.substrate.occupancy.first_category_on_layer(
        20,10,ground,infantry,&sim.substrate.entities);
    assert_eq!((original_a,original_b),(Some(a),Some(b)));
    // Force real source slot hints to exist before the ownership transition.
    sim.substrate.occupancy.sync_entity_slots(&sim.substrate.entities);
    assert!(sim.substrate.occupancy.get(20,10).unwrap().iter_layer(ground)
        .any(|o|o.entity_id==b && o.slot.is_some()));
    let cell_order:Vec<_>=sim.substrate.occupancy.cell_objects(20,10,ground,[]).collect();
    let before=crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap();
    let source=std::mem::take(&mut sim.substrate.entities);
    let mut owners=RegionEntityOwners::split(source,dir).unwrap();
    let grid=std::mem::replace(&mut sim.substrate.occupancy,OccupancyGrid::new());
    let mut cells=RegionalCellLists::attach(grid,&owners).unwrap();
    assert!(cells.hints_retired());
    let addr_a=cells.first_category(&owners,10,10,ground,infantry).unwrap().unwrap();
    let addr_b=cells.first_category(&owners,20,10,ground,infantry).unwrap().unwrap();
    assert_eq!((addr_a.actor,addr_a.region),(a,RegionId(0)));
    assert_eq!((addr_b.actor,addr_b.region),(b,RegionId(1)));
    assert_eq!(owners.resolve(addr_a).unwrap().0.stable_id(),a);
    assert_eq!(owners.resolve(addr_b).unwrap().0.stable_id(),b);
    // Independent stores may issue numerically identical local slots.
    // The address is still qualified by region, epoch and stable ID.
    assert_ne!(addr_a,addr_b);
    let mut forged=addr_b;
    forged.region=addr_a.region;
    assert_eq!(owners.resolve(forged).err(),Some(ContractError::CrossOwnerWrite));
    let mut stale=addr_b;
    stale.epoch=OwnershipEpoch(2);
    assert_eq!(owners.resolve(stale).err(),Some(ContractError::WrongStamp));
    let members=cells.members(&owners,20,10,ground,[]).unwrap();
    let projected:Vec<_>=members.into_iter().map(|member|match member {
        RegionalCellMember::Entity(addr)=>crate::sim::occupancy::CellObjectMember::Entity(addr.actor),
        RegionalCellMember::Terrain(id)=>crate::sim::occupancy::CellObjectMember::Terrain(id),
    }).collect();
    assert_eq!(projected,cell_order);

    // Real actual mixed native plan writes into the same two owned stores
    // and the consumed coordinator grid. Do not reconstruct the world.
    assert_eq!(cells.commit_walk(&mut owners,plan,&sim.substrate.hidden_occupation),Ok((1,1)));
    assert!(cells.hints_retired());
    assert_eq!(cells.first_category(&owners,20,10,ground,infantry).unwrap(),None);
    assert_eq!(cells.first_category(&owners,21,10,ground,infantry).unwrap(),Some(addr_b));
    assert_eq!(cells.members(&owners,21,10,ground,[]).unwrap(),
        vec![RegionalCellMember::Entity(addr_b)]);
    assert_eq!(cells.first_category(&owners,10,10,ground,infantry).unwrap(),Some(addr_a));
    assert!(cells.members(&owners,20,10,ground,[]).unwrap().is_empty());
    let moved=owners.resolve(addr_b).unwrap().0;
    assert_eq!((moved.position.rx(),moved.position.ry()),(21,10));
    assert!(sim.substrate.entities.is_empty());
    assert!(sim.substrate.occupancy.get(21,10).is_none());
    assert_ne!(crate::util::save_codec::serialize(&cells.into_comparison_grid()).unwrap(),before);
    eprintln!("f2_regional_cell_reader owners=2 hints_retired=true old_epoch_refused=true foreign_region_refused=true native_walk=true old_cell_empty=true new_cell_resolved=true source_empty=true rejoin=false");
}

#[test]
fn spatial_native_regional_cell_reader_refuses_orphan_membership_before_retiring_hints() {
    use crate::sim::world::spatial_contract::{OwnershipEpoch,ContractError};
    use crate::sim::world::spatial_entity_owners::{RegionEntityOwners,RegionalCellLists};
    let (mut sim,_rules,candidates)=spatial_pose_fixture(false);
    let a=candidates[0].id;
    let dir=crate::sim::world::spatial_contract::propose_native_vertical_split(&sim,OwnershipEpoch(1),16).unwrap();
    sim.substrate.occupancy.sync_entity_slots(&sim.substrate.entities);
    let hint=sim.substrate.entities.slot_of(a);
    let source=std::mem::take(&mut sim.substrate.entities);
    let owners=RegionEntityOwners::split(source,dir).unwrap();
    let mut grid=std::mem::replace(&mut sim.substrate.occupancy,OccupancyGrid::new());
    // Inject one orphan list reference; the existing real actor/hint must
    // survive an unsuccessful attachment unchanged.
    grid.add_with_slot(30,30,u64::MAX,None,MovementLayer::Ground,None,
        CellListInsertion::PrependNonBuilding);
    let before=crate::util::save_codec::serialize(&grid).unwrap();
    let (returned,error)=RegionalCellLists::attach(grid,&owners).unwrap_err();
    assert_eq!(error,ContractError::WrongWorkset);
    assert_eq!(crate::util::save_codec::serialize(&returned).unwrap(),before);
    assert_eq!(returned.get(10,10).unwrap().iter_layer(MovementLayer::Ground)
        .find(|o|o.entity_id==a).unwrap().slot,hint);
}


#[test]
fn spatial_native_regional_parallel_pose_keeps_physical_owners_attached() {
    use crate::map::entities::EntityCategory;
    use crate::sim::world::spatial_contract::{OwnershipEpoch,RegionId};
    use crate::sim::world::spatial_entity_owners::{RegionEntityOwners,RegionalCellLists};
    let (mut split,rules,candidates)=spatial_pose_fixture(false);
    let mut ordinary=split.clone();
    let ordinary_candidates=candidates.map(|c|
        MoveCandidate::new(c.id,ordinary.substrate.entities.slot_of(c.id).unwrap(),false));
    let plan=spatial_pose_plan(&ordinary,&rules,&ordinary_candidates);
    let dir=crate::sim::world::spatial_contract::propose_native_vertical_split(&split,OwnershipEpoch(1),16).unwrap();
    let regional=spatial_regional_pose_plan(&split,&rules,&candidates,&dir);
    let source=std::mem::take(&mut split.substrate.entities);
    let mut owners=RegionEntityOwners::split(source,dir).unwrap();
    let grid=std::mem::replace(&mut split.substrate.occupancy,OccupancyGrid::new());
    let cells=RegionalCellLists::attach(grid,&owners).unwrap();
    let addresses=candidates.map(|c|owners.address(c.id).unwrap());
    let before=addresses.map(|a|super::super::ground_pose::position_world_coord(
        &owners.resolve(a).unwrap().0.position));
    let mut rests=0;
    ordinary.substrate.entities.begin_pass();
    let (admitted,deferred)=commit(&mut ordinary,rules.ares_form(),
        &ordinary_candidates,plan,&mut rests);
    assert_eq!(admitted,vec![true,true]);
    assert!(deferred.is_empty());
    let report=cells.commit_pose_parallel(&mut owners,regional).unwrap();
    assert_eq!(report.writes,2);
    assert_eq!(report.regions,vec![(RegionId(0),1),(RegionId(1),1)]);
    for (i,address) in addresses.into_iter().enumerate() {
        let (entity,hot)=owners.resolve(address).unwrap();
        let ordinary_entity=ordinary.substrate.entities.get(address.actor).unwrap();
        assert_ne!(super::super::ground_pose::position_world_coord(&entity.position),before[i]);
        assert_eq!(super::super::ground_pose::position_world_coord(&entity.position),
            super::super::ground_pose::position_world_coord(&ordinary_entity.position));
        assert_eq!(hot,ordinary.substrate.entities.hot_of(address.actor).unwrap());
        assert_eq!(cells.first_category(&owners,entity.position.rx(),entity.position.ry(),
            MovementLayer::Ground,EntityCategory::Infantry).unwrap(),Some(address));
    }
    assert!(cells.hints_retired());
    assert!(split.substrate.entities.is_empty());
    eprintln!("spatial_owned_parallel_pose writes={} regions={:?} threads={} cross_region_overlap={} source_empty=true rejoin=false",
        report.writes,report.regions,report.threads,report.cross_region_overlap);
    // Do not infer concurrent overlap from a tiny 2-actor fixture; require
    // actual multi-thread intervals on the real workload acceptance gate.
}


#[test]
fn spatial_persistent_native_pose_and_ordered_crossing_use_live_store() {
    for crosses in [false,true] {
        let (mut regional,rules,candidates)=spatial_pose_fixture(crosses);
        let mut dense=regional.clone();
        let dense_candidates=candidates.map(|c|
            MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
        let tile=if crosses {21} else {16};
        let a=candidates[0].id;
        let b=candidates[1].id;
        let old_slot=regional.substrate.entities.slot_of(b).unwrap();
        let old_bytes=crate::util::save_codec::serialize(&regional.substrate.entities).unwrap();
        assert!(regional.substrate.entities.enable_regional_storage(tile,true));
        assert_eq!(crate::util::save_codec::serialize(&regional.substrate.entities).unwrap(),old_bytes);
        assert_eq!(regional.substrate.entities.slot_of(b),Some(old_slot));
        let before=regional.substrate.entities.regional_owner(b);
        let dense_plan=spatial_pose_plan(&dense,&rules,&dense_candidates);
        // Actual native planner now reads through the persistent store.
        let regional_plan=spatial_pose_plan(&regional,&rules,&candidates);
        let mut left_rests=0;
        let mut right_rests=0;
        dense.substrate.entities.begin_pass();
        regional.substrate.entities.begin_pass();
        let left=commit(&mut dense,rules.ares_form(),&dense_candidates,dense_plan,&mut left_rests);
        let right=commit(&mut regional,rules.ares_form(),&candidates,regional_plan,&mut right_rests);
        assert_eq!(left,right);
        assert_eq!(left,(vec![true,true],Vec::<usize>::new()));
        assert_eq!(left_rests,right_rests);
        assert_eq!(crate::util::save_codec::serialize(&regional.substrate.entities).unwrap(),
            crate::util::save_codec::serialize(&dense.substrate.entities).unwrap());
        assert_eq!(crate::util::save_codec::serialize(&regional.substrate.occupancy).unwrap(),
            crate::util::save_codec::serialize(&dense.substrate.occupancy).unwrap());
        assert_eq!(regional.state_hash(),dense.state_hash());
        assert_eq!(regional.substrate.entities.regional_owner(b),before);
        assert_eq!(regional.substrate.entities.regional_owner(a),Some((0,0)));
        let stats=regional.substrate.entities.regional_write_evidence();
        if crosses {
            let actor=regional.substrate.entities.get(b).unwrap();
            assert_eq!((actor.position.rx(),actor.position.ry()),(21,10));
            assert_eq!(before,Some((0,0)));
            assert_eq!(stats.writes,0,"small mixed native commit remains ordered");
        } else {
            assert_eq!(before,Some((1,0)));
            assert_eq!(stats.writes,2);
            assert_eq!(stats.multi_region_phases,1);
        }
        eprintln!("spatial_persistent_native_pose crosses={crosses} owner={before:?} physical={stats:?} hash_equal=true global_slots_preserved=true");
    }
}


#[test]
fn spatial_transfer_native_crossing_preserves_occupancy_and_continuation() {
    let (mut regional,rules,candidates)=spatial_pose_fixture(true);
    let mut dense=regional.clone();
    assert!(regional.substrate.entities.enable_regional_storage(21,true));
    let actor=candidates[1].id;
    let address=regional.substrate.entities.regional_address(actor).unwrap();
    assert_eq!(address.region(),(0,0));
    let ordinary=candidates.map(|c|MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
    let dp=spatial_pose_plan(&dense,&rules,&ordinary);
    let rp=spatial_pose_plan(&regional,&rules,&candidates);
    let mut a=0;let mut b=0;
    dense.substrate.entities.begin_pass();
    regional.substrate.entities.begin_pass();
    assert_eq!(commit(&mut dense,rules.ares_form(),&ordinary,dp,&mut a),
        commit(&mut regional,rules.ares_form(),&candidates,rp,&mut b));
    assert_eq!(a,b);
    assert_eq!(regional.substrate.entities.get(actor).unwrap().position.rx(),21);
    let before=crate::util::save_codec::serialize(&regional.substrate.entities).unwrap();
    let occupancy=crate::util::save_codec::serialize(&regional.substrate.occupancy).unwrap();
    let slot=regional.substrate.entities.slot_of(actor);
    assert_eq!(regional.substrate.entities.relocate_completed_frame(32,32),1);
    assert_eq!(regional.substrate.entities.regional_owner(actor),Some((1,0)));
    assert_eq!(regional.substrate.entities.slot_of(actor),slot);
    assert!(!regional.substrate.entities.regional_address_current(address));
    assert_eq!(crate::util::save_codec::serialize(&regional.substrate.entities).unwrap(),before);
    assert_eq!(crate::util::save_codec::serialize(&regional.substrate.occupancy).unwrap(),occupancy);
    assert_eq!(crate::util::save_codec::serialize(&dense.substrate.entities).unwrap(),before);
    assert_eq!(crate::util::save_codec::serialize(&dense.substrate.occupancy).unwrap(),occupancy);
    assert_eq!(regional.state_hash(),dense.state_hash());
    eprintln!("spatial_transfer_native_crossing actor={actor} from=(0,0) to=(1,0) actual_native_crossing=true occupancy_equal=true continuation_equal=true old_address_refused=true");
}


fn spatial_closed_walk_fixture() -> (Simulation,RuleSet,[MoveCandidate;2]) {
    let (mut sim,rules,candidates)=spatial_pose_fixture(true);
    // The original fixture already makes actor 2 cross 20->21.
    // Put actor 1 at its own native cell edge, with the same real Walk
    // locomotor step head and destination installed by that fixture.
    sim.substrate.entities.get_mut(candidates[0].id).unwrap().position.put_location(
        DriveCoord{x:10*256+250,y:10*256+128,z:0});
    (sim,rules,candidates)
}

#[test]
fn spatial_closed_walk_native_phase_writes_actual_actor_and_cell_buckets() {
    for parallel in [false,true] {
        let (mut regional,rules,candidates)=spatial_closed_walk_fixture();
        let mut dense=regional.clone();
        let ordinary=candidates.map(|c|MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
        assert!(regional.substrate.entities.enable_regional_storage(11,parallel));
        assert!(regional.substrate.occupancy.enable_regional_storage(11));
        for sim in [&mut dense,&mut regional] {
            sim.substrate.occupancy.drain_entry_dirty(|_|{});
            sim.substrate.entities.drain_blocker_changes(|_|{});
        }
        let dp=spatial_pose_plan(&dense,&rules,&ordinary);
        let rp=spatial_pose_plan(&regional,&rules,&candidates);
        let count=rp.pages.iter().flat_map(|p|p.ordered.iter()).filter(|(_,update)|
            matches!(update,PureMove::WalkCrossCell{..})).count();
        assert_eq!(count,2,"NOT_COVERED: two actual native WalkCrossCell plans required");
        let generation=dense.substrate.occupancy.generation();
        let mut a=0;let mut b=0;
        dense.substrate.entities.begin_pass();
        regional.substrate.entities.begin_pass();
        let left=commit(&mut dense,rules.ares_form(),&ordinary,dp,&mut a);
        let right=commit(&mut regional,rules.ares_form(),&candidates,rp,&mut b);
        assert_eq!(left,right);
        assert_eq!(left,(vec![true,true],Vec::<usize>::new()));
        assert_eq!(a,b);
        assert_eq!(regional.substrate.occupancy.generation(),generation.wrapping_add(4));
        assert_eq!(regional.substrate.occupancy.generation(),dense.substrate.occupancy.generation());
        for (i,c) in candidates.iter().enumerate() {
            let cell=if i==0 {11}else{21};
            assert_eq!(regional.substrate.entities.get(c.id).unwrap().position.rx(),cell);
            assert!(regional.substrate.occupancy.get(cell-1,10).is_none());
            assert!(regional.substrate.occupancy.get(cell,10).unwrap().iter().any(|o|o.entity_id==c.id));
        }
        assert_eq!(crate::util::save_codec::serialize(&regional.substrate.entities).unwrap(),
            crate::util::save_codec::serialize(&dense.substrate.entities).unwrap());
        assert_eq!(crate::util::save_codec::serialize(&regional.substrate.occupancy).unwrap(),
            crate::util::save_codec::serialize(&dense.substrate.occupancy).unwrap());
        assert_eq!(crate::util::save_codec::serialize(&regional.substrate.raw_cell_occupation).unwrap(),
            crate::util::save_codec::serialize(&dense.substrate.raw_cell_occupation).unwrap());
        assert_eq!(regional.state_hash(),dense.state_hash());
        let (mut left_cells,mut right_cells)=(Vec::new(),Vec::new());
        let l=dense.substrate.occupancy.drain_entry_dirty(|c|left_cells.push(c));
        let r=regional.substrate.occupancy.drain_entry_dirty(|c|right_cells.push(c));
        assert_eq!((l,left_cells),(r,right_cells));
        let (mut left_slots,mut right_slots)=(Vec::new(),Vec::new());
        let l=dense.substrate.entities.drain_blocker_changes(|slot|left_slots.push(slot));
        let r=regional.substrate.entities.drain_blocker_changes(|slot|right_slots.push(slot));
        assert_eq!((l,left_slots),(r,right_slots));
        let stats=regional.substrate.entities.regional_closed_walk_evidence();
        assert_eq!(stats.batches,1);
        assert_eq!(stats.actor_writes,2);
        assert_eq!(stats.cell_writes,4);
        assert_eq!(stats.crossings,2);
        assert_eq!(stats.cross_region_walks,1);
        assert_eq!(stats.max_actor_regions,2);
        assert_eq!(stats.max_cell_regions,2);
        if !parallel {
            assert_eq!(stats.max_actor_threads,1);
            assert_eq!(stats.max_cell_threads,1);
            assert_eq!(stats.actor_overlap_phases,0);
            assert_eq!(stats.cell_overlap_phases,0);
        }
        eprintln!("spatial_closed_walk_native parallel={parallel} actual_planner=true actual_rows=true phase_closed=true exact_native_bytes=true stats={stats:?}");
    }
}

#[test]
fn spatial_closed_walk_mixed_local_and_crossing_matches_original() {
    let (mut regional,rules,candidates)=spatial_pose_fixture(true);
    let mut dense=regional.clone();
    let ordinary=candidates.map(|c|MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
    assert!(regional.substrate.entities.enable_regional_storage(16,true));
    assert!(regional.substrate.occupancy.enable_regional_storage(16));
    let dp=spatial_pose_plan(&dense,&rules,&ordinary);
    let rp=spatial_pose_plan(&regional,&rules,&candidates);
    assert_eq!(rp.pages.iter().flat_map(|p|p.actions.iter()).filter(|a|matches!(a,Action::Local(..))).count(),1);
    assert_eq!(rp.pages.iter().flat_map(|p|p.ordered.iter()).filter(|(_,update)|matches!(update,PureMove::WalkCrossCell{..})).count(),1);
    let mut a=0;let mut b=0;
    dense.substrate.entities.begin_pass();
    regional.substrate.entities.begin_pass();
    assert_eq!(commit(&mut dense,rules.ares_form(),&ordinary,dp,&mut a),
        commit(&mut regional,rules.ares_form(),&candidates,rp,&mut b));
    assert_eq!(a,b);
    assert_eq!(regional.state_hash(),dense.state_hash());
    assert_eq!(crate::util::save_codec::serialize(&regional.substrate.entities).unwrap(),
        crate::util::save_codec::serialize(&dense.substrate.entities).unwrap());
    assert_eq!(crate::util::save_codec::serialize(&regional.substrate.occupancy).unwrap(),
        crate::util::save_codec::serialize(&dense.substrate.occupancy).unwrap());
    let stats=regional.substrate.entities.regional_closed_walk_evidence();
    assert_eq!((stats.batches,stats.actor_writes,stats.cell_writes,stats.crossings),(1,2,2,1));
    assert_eq!(stats.max_actor_regions,2);
    eprintln!("spatial_closed_walk_mixed local_and_crossing=true canonical_equal=true stats={stats:?}");
}

#[test]
fn spatial_closed_walk_refuses_conflicting_or_stale_workset_before_writes() {
    let (mut sim,rules,candidates)=spatial_closed_walk_fixture();
    assert!(sim.substrate.entities.enable_regional_storage(11,true));
    assert!(sim.substrate.occupancy.enable_regional_storage(11));
    let plan=spatial_pose_plan(&sim,&rules,&candidates);
    assert_eq!(plan.pages.iter().flat_map(|p|p.ordered.iter()).filter(|(_,update)|
        matches!(update,PureMove::WalkCrossCell{..})).count(),2);
    let claims:Vec<_>=plan.pages.iter().enumerate().flat_map(|(page_idx,page)|
        page.actions.iter().filter_map(move |action|{
            let Action::Ordered(offset,i)=*action else {return None;};
            let candidate=candidates[page_idx*WIDTH+usize::from(offset)];
            let (_,update)=&page.ordered[usize::from(i)];
            let &PureMove::WalkCrossCell{old_cell,old_layer,new_cell,new_layer,new_sub_cell,..}=update else {return None;};
            Some(crate::sim::occupancy::ClosedWalkCell{actor:candidate.id,slot:candidate.slot,
                old_cell,old_layer,new_cell,new_layer,sub_cell:Some(new_sub_cell)})
        })).collect();
    assert_eq!(claims.len(),2);
    assert!(sim.substrate.occupancy.closed_walk_cells_valid(&claims));
    let mut conflict=claims.clone();
    conflict[1].new_cell=conflict[0].new_cell;
    let before=crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap();
    let generation=sim.substrate.occupancy.generation();
    assert!(sim.substrate.occupancy.publish_closed_walk_cells(&conflict,true).is_none());
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap(),before);
    assert_eq!(sim.substrate.occupancy.generation(),generation);
    // Explicit negative fixture: change a real recipient AFTER native
    // planning. No fake movement success, only fail-before-write proof.
    sim.substrate.occupancy.add(11,10,u64::MAX,MovementLayer::Ground,Some(2),
        CellListInsertion::PrependNonBuilding);
    let actor_bytes=crate::util::save_codec::serialize(&sim.substrate.entities).unwrap();
    let cell_bytes=crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap();
    let generation=sim.substrate.occupancy.generation();
    let mut work=candidates;
    let mut rests=0;
    assert!(try_commit_closed_walk_phase(&plan.pages,&mut sim.substrate.entities,
        &mut sim.substrate.occupancy,&sim.substrate.hidden_occupation,sim.session.binary_frame(),
        &mut work,&mut rests).is_none());
    assert_eq!(rests,0);
    assert_eq!(sim.substrate.occupancy.generation(),generation);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.entities).unwrap(),actor_bytes);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap(),cell_bytes);
    let address=sim.substrate.entities.regional_address(candidates[0].id).unwrap();
    assert!(sim.substrate.entities.publish_regional_movement_batch(
        &[(address,true,0),(address,true,1)],|_,_,_|panic!("duplicate grant executed")).is_none());
    let foreign=sim.substrate.entities.clone().regional_address(candidates[0].id).unwrap();
    assert!(sim.substrate.entities.publish_regional_movement_batch(
        &[(address,true,0),(foreign,true,1)],|_,_,_|panic!("foreign grant executed")).is_none());
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.entities).unwrap(),actor_bytes);
    assert_eq!(sim.substrate.entities.regional_closed_walk_evidence().batches,0);
    eprintln!("spatial_closed_walk_refusal occupied_destination=true duplicate_cell=true duplicate_actor=true foreign_address=true no_partial_write=true");
}


fn spatial_track_fixture(conflict:bool)->(Simulation,RuleSet,[MoveCandidate;2]) {
    // Original proven two-node TrackStart fixture, now two actual tanks.
    let rules=RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nROT=10\n\
         SpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    )).unwrap();
    let mut sim=rival_arena(&rules,0xA1);
    sim.map.overlay_grid=Some(OverlayGrid::new(32,32));
    let coords=if conflict {[(10,10),(12,10)]} else {[(10,10),(20,10)]};
    let mut ids=Vec::new();
    for (i,(x,y)) in coords.into_iter().enumerate(){
        let id=sim.spawn_object("MTNK",if conflict && i==1 {"Russians"}else{"Americans"},x,y,0,&rules).expect("tank");
        let west=conflict && i==1;
        let dest=if west {x-1}else{x+1};
        let (entity,facing)=sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
        facing.snap(if west {0xC000}else{0x4000},sim.session.binary_frame());
        entity.navigation.path_replay_mut().set_directions_for_test(vec![if west {6}else{2},0]);
        let mut loco=LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()
            .with_destination_for_test(Some(DriveCoord::cell(dest,y-1,0)))));
        entity.locomotor=Some(loco);
        ids.push(id);
    }
    let candidates=[0,1].map(|i|MoveCandidate::new(ids[i],
        sim.substrate.entities.slot_of(ids[i]).unwrap(),false));
    (sim,rules,candidates)
}

fn spatial_track_install(sim:&mut Simulation,tile:u16,parallel:bool) {
    assert!(sim.substrate.entities.enable_regional_storage(tile,parallel));
    assert!(sim.substrate.occupancy.enable_regional_storage(tile));
    assert!(sim.substrate.raw_cell_occupation.enable_regional_storage(tile));
}

fn spatial_track_drain(sim:&mut Simulation)->(bool,Vec<usize>,bool,Vec<(u16,u16)>,bool,Vec<(u16,u16)>) {
    let (mut actors,mut cells,mut raw)=(Vec::new(),Vec::new(),Vec::new());
    let a=sim.substrate.entities.drain_blocker_changes(|slot|actors.push(slot));
    let c=sim.substrate.occupancy.drain_entry_dirty(|cell|cells.push(cell));
    let r=sim.substrate.raw_cell_occupation.drain_entry_dirty(|cell|raw.push(cell));
    (a,actors,c,cells,r,raw)
}

fn spatial_track_equal(dense:&mut Simulation,regional:&mut Simulation) {
    assert_eq!(regional.state_hash(),dense.state_hash());
    assert_eq!(regional.substrate.occupancy.generation(),dense.substrate.occupancy.generation());
    assert_eq!(regional.substrate.raw_cell_occupation.writes(),dense.substrate.raw_cell_occupation.writes());
    assert_eq!(crate::util::save_codec::serialize(&regional.substrate.entities).unwrap(),
        crate::util::save_codec::serialize(&dense.substrate.entities).unwrap());
    assert_eq!(crate::util::save_codec::serialize(&regional.substrate.occupancy).unwrap(),
        crate::util::save_codec::serialize(&dense.substrate.occupancy).unwrap());
    assert_eq!(crate::util::save_codec::serialize(&regional.substrate.raw_cell_occupation).unwrap(),
        crate::util::save_codec::serialize(&dense.substrate.raw_cell_occupation).unwrap());
    assert_eq!(regional.substrate.raw_cell_occupation,dense.substrate.raw_cell_occupation);
    assert_eq!(spatial_track_drain(regional),spatial_track_drain(dense));
}

#[test]
fn spatial_closed_track_native_starts_publish_real_raw_claims() {
    for parallel in [false,true] {
        let (mut regional,rules,candidates)=spatial_track_fixture(false);
        let mut dense=regional.clone();
        let ordinary=candidates.map(|c|MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
        spatial_track_install(&mut regional,16,parallel);
        spatial_track_drain(&mut dense);
        spatial_track_drain(&mut regional);
        let dp=spatial_pose_plan(&dense,&rules,&ordinary);
        let rp=spatial_pose_plan(&regional,&rules,&candidates);
        let starts:Vec<_>=rp.pages.iter().flat_map(|p|p.ordered.iter()).filter_map(|(_,u)|
            if let PureMove::Track{start:Some(start),step}=u {Some((*start,**step))}else{None}).collect();
        assert_eq!(starts.len(),2,"NOT_COVERED: actual native two-vehicle TrackStart required");
        assert!(starts.iter().all(|(start,_)|start.handoff_plane.is_some()&&!start.install_batched_path));
        let release_count=starts.iter().filter(|(_,step)|step.unmark_start.is_some()).count();
        dense.substrate.entities.begin_pass();
        regional.substrate.entities.begin_pass();
        let (mut a,mut b)=(0,0);
        assert_eq!(commit(&mut dense,rules.ares_form(),&ordinary,dp,&mut a),
            (vec![true,true],Vec::<usize>::new()));
        assert_eq!(commit(&mut regional,rules.ares_form(),&candidates,rp,&mut b),
            (vec![true,true],Vec::<usize>::new()));
        assert_eq!(a,b);
        spatial_track_equal(&mut dense,&mut regional);
        let stats=regional.substrate.entities.regional_closed_track_evidence();
        assert_eq!((stats.batches,stats.tracks,stats.starts,stats.raw_marks),(1,2,2,4));
        assert_eq!((stats.max_actor_regions,stats.max_raw_regions),(2,2));
        assert!(stats.raw_clears>=release_count as u64);
        for (i,(start,step)) in starts.iter().enumerate(){
            for (at,layer) in start.handoff_plane.into_iter().chain([start.claim_plane]){
                if step.unmark_start.is_none_or(|(cell,_)|cell!=at)
                    && step.unmark_handoff.is_none_or(|(cell,_)|cell!=at) {
                    assert_ne!(regional.substrate.raw_cell_occupation.bits_at(
                        RawCellKey::Real(at.0,at.1),layer)&VEHICLE_OCCUPATION_BIT,0);
                }
            }
            if step.unmark_start.is_some(){
                assert!(!regional.substrate.entities.foot_occupation_enabled_at(candidates[i].slot));
            }
        }
        if !parallel {
            assert_eq!((stats.max_actor_threads,stats.max_raw_threads),(1,1));
            assert_eq!((stats.actor_overlap_phases,stats.raw_overlap_phases),(0,0));
        }
        eprintln!("spatial_closed_track_native_starts parallel={parallel} actual_planner=true actual_rows=true phase_closed=true native_bytes_and_journals_equal=true start_releases={release_count} stats={stats:?}");
    }
}

#[test]
fn spatial_closed_track_crossing_and_raw_release_match_native_receiver() {
    // Explicit native TrackStep receiver fixture derived from
    // track_active_cell_crossing_commits_occupancy_pure. This is NOT
    // evidence that the planner itself generated the track.
    for parallel in [false,true] {
        let (mut regional,rules,candidates)=spatial_track_fixture(false);
        for (i,c) in candidates.iter().enumerate(){
            let x=if i==0{10}else{20};
            regional.substrate.raw_cell_occupation.mark_ground(x,10,VEHICLE_OCCUPATION_BIT);
            regional.substrate.raw_cell_occupation.mark_deck(x,10,VEHICLE_OCCUPATION_BIT);
            regional.substrate.entities.get_mut(c.id).unwrap().mark_ares_alt_occupation(true);
        }
        let mut dense=regional.clone();
        let ordinary=candidates.map(|c|MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
        spatial_track_install(&mut regional,11,parallel);
        spatial_track_drain(&mut dense);spatial_track_drain(&mut regional);
        let make=|sim:&Simulation,cs:&[MoveCandidate;2]| {
            let plans=cs.iter().enumerate().map(|(i,c)|{
                let x=if i==0{10}else{20};
                let mut new_pos=sim.substrate.entities.get(c.id).unwrap().position;
                new_pos.put_location(DriveCoord::cell(x+1,10,0));
                MovePlan::Pure{slot:c.slot,update:PureMove::Track{start:None,step:Box::new(TrackStep{
                    family:TrackFamily::Drive,slope:None,new_pos,
                    new_facing:sim.substrate.entities.body_facing(c.id).unwrap(),
                    new_target:None,new_applied_bits:None,new_progress:TrackProgress::for_test(0,3,false,0),
                    moved_steps:1,unmark_start:Some(((x,10),MovementLayer::Ground)),unmark_handoff:None,
                    crossing:Some(TrackCellCrossing{old_cell:(x,10),old_layer:MovementLayer::Ground,
                        new_cell:(x+1,10),new_layer:MovementLayer::Ground,
                        bridge_update:super::super::movement_bridge::BridgeStateUpdate::Unchanged}),
                })}}
            }).collect::<Vec<_>>();
            MovementScratch::pack(&plans)
        };
        let dp=make(&dense,&ordinary);let rp=make(&regional,&candidates);
        dense.substrate.entities.begin_pass();regional.substrate.entities.begin_pass();
        let (mut a,mut b)=(0,0);
        // Explicit Ares native receiver test: previous retained deck and
        // requested ground are both cleared, as in raw_mark_track_on_entity.
        assert_eq!(commit(&mut dense,true,&ordinary,dp,&mut a),(vec![true,true],Vec::<usize>::new()));
        assert_eq!(commit(&mut regional,true,&candidates,rp,&mut b),(vec![true,true],Vec::<usize>::new()));
        assert_eq!(a,b);
        spatial_track_equal(&mut dense,&mut regional);
        let stats=regional.substrate.entities.regional_closed_track_evidence();
        assert_eq!((stats.batches,stats.tracks,stats.crossings,stats.seam_crossings),(1,2,2,1));
        assert_eq!((stats.raw_clears,stats.raw_writes,stats.cell_writes),(4,2,4));
        assert_eq!((stats.max_actor_regions,stats.max_raw_regions,stats.max_cell_regions),(2,2,2));
        for (i,c) in candidates.iter().enumerate(){
            let x=if i==0{10}else{20};
            assert_eq!(regional.substrate.raw_cell_occupation.ground_bits(x,10)&VEHICLE_OCCUPATION_BIT,0);
            assert_eq!(regional.substrate.raw_cell_occupation.deck_bits(x,10)&VEHICLE_OCCUPATION_BIT,0);
            assert!(!regional.substrate.entities.foot_occupation_enabled_at(c.slot));
            assert!(regional.substrate.entities.get(c.id).unwrap().ares_alt_occupation().is_none());
            assert_eq!(regional.substrate.entities.get(c.id).unwrap().position.rx(),x+1);
            assert!(regional.substrate.occupancy.get(x+1,10).unwrap().iter().any(|o|o.entity_id==c.id));
        }
        eprintln!("spatial_closed_track_native_crossing parallel={parallel} explicit_receiver_fixture=true actual_rows=true ares_dual_plane_clear=true exact_native_bytes_and_journals=true stats={stats:?}");
    }
}

#[test]
fn spatial_closed_track_refuses_changed_raw_claim_before_mutation() {
    let (mut sim,rules,candidates)=spatial_track_fixture(false);
    spatial_track_install(&mut sim,16,true);
    let plan=spatial_pose_plan(&sim,&rules,&candidates);
    let claims:Vec<_>=plan.pages.iter().flat_map(|p|p.ordered.iter()).filter_map(|(_,u)|
        if let PureMove::Track{start:Some(start),..}=u {Some(start.claim_plane)}else{None}).collect();
    assert_eq!(claims.len(),2);
    let (at,layer)=claims[1];
    if layer==MovementLayer::Bridge {sim.substrate.raw_cell_occupation.mark_deck(at.0,at.1,VEHICLE_OCCUPATION_BIT);}
    else {sim.substrate.raw_cell_occupation.mark_ground(at.0,at.1,VEHICLE_OCCUPATION_BIT);}
    spatial_track_drain(&mut sim);
    let old_generation=sim.substrate.occupancy.generation();
    let old_writes=sim.substrate.raw_cell_occupation.writes();
    let old_hash=sim.state_hash();
    let old_actors=crate::util::save_codec::serialize(&sim.substrate.entities).unwrap();
    let old_cells=crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap();
    let old_raw=crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap();
    let (mut work,mut rests)=(candidates,0);
    assert!(try_commit_closed_track_phase(&plan.pages,&mut sim.substrate.entities,
        &mut sim.substrate.occupancy,&sim.substrate.hidden_occupation,&mut sim.substrate.raw_cell_occupation,
        rules.ares_form(),sim.session.binary_frame(),&mut work,&mut rests).is_none());
    assert_eq!(rests,0);
    assert_eq!(sim.state_hash(),old_hash);
    assert_eq!(sim.substrate.occupancy.generation(),old_generation);
    assert_eq!(sim.substrate.raw_cell_occupation.writes(),old_writes);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.entities).unwrap(),old_actors);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap(),old_cells);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap(),old_raw);
    assert_eq!(sim.substrate.entities.regional_closed_track_evidence().batches,0);
    // Real preplanned native actions must now fall back in native order.
    // The ordinary control uses a separately produced plan before the
    // raw mutation, so it sees the same stale claim, not a replanned route.
    let (ordinary_before,ordinary_rules,ordinary_candidates)=spatial_track_fixture(false);
    let ordinary_plan=spatial_pose_plan(&ordinary_before,&ordinary_rules,&ordinary_candidates);
    // Use the original dense fixture and change the same actual raw plane.
    let mut dense=ordinary_before;
    if layer==MovementLayer::Bridge {dense.substrate.raw_cell_occupation.mark_deck(at.0,at.1,VEHICLE_OCCUPATION_BIT);}
    else {dense.substrate.raw_cell_occupation.mark_ground(at.0,at.1,VEHICLE_OCCUPATION_BIT);}
    spatial_track_drain(&mut dense);
    dense.substrate.entities.begin_pass();sim.substrate.entities.begin_pass();
    let (mut a,mut b)=(0,0);
    let left=commit(&mut dense,rules.ares_form(),&ordinary_candidates,ordinary_plan,&mut a);
    let right=commit(&mut sim,rules.ares_form(),&candidates,plan,&mut b);
    assert_eq!(left,right);
    assert_eq!(left,(vec![true,false],vec![1]));
    assert_eq!(a,b);
    spatial_track_equal(&mut dense,&mut sim);
    assert_eq!(sim.substrate.entities.regional_closed_track_evidence().batches,0);
    eprintln!("spatial_closed_track_refusal changed_raw_claim=true no_partial_write=true native_ordered_fallback=true");
}

#[test]
fn spatial_closed_track_actual_competing_native_starts_keep_order() {
    let (mut regional,rules,candidates)=spatial_track_fixture(true);
    let mut dense=regional.clone();
    let ordinary=candidates.map(|c|MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
    spatial_track_install(&mut regional,11,true);
    spatial_track_drain(&mut dense);spatial_track_drain(&mut regional);
    let dp=spatial_pose_plan(&dense,&rules,&ordinary);
    let rp=spatial_pose_plan(&regional,&rules,&candidates);
    let claims:Vec<_>=rp.pages.iter().flat_map(|p|p.ordered.iter()).filter_map(|(_,u)|
        if let PureMove::Track{start:Some(start),..}=u {Some(start.claim_plane)}else{None}).collect();
    assert_eq!(claims.len(),2,"NOT_COVERED: two actual competing native TrackStart plans");
    assert_eq!(claims[0].0,claims[1].0,"NOT_COVERED: same actual claimed cell");
    assert_eq!(claims[0].0,(11,9));
    dense.substrate.entities.begin_pass();regional.substrate.entities.begin_pass();
    let (mut a,mut b)=(0,0);
    let left=commit(&mut dense,rules.ares_form(),&ordinary,dp,&mut a);
    let right=commit(&mut regional,rules.ares_form(),&candidates,rp,&mut b);
    assert_eq!(left,right);
    assert_eq!(left,(vec![true,false],vec![1]),"native first claimant must win and later receiver defer");
    assert_eq!(a,b);
    spatial_track_equal(&mut dense,&mut regional);
    assert_eq!(regional.substrate.entities.regional_closed_track_evidence().batches,0);
    eprintln!("spatial_closed_track_native_conflict actual_planner=true same_cell=true first_claimant_wins=true second_deferred=true canonical_equal=true");
}


fn spatial_unified_fixture(conflict:bool)->(Simulation,RuleSet,[MoveCandidate;3]) {
    let rules=RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSpeed=6\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nROT=10\n\
         SpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n"
    )).unwrap();
    let mut sim=rival_arena(&rules,0xA1);
    sim.map.overlay_grid=Some(OverlayGrid::new(32,32));
    // On the conflict fixture the two native TrackStart plans claim
    // (11,9), as in the already verified Wave4D competition fixture.
    let coords=if conflict {[(10,10),(12,10)]} else {[(10,10),(20,10)]};
    let mut ids=Vec::new();
    for (i,(x,y)) in coords.into_iter().enumerate() {
        let id=sim.spawn_object("MTNK",if conflict && i==1 {"Russians"}else{"Americans"},x,y,0,&rules).unwrap();
        let west=conflict && i==1;
        let dest=if west {x-1}else{x+1};
        let (entity,facing)=sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
        facing.snap(if west {0xC000}else{0x4000},sim.session.binary_frame());
        entity.navigation.path_replay_mut().set_directions_for_test(vec![if west {6}else{2},0]);
        let mut loco=LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()
            .with_destination_for_test(Some(DriveCoord::cell(dest,y-1,0)))));
        entity.locomotor=Some(loco);
        ids.push(id);
    }
    let (x,y)=(20u16,14u16);
    let id=sim.spawn_object("E1","Americans",x,y,0,&rules).unwrap();
    for cell in [(x,y),(x+1,y)] {
        crate::sim::world::recalculate_track_cell(sim.playfield_bounds(),
            &mut sim.map.zone_grid,&mut sim.map.path_grid,&sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,&mut sim.map.overlay_grid,cell,Some(rules.overlay_registry()));
    }
    let actor=sim.substrate.entities.get_mut(id).unwrap();
    actor.position.put_location(DriveCoord{x:i32::from(x)*256+250,y:i32::from(y)*256+128,z:0});
    let mut loco=LocomotorState::for_test_kind(LocomotorKind::Walk);
    loco.set_walk_destination(Some(DriveCoord::cell(x+2,y,0)));
    loco.set_step_head(Some(DriveCoord::cell(x+1,y,0)));
    actor.locomotor=Some(loco);
    ids.push(id);
    let candidates=[0,1,2].map(|i|MoveCandidate::new(ids[i],
        sim.substrate.entities.slot_of(ids[i]).unwrap(),false));
    (sim,rules,candidates)
}

#[test]
fn spatial_unified_native_walk_track_same_phase() {
    for parallel in [false,true] {
        let (mut regional,rules,candidates)=spatial_unified_fixture(false);
        let mut dense=regional.clone();
        let ordinary=candidates.map(|c|MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
        spatial_track_install(&mut regional,16,parallel);
        spatial_track_drain(&mut dense);spatial_track_drain(&mut regional);
        let dp=spatial_pose_plan(&dense,&rules,&ordinary);
        let rp=spatial_pose_plan(&regional,&rules,&candidates);
        assert_eq!(rp.pages.iter().flat_map(|p|p.ordered.iter()).filter(|(_,u)|matches!(u,PureMove::Track{start:Some(_),..})).count(),2);
        assert_eq!(rp.pages.iter().flat_map(|p|p.ordered.iter()).filter(|(_,u)|matches!(u,PureMove::WalkCrossCell{..})).count(),1);
        dense.substrate.entities.begin_pass();regional.substrate.entities.begin_pass();
        let (mut a,mut b)=(0,0);
        let left=commit(&mut dense,rules.ares_form(),&ordinary,dp,&mut a);
        let right=commit(&mut regional,rules.ares_form(),&candidates,rp,&mut b);
        assert_eq!(left,(vec![true,true,true],Vec::<usize>::new()));
        assert_eq!(left,right);assert_eq!(a,b);
        spatial_track_equal(&mut dense,&mut regional);
        let stats=regional.substrate.entities.regional_unified_movement_evidence();
        assert_eq!((stats.batches,stats.mixed_batches,stats.walks,stats.tracks,stats.unmarks),(1,1,1,2,0));
        assert_eq!((stats.actor_writes,stats.cell_writes,stats.raw_marks),(3,2,4));
        assert_eq!((stats.max_actor_regions,stats.max_raw_regions),(2,2));
        assert_eq!(regional.substrate.entities.get(candidates[2].id).unwrap().position.rx(),21);
        if !parallel {
            assert_eq!((stats.max_actor_threads,stats.max_raw_threads,stats.max_cell_threads),(1,1,1));
            assert_eq!((stats.actor_overlap_phases,stats.raw_overlap_phases,stats.cell_overlap_phases),(0,0,0));
        }
        eprintln!("spatial_unified_native_mixed parallel={parallel} actual_planner=true infantry_and_vehicle_same_phase=true exact_native_bytes_and_journals=true stats={stats:?}");
    }
}

#[test]
fn spatial_unified_unmark_local_raw_and_foot_order() {
    // Explicit native receiver fixture: the verified Wave4C walker and
    // Wave4D TrackStep UnmarkLocal packing; not planner coverage for release.
    for parallel in [false,true] {
        let (mut regional,rules,candidates)=spatial_unified_fixture(false);
        for (i,c) in candidates[..2].iter().enumerate(){
            let x=if i==0{10}else{20};
            regional.substrate.raw_cell_occupation.mark_ground(x,10,VEHICLE_OCCUPATION_BIT);
            regional.substrate.raw_cell_occupation.mark_deck(x,10,VEHICLE_OCCUPATION_BIT);
            regional.substrate.entities.get_mut(c.id).unwrap().mark_ares_alt_occupation(true);
        }
        let mut dense=regional.clone();
        let ordinary=candidates.map(|c|MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
        spatial_track_install(&mut regional,16,parallel);
        spatial_track_drain(&mut dense);spatial_track_drain(&mut regional);
        let make=|sim:&Simulation,cs:&[MoveCandidate;3]|{
            let mut plans=Vec::new();
            for (i,c) in cs[..2].iter().enumerate(){
                let x:u16=if i==0{10}else{20};
                let mut pos=sim.substrate.entities.get(c.id).unwrap().position;
                pos.put_location(DriveCoord{x:i32::from(x)*256+140,y:10*256+128,z:0});
                plans.push(MovePlan::Pure{slot:c.slot,update:PureMove::Track{start:None,step:Box::new(TrackStep{
                    family:TrackFamily::Drive,slope:None,new_pos:pos,
                    new_facing:sim.substrate.entities.body_facing(c.id).unwrap(),
                    new_target:None,new_applied_bits:None,new_progress:TrackProgress::for_test(0,1,false,0),
                    moved_steps:1,unmark_start:Some(((x,10),MovementLayer::Ground)),unmark_handoff:None,crossing:None,
                })}});
            }
            let c=cs[2];
            let mut pos=sim.substrate.entities.get(c.id).unwrap().position;
            pos.put_location(DriveCoord::cell(21,14,0));
            plans.push(MovePlan::Pure{slot:c.slot,update:PureMove::WalkCrossCell{
                old_cell:(20,14),old_layer:MovementLayer::Ground,new_cell:(21,14),new_layer:MovementLayer::Ground,
                new_pos:pos,new_facing:sim.substrate.entities.body_facing(c.id).unwrap(),
                bridge_update:super::super::movement_bridge::BridgeStateUpdate::Unchanged,new_sub_cell:2,
            }});
            MovementScratch::pack(&plans)
        };
        let dp=make(&dense,&ordinary);let rp=make(&regional,&candidates);
        assert_eq!(rp.pages.iter().flat_map(|p|p.actions.iter()).filter(|a|matches!(a,Action::UnmarkLocal(..))).count(),2);
        dense.substrate.entities.begin_pass();regional.substrate.entities.begin_pass();
        let (mut a,mut b)=(0,0);
        let left=commit(&mut dense,true,&ordinary,dp,&mut a);
        let right=commit(&mut regional,true,&candidates,rp,&mut b);
        assert_eq!(left,(vec![true,true,true],Vec::<usize>::new()));
        assert_eq!(left,right);assert_eq!(a,b);
        spatial_track_equal(&mut dense,&mut regional);
        let stats=regional.substrate.entities.regional_unified_movement_evidence();
        assert_eq!((stats.batches,stats.mixed_batches,stats.walks,stats.tracks,stats.unmarks),(1,1,1,0,2));
        assert_eq!((stats.actor_writes,stats.raw_clears,stats.raw_writes,stats.cell_writes),(3,2,2,2));
        for (i,c) in candidates[..2].iter().enumerate(){
            let x=if i==0{10}else{20};
            assert_eq!(regional.substrate.raw_cell_occupation.ground_bits(x,10)&VEHICLE_OCCUPATION_BIT,0);
            assert_ne!(regional.substrate.raw_cell_occupation.deck_bits(x,10)&VEHICLE_OCCUPATION_BIT,0);
            assert!(!regional.substrate.entities.foot_occupation_enabled_at(c.slot));
            assert_eq!(regional.substrate.entities.get(c.id).unwrap().ares_alt_occupation(),Some(true));
        }
        eprintln!("spatial_unified_unmark parallel={parallel} explicit_receiver_fixture=true actual_raw_rows=true native_plane_and_foot_order=true stats={stats:?}");
    }
}

#[test]
fn spatial_unified_mixed_native_conflict_keeps_claim_priority() {
    let (mut regional,rules,candidates)=spatial_unified_fixture(true);
    let mut dense=regional.clone();
    let ordinary=candidates.map(|c|MoveCandidate::new(c.id,dense.substrate.entities.slot_of(c.id).unwrap(),false));
    spatial_track_install(&mut regional,11,true);
    spatial_track_drain(&mut dense);spatial_track_drain(&mut regional);
    let dp=spatial_pose_plan(&dense,&rules,&ordinary);
    let rp=spatial_pose_plan(&regional,&rules,&candidates);
    let claims:Vec<_>=rp.pages.iter().flat_map(|p|p.ordered.iter()).filter_map(|(_,u)|
        if let PureMove::Track{start:Some(start),..}=u {Some(start.claim_plane)}else{None}).collect();
    assert_eq!(claims.len(),2);
    assert_eq!(claims[0].0,(11,9));assert_eq!(claims[0].0,claims[1].0);
    assert_eq!(rp.pages.iter().flat_map(|p|p.ordered.iter()).filter(|(_,u)|matches!(u,PureMove::WalkCrossCell{..})).count(),1);
    let hash=regional.state_hash();
    let mut work=candidates;
    let mut rests=0;
    assert!(try_commit_closed_track_phase(&rp.pages,&mut regional.substrate.entities,
        &mut regional.substrate.occupancy,&regional.substrate.hidden_occupation,&mut regional.substrate.raw_cell_occupation,
        rules.ares_form(),regional.session.binary_frame(),&mut work,&mut rests).is_none());
    assert_eq!(regional.state_hash(),hash);assert_eq!(rests,0);
    dense.substrate.entities.begin_pass();regional.substrate.entities.begin_pass();
    let (mut a,mut b)=(0,0);
    let left=commit(&mut dense,rules.ares_form(),&ordinary,dp,&mut a);
    let right=commit(&mut regional,rules.ares_form(),&candidates,rp,&mut b);
    assert_eq!(left,(vec![true,false,true],vec![1]));
    assert_eq!(left,right);assert_eq!(a,b);
    spatial_track_equal(&mut dense,&mut regional);
    assert_eq!(regional.substrate.entities.regional_unified_movement_evidence().batches,0);
    eprintln!("spatial_unified_native_conflict actual_planner=true mixed_phase=true same_cell=true first_claimant_wins=true second_deferred=true canonical_equal=true");
}


#[test]
fn spatial_unified_cross_kind_recipient_refusal_before_writes() {
    let (mut sim,rules,candidates)=spatial_unified_fixture(false);
    spatial_track_install(&mut sim,16,true);
    let mut plan=spatial_pose_plan(&sim,&rules,&candidates);
    let claim=plan.pages.iter().flat_map(|p|p.ordered.iter()).find_map(|(_,u)|
        if let PureMove::Track{start:Some(start),..}=u {Some(start.claim_plane.0)}else{None}).unwrap();
    let update=plan.pages.iter_mut().flat_map(|p|p.ordered.iter_mut()).find_map(|(_,u)|
        if let PureMove::WalkCrossCell{new_cell,new_pos,..}=u {Some((new_cell,new_pos))}else{None}).unwrap();
    *update.0=claim;
    update.1.put_location(DriveCoord::cell(claim.0,claim.1,0));
    spatial_track_drain(&mut sim);
    let hash=sim.state_hash();
    let actor=crate::util::save_codec::serialize(&sim.substrate.entities).unwrap();
    let cell=crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap();
    let raw=crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap();
    let generation=sim.substrate.occupancy.generation();
    let writes=sim.substrate.raw_cell_occupation.writes();
    let mut work=candidates;
    let mut rests=0;
    assert!(try_commit_closed_track_phase(&plan.pages,&mut sim.substrate.entities,
        &mut sim.substrate.occupancy,&sim.substrate.hidden_occupation,&mut sim.substrate.raw_cell_occupation,
        rules.ares_form(),sim.session.binary_frame(),&mut work,&mut rests).is_none());
    assert_eq!(rests,0);assert_eq!(sim.state_hash(),hash);
    assert_eq!(sim.substrate.occupancy.generation(),generation);
    assert_eq!(sim.substrate.raw_cell_occupation.writes(),writes);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.entities).unwrap(),actor);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap(),cell);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap(),raw);
    assert_eq!(sim.substrate.entities.regional_unified_movement_evidence().batches,0);
    eprintln!("spatial_unified_cross_kind_refusal explicit_conflict_fixture=true walk_cell_overlaps_track_raw_claim=true no_partial_write=true");
}


fn spatial_ready_route_fixture()->(Simulation,RuleSet,[MoveCandidate;2]) {
    spatial_ready_route_fixture_with_facings([0x4000,0x4000])
}

fn spatial_ready_route_fixture_with_facings(facings:[u16;2])->(Simulation,RuleSet,[MoveCandidate;2]) {
    let rules=RuleSet::from_ini(&clear_ground_ini(
        "[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSpeed=6\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nROT=10\n\
         SpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n"
    )).unwrap();
    let mut sim=rival_arena(&rules,0xA8);
    sim.map.overlay_grid=Some(OverlayGrid::new(32,32));
    let mut ids=Vec::new();
    for (x,heading) in [10u16,20u16].into_iter().zip(facings) {
        let id=sim.spawn_object("MTNK","Americans",x,10,0,&rules).unwrap();
        crate::sim::world::recalculate_track_cell(sim.playfield_bounds(),
            &mut sim.map.zone_grid,&mut sim.map.path_grid,&mut sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,&mut sim.map.overlay_grid,(x,10),Some(rules.overlay_registry()));
        let (entity,facing)=sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
        facing.snap(heading,sim.session.binary_frame());
        entity.navigation.set_nav_com_for_test(Some(NavTargetRef::Cell{rx:x+3,ry:10}));
        let mut loco=LocomotorState::for_test_kind(LocomotorKind::Drive);
        loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()
            .with_destination_for_test(Some(DriveCoord::cell(x+3,10,0)))));
        entity.locomotor=Some(loco);
        ids.push(id);
    }
    super::super::path_batch::batch_path_searches(&mut sim.path_batch);
    for &id in &ids {
        super::super::path_batch::register_deferred_path_search(&mut sim.path_batch,id,WaitingRequest::NoQueue);
    }
    sim.answer_batched_work(&rules,None);
    let candidates=[0,1].map(|i|MoveCandidate::new(ids[i],sim.substrate.entities.slot_of(ids[i]).unwrap(),false));
    (sim,rules,candidates)
}

#[test]
fn spatial_closed_ready_routes_native_two_regions() {
    for parallel in [false,true] {
        let (mut dense,rules,ordinary)=spatial_ready_route_fixture();
        let (mut regional,_,candidates)=spatial_ready_route_fixture();
        assert_eq!(ordinary.map(|c|c.id),candidates.map(|c|c.id));
        spatial_track_install(&mut regional,16,parallel);
        spatial_track_drain(&mut dense);spatial_track_drain(&mut regional);
        let dp=spatial_pose_plan(&dense,&rules,&ordinary);
        let rp=spatial_pose_plan(&regional,&rules,&candidates);
        for plan in [&dp,&rp] {
            assert_eq!(plan.pages.iter().flat_map(|p|p.ordered.iter()).filter(|(_,u)|
                matches!(u,PureMove::Track{start:Some(start),..} if start.install_batched_path)).count(),2,
                "NOT_COVERED: two actual planner ready-route TrackStart actions");
        }
        dense.substrate.entities.begin_pass();regional.substrate.entities.begin_pass();
        let (mut a,mut b)=(0,0);
        let left=commit(&mut dense,rules.ares_form(),&ordinary,dp,&mut a);
        let right=commit(&mut regional,rules.ares_form(),&candidates,rp,&mut b);
        assert_eq!(left,(vec![true,true],Vec::<usize>::new()));
        assert_eq!(left,right);assert_eq!(a,b);
        spatial_track_equal(&mut dense,&mut regional);
        assert_eq!(regional.substrate.entities.regional_closed_ready_routes(),2);
        let stats=regional.substrate.entities.regional_closed_track_evidence();
        assert_eq!((stats.batches,stats.starts,stats.max_actor_regions),(1,2,2));
        assert_eq!(crate::util::save_codec::serialize(&dense.path_batch).unwrap(),
            crate::util::save_codec::serialize(&regional.path_batch).unwrap());
        assert_eq!(crate::util::save_codec::serialize(&dense.substrate.air_slots).unwrap(),
            crate::util::save_codec::serialize(&regional.substrate.air_slots).unwrap());
        for c in candidates {
            assert!(regional.substrate.entities.get(c.id).unwrap().navigation.path_replay().first_direction().is_some());
            assert!(super::super::path_batch::claim_and_take_ready_batched_route(&mut regional.path_batch,c.id).is_none());
            assert!(super::super::path_batch::claim_and_take_ready_batched_route(&mut dense.path_batch,c.id).is_none());
        }
        eprintln!("spatial_closed_ready_routes parallel={parallel} actual_planner=true actual_answers_consumed=2 duplicate_refused=true native_bytes_and_journals_equal=true stats={stats:?}");
    }
}

#[test]
fn spatial_closed_ready_routes_atomic_refusal() {
    let (mut sim,rules,candidates)=spatial_ready_route_fixture();
    spatial_track_install(&mut sim,16,true);
    let plan=spatial_pose_plan(&sim,&rules,&candidates);
    assert_eq!(plan.pages.iter().flat_map(|p|p.ordered.iter()).filter(|(_,u)|
        matches!(u,PureMove::Track{start:Some(start),..} if start.install_batched_path)).count(),2);
    let ids=candidates.map(|c|c.id);
    assert!(super::super::path_batch::claim_closed_ready_routes(&mut sim.path_batch,&[ids[0],ids[0]]).is_none());
    assert!(super::super::path_batch::claim_and_take_ready_batched_route(&mut sim.path_batch,ids[1]).is_some());
    let hash=sim.state_hash();
    let actor=crate::util::save_codec::serialize(&sim.substrate.entities).unwrap();
    let cells=crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap();
    let raw=crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap();
    let mut work=candidates;let mut rests=0;
    assert!(try_commit_closed_route_phase(&plan.pages,&mut sim.substrate.entities,
        &mut sim.substrate.occupancy,&sim.substrate.hidden_occupation,&mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,rules.ares_form(),sim.session.binary_frame(),&mut work,&mut rests).is_none());
    assert_eq!(rests,0);assert_eq!(sim.state_hash(),hash);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.entities).unwrap(),actor);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap(),cells);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap(),raw);
    assert_eq!(sim.substrate.entities.regional_closed_ready_routes(),0);
    // Failed batch must not have consumed the first answer.
    assert!(super::super::path_batch::claim_and_take_ready_batched_route(&mut sim.path_batch,ids[0]).is_some());
    eprintln!("spatial_closed_ready_routes_refusal duplicate_and_claimed_refused=true no_prefix_consumption=true no_partial_rows=true");
}


#[test]
fn spatial_closed_ready_route_tails_native_two_regions() {
    for parallel in [false,true] {
        // First compare a pose-only ready-route workset, then a mixed
        // TrackStart + ready-route turn. No manufactured planner actions.
        for (facings,expected_tails) in [([0,0],2),([0x4000,0],1)] {
            let (mut dense,rules,ordinary)=spatial_ready_route_fixture_with_facings(facings);
            let (mut regional,_,candidates)=spatial_ready_route_fixture_with_facings(facings);
            spatial_track_install(&mut regional,16,parallel);
            assert_ne!(regional.substrate.entities.regional_owner(candidates[0].id),
                regional.substrate.entities.regional_owner(candidates[1].id));
            spatial_track_drain(&mut dense);
            spatial_track_drain(&mut regional);
            let dp=spatial_pose_plan(&dense,&rules,&ordinary);
            let rp=spatial_pose_plan(&regional,&rules,&candidates);
            for plan in [&dp,&rp] {
                let tails=plan.pages.iter().flat_map(|page|page.ordered.iter()).filter(|(_,u)| matches!(u,PureMove::TrackTail {
                    stop: TrackStop::Fresh {install_batched_path:true,turn:Some(_),..},..
                })).count();
                let starts=plan.pages.iter().flat_map(|page|page.ordered.iter()).filter(|(_,u)|matches!(u,PureMove::Track {
                    start:Some(start),..} if start.install_batched_path)).count();
                assert_eq!((starts,tails),(2-expected_tails,expected_tails),
                    "NOT_COVERED: actual planner must produce ready routes and requested turns");
            }
            let raw_writes=regional.substrate.raw_cell_occupation.writes();
            let generation=regional.substrate.occupancy.generation();
            dense.substrate.entities.begin_pass();
            regional.substrate.entities.begin_pass();
            let (mut a,mut b)=(0,0);
            assert_eq!(commit(&mut dense,rules.ares_form(),&ordinary,dp,&mut a),
                (vec![true,true],Vec::<usize>::new()));
            assert_eq!(commit(&mut regional,rules.ares_form(),&candidates,rp,&mut b),
                (vec![true,true],Vec::<usize>::new()));
            assert_eq!(a,b);
            spatial_track_equal(&mut dense,&mut regional);
            assert_eq!(regional.substrate.entities.regional_closed_ready_routes(),2);
            assert_eq!(regional.substrate.entities.regional_closed_ready_route_tails(),expected_tails as u64);
            let stats=regional.substrate.entities.regional_closed_track_evidence();
            if expected_tails==2 {
                assert_eq!(stats.batches,0,"pose-only tails are not track reservation events");
                assert_eq!(regional.substrate.raw_cell_occupation.writes(),raw_writes);
                assert_eq!(regional.substrate.occupancy.generation(),generation);
            } else {
                assert_eq!((stats.batches,stats.starts,stats.max_actor_regions),(1,1,2));
            }
            assert_eq!(crate::util::save_codec::serialize(&dense.path_batch).unwrap(),
                crate::util::save_codec::serialize(&regional.path_batch).unwrap());
            assert_eq!(crate::util::save_codec::serialize(&dense.substrate.air_slots).unwrap(),
                crate::util::save_codec::serialize(&regional.substrate.air_slots).unwrap());
            for (c,heading) in candidates.into_iter().zip(facings) {
                assert!(!super::super::path_batch::ready_route_available(regional.path_batch.as_ref(),c.id));
                assert!(!super::super::path_batch::ready_route_available(dense.path_batch.as_ref(),c.id));
                if heading==0 {
                    assert!(regional.substrate.entities.get(c.id).unwrap()
                        .navigation.path_replay().first_direction().is_some());
                }
            }
            eprintln!("spatial_closed_ready_route_tails parallel={parallel} actual_planner=true tails={expected_tails} actual_answers_consumed=2 native_bytes_and_journals_equal=true");
        }
    }
}

#[test]
fn spatial_closed_ready_route_stale_ordered_fallback_defers_without_writes() {
    for regional in [false,true] {
        for heading in [0,0x4000] {
            let (mut sim,rules,candidates)=spatial_ready_route_fixture_with_facings([heading,0x4000]);
            if regional { spatial_track_install(&mut sim,16,true); }
            let work=[candidates[0]];
            let plan=spatial_pose_plan(&sim,&rules,&work);
            let actions:Vec<_>=plan.pages.iter().flat_map(|p|p.ordered.iter()).collect();
            assert_eq!(actions.len(),1);
            assert!(requires_ready_route(&actions[0].1),
                "NOT_COVERED: fallback must see an actual planner route-dependent action");
            if heading==0 {
                assert!(matches!(&actions[0].1,PureMove::TrackTail {
                    stop:TrackStop::Fresh {turn:Some(_),..},..
                }));
            } else {
                assert!(matches!(&actions[0].1,PureMove::Track {start:Some(_),..}));
            }
            let id=work[0].id;
            assert!(super::super::path_batch::claim_and_take_ready_batched_route(&mut sim.path_batch,id).is_some());
            sim.substrate.entities.begin_pass();
            spatial_track_drain(&mut sim);
            let hash=sim.state_hash();
            let actor=crate::util::save_codec::serialize(&sim.substrate.entities).unwrap();
            let cells=crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap();
            let raw=crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap();
            let path=crate::util::save_codec::serialize(&sim.path_batch).unwrap();
            let mut rests=0;
            assert_eq!(commit(&mut sim,rules.ares_form(),&work,plan,&mut rests),
                (vec![false],vec![0]),"stale route must be deferred before authoritative mutation");
            assert_eq!(rests,0);
            assert_eq!(sim.state_hash(),hash);
            assert_eq!(crate::util::save_codec::serialize(&sim.substrate.entities).unwrap(),actor);
            assert_eq!(crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap(),cells);
            assert_eq!(crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap(),raw);
            assert_eq!(crate::util::save_codec::serialize(&sim.path_batch).unwrap(),path);
            let (_,actor_dirty,_,cell_dirty,_,raw_dirty)=spatial_track_drain(&mut sim);
            assert!(actor_dirty.is_empty() && cell_dirty.is_empty() && raw_dirty.is_empty());
            assert_eq!(sim.substrate.entities.regional_closed_ready_routes(),0);
            assert!(super::super::path_batch::ready_route_available(sim.path_batch.as_ref(),candidates[1].id));
            eprintln!("spatial_closed_ready_route_stale_fallback regional={regional} heading={heading} deferred=true no_dirty_writes=true");
        }
    }
}

/// Explicit post-plan shared-list receiver fixture. The route and turning
/// action come from the actual native planner; the second list member is
/// deliberately injected after planning, not claimed as a naturally
/// admitted overlapped vehicle movement.
fn spatial_ready_route_add_shared_source(sim:&mut Simulation,rules:&RuleSet,
    candidates:&[MoveCandidate;2]) {
    for c in candidates {
        let actor=sim.substrate.entities.get(c.id).unwrap();
        let cell=(actor.position.rx(),actor.position.ry());
        let other=sim.spawn_object("MTNK","Americans",cell.0,cell.1+4,0,rules).unwrap();
        let slot=sim.substrate.entities.slot_of(other).unwrap();
        sim.substrate.occupancy.add_with_slot(cell.0,cell.1,other,Some(slot),MovementLayer::Ground,
            None,CellListInsertion::PrependNonBuilding);
        assert_eq!(sim.substrate.occupancy.get(cell.0,cell.1).unwrap()
            .first_on_layer(MovementLayer::Ground),Some(other));
    }
}

#[test]
fn spatial_closed_ready_route_shared_source_list_reorders() {
    for parallel in [false,true] {
        let (mut ordinary,rules,candidates)=spatial_ready_route_fixture_with_facings([0,0]);
        let (mut regional,_,peer)=spatial_ready_route_fixture_with_facings([0,0]);
        spatial_track_install(&mut regional,16,parallel);
        let dp=spatial_pose_plan(&ordinary,&rules,&candidates);
        let rp=spatial_pose_plan(&regional,&rules,&peer);
        for plan in [&dp,&rp] {
            assert_eq!(plan.pages.iter().flat_map(|p|p.ordered.iter())
                .filter(|(_,update)|matches!(update,PureMove::TrackTail{
                    stop:TrackStop::Fresh {install_batched_path:true,turn:Some(_),..},..
                })).count(),2,"NOT_COVERED: two actual ready-route turning actions");
        }
        spatial_ready_route_add_shared_source(&mut ordinary,&rules,&candidates);
        spatial_ready_route_add_shared_source(&mut regional,&rules,&peer);
        spatial_track_drain(&mut ordinary);
        spatial_track_drain(&mut regional);
        let generation=regional.substrate.occupancy.generation();
        let raw_writes=regional.substrate.raw_cell_occupation.writes();
        ordinary.substrate.entities.begin_pass();
        regional.substrate.entities.begin_pass();
        let (mut a,mut b)=(0,0);
        assert_eq!(commit(&mut ordinary,rules.ares_form(),&candidates,dp,&mut a),
            (vec![true,true],Vec::<usize>::new()));
        assert_eq!(commit(&mut regional,rules.ares_form(),&peer,rp,&mut b),
            (vec![true,true],Vec::<usize>::new()));
        assert_eq!(a,b);
        spatial_track_equal(&mut ordinary,&mut regional);
        assert_eq!(regional.substrate.occupancy.generation(),generation.wrapping_add(4));
        assert_eq!(regional.substrate.raw_cell_occupation.writes(),raw_writes);
        assert_eq!(regional.substrate.entities.regional_closed_ready_routes(),2);
        assert_eq!(regional.substrate.entities.regional_closed_ready_route_tails(),2);
        assert_eq!(regional.substrate.entities.regional_closed_ready_route_reorders(),2);
        assert_eq!(regional.substrate.entities.regional_closed_track_evidence().batches,0);
        for c in peer {
            let actor=regional.substrate.entities.get(c.id).unwrap();
            let list=regional.substrate.occupancy.get(actor.position.rx(),actor.position.ry()).unwrap();
            assert_eq!(list.first_on_layer(MovementLayer::Ground),Some(c.id));
            assert_eq!(list.iter_layer(MovementLayer::Ground).count(),2);
            assert!(!super::super::path_batch::ready_route_available(regional.path_batch.as_ref(),c.id));
        }
        assert_eq!(crate::util::save_codec::serialize(&ordinary.path_batch).unwrap(),
            crate::util::save_codec::serialize(&regional.path_batch).unwrap());
        eprintln!("spatial_ready_route_list_reorders parallel={parallel} actual_route_planner=true explicit_shared_list_fixture=true actual_rows=2 native_bytes_and_journals_equal=true");
    }
}

#[test]
fn spatial_closed_ready_route_duplicate_member_refuses_before_consumption() {
    let (mut sim,rules,candidates)=spatial_ready_route_fixture_with_facings([0,0]);
    spatial_track_install(&mut sim,16,true);
    let plan=spatial_pose_plan(&sim,&rules,&candidates);
    assert_eq!(plan.pages.iter().flat_map(|p|p.ordered.iter())
        .filter(|(_,update)|matches!(update,PureMove::TrackTail{
            stop:TrackStop::Fresh {install_batched_path:true,..},..
        })).count(),2);
    spatial_ready_route_add_shared_source(&mut sim,&rules,&candidates);
    let c=candidates[1];
    let actor=sim.substrate.entities.get(c.id).unwrap();
    let pos=(actor.position.rx(),actor.position.ry());
    sim.substrate.occupancy.add_with_slot(pos.0,pos.1,c.id,Some(c.slot),MovementLayer::Ground,
        None,CellListInsertion::PrependNonBuilding);
    let actor=crate::util::save_codec::serialize(&sim.substrate.entities).unwrap();
    let cells=crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap();
    let raw=crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap();
    let generation=sim.substrate.occupancy.generation();
    let mut work=candidates;
    let mut rests=0;
    assert!(try_commit_closed_route_phase(&plan.pages,&mut sim.substrate.entities,
        &mut sim.substrate.occupancy,&sim.substrate.hidden_occupation,&mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,rules.ares_form(),sim.session.binary_frame(),&mut work,&mut rests).is_none());
    assert_eq!(rests,0);
    assert_eq!(sim.substrate.occupancy.generation(),generation);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.entities).unwrap(),actor);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.occupancy).unwrap(),cells);
    assert_eq!(crate::util::save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap(),raw);
    assert_eq!(sim.substrate.entities.regional_closed_ready_route_reorders(),0);
    for c in candidates {
        assert!(super::super::path_batch::ready_route_available(sim.path_batch.as_ref(),c.id));
    }
}

/// Real batch answers and real walking planner action. As in the P1-C
/// list test, the shared source is injected after planning, deliberately
/// isolating receiver semantics from natural congestion/planner coverage.
fn spatial_ready_route_mixed_fixture(walk_first: bool)
    -> (Simulation, RuleSet, [MoveCandidate; 2], [MoveCandidate; 3]) {
    let (mut sim, rules, routes) = spatial_ready_route_fixture_with_facings([0, 0]);
    let (x, y) = (15u16, 14u16);
    let id = sim.spawn_object("E1", "Americans", x, y, 0, &rules).unwrap();
    for cell in [(x, y), (x + 1, y)] {
        crate::sim::world::recalculate_track_cell(sim.playfield_bounds(),
            &mut sim.map.zone_grid, &mut sim.map.path_grid, &sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain, &mut sim.map.overlay_grid, cell,
            Some(rules.overlay_registry()));
    }
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    actor.position.put_location(DriveCoord {
        x: i32::from(x) * 256 + 250, y: i32::from(y) * 256 + 128, z: 0,
    });
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
    loco.set_walk_destination(Some(DriveCoord::cell(x + 2, y, 0)));
    loco.set_step_head(Some(DriveCoord::cell(x + 1, y, 0)));
    actor.locomotor = Some(loco);
    let walk = MoveCandidate::new(id, sim.substrate.entities.slot_of(id).unwrap(), false);
    let candidates = if walk_first { [walk, routes[0], routes[1]] }
        else { [routes[0], walk, routes[1]] };
    (sim, rules, routes, candidates)
}

fn spatial_assert_mixed_ready_plan(plan: &MovementScratch) {
    assert_eq!(plan.pages.iter().flat_map(|p| p.ordered.iter())
        .filter(|(_, u)| matches!(u, PureMove::TrackTail {
            stop: TrackStop::Fresh { install_batched_path: true, turn: Some(_), .. }, ..
        })).count(), 2, "NOT_COVERED: actual two ready-route tails");
    assert_eq!(plan.pages.iter().flat_map(|p| p.ordered.iter())
        .filter(|(_, u)| matches!(u, PureMove::WalkCrossCell { .. })).count(), 1,
        "NOT_COVERED: actual infantry crossing");
}

#[test]
fn spatial_closed_ready_route_mixed_reorder_and_walk() {
    for parallel in [false, true] {
        for walk_first in [false, true] {
            let (mut dense, rules, routes, candidates) = spatial_ready_route_mixed_fixture(walk_first);
            let (mut regional, _, peer_routes, peer) = spatial_ready_route_mixed_fixture(walk_first);
            spatial_track_install(&mut regional, 16, parallel);
            let dp = spatial_pose_plan(&dense, &rules, &candidates);
            let rp = spatial_pose_plan(&regional, &rules, &peer);
            spatial_assert_mixed_ready_plan(&dp);
            spatial_assert_mixed_ready_plan(&rp);
            spatial_ready_route_add_shared_source(&mut dense, &rules, &routes);
            spatial_ready_route_add_shared_source(&mut regional, &rules, &peer_routes);
            spatial_track_drain(&mut dense);
            spatial_track_drain(&mut regional);
            let generation = regional.substrate.occupancy.generation();
            // Equality oracle also checks the canonical dirty journal.
            dense.substrate.entities.begin_pass();
            regional.substrate.entities.begin_pass();
            let (mut a, mut b) = (0, 0);
            let left = commit(&mut dense, rules.ares_form(), &candidates, dp, &mut a);
            let right = commit(&mut regional, rules.ares_form(), &peer, rp, &mut b);
            assert_eq!(left, (vec![true, true, true], Vec::<usize>::new()));
            assert_eq!(left, right);
            assert_eq!(a, b);
            spatial_track_equal(&mut dense, &mut regional);
            assert_eq!(regional.substrate.occupancy.generation(), generation.wrapping_add(6));
            let entities = &regional.substrate.entities;
            assert_eq!(entities.regional_closed_ready_routes(), 2);
            assert_eq!(entities.regional_closed_ready_route_tails(), 2);
            assert_eq!(entities.regional_closed_ready_route_reorders(), 2);
            assert_eq!(entities.regional_closed_ready_mixed_cell_batches(), 1);
            let stats = entities.regional_unified_movement_evidence();
            assert_eq!((stats.batches, stats.walks, stats.crossings, stats.cell_writes),
                (1, 1, 1, 2));
            assert_eq!(stats.max_cell_regions, 2, "crossing spans the region seam");
            for c in peer_routes {
                let actor = entities.get(c.id).unwrap();
                let list = regional.substrate.occupancy.get(actor.position.rx(), actor.position.ry()).unwrap();
                assert_eq!(list.first_on_layer(MovementLayer::Ground), Some(c.id));
                assert!(!super::super::path_batch::ready_route_available(regional.path_batch.as_ref(), c.id));
            }
            assert_eq!(crate::util::save_codec::serialize(&dense.path_batch).unwrap(),
                crate::util::save_codec::serialize(&regional.path_batch).unwrap());
            eprintln!("spatial_ready_route_mixed_cells parallel={parallel} walk_first={walk_first} actual_planner=true explicit_shared_list_fixture=true native_bytes_and_journals_equal=true");
        }
    }
}

#[test]
fn spatial_closed_ready_route_cross_kind_conflict_keeps_all_answers() {
    let (mut sim, rules, routes, candidates) = spatial_ready_route_mixed_fixture(false);
    spatial_track_install(&mut sim, 16, true);
    let mut plan = spatial_pose_plan(&sim, &rules, &candidates);
    spatial_assert_mixed_ready_plan(&plan);
    spatial_ready_route_add_shared_source(&mut sim, &rules, &routes);
    // Force an overlapping receiver after native planning. This is only
    // a refusal test, not a claim that the planner generates stale moves.
    let cell = {
        let a = sim.substrate.entities.get(routes[1].id).unwrap();
        (a.position.rx(), a.position.ry())
    };
    let update = plan.pages.iter_mut().flat_map(|p| p.ordered.iter_mut())
        .find_map(|(_, u)| if let PureMove::WalkCrossCell { new_cell, new_pos, .. } = u {
            Some((new_cell, new_pos))
        } else { None }).unwrap();
    *update.0 = cell;
    update.1.put_location(DriveCoord::cell(cell.0, cell.1, 0));
    spatial_track_drain(&mut sim);
    let hash = sim.state_hash();
    let answers = crate::util::save_codec::serialize(&sim.path_batch).unwrap();
    let generation = sim.substrate.occupancy.generation();
    let raw_writes = sim.substrate.raw_cell_occupation.writes();
    let mut work = candidates;
    let mut rests = 0;
    assert!(try_commit_closed_route_phase(&plan.pages, &mut sim.substrate.entities,
        &mut sim.substrate.occupancy, &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation, &mut sim.path_batch, rules.ares_form(),
        sim.session.binary_frame(), &mut work, &mut rests).is_none());
    assert_eq!(rests, 0);
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.substrate.occupancy.generation(), generation);
    assert_eq!(sim.substrate.raw_cell_occupation.writes(), raw_writes);
    assert_eq!(crate::util::save_codec::serialize(&sim.path_batch).unwrap(), answers);
    assert_eq!(spatial_track_drain(&mut sim),
        (false, Vec::<usize>::new(), false, Vec::<(u16, u16)>::new(), false, Vec::<(u16, u16)>::new()));
    assert_eq!(sim.substrate.entities.regional_closed_ready_mixed_cell_batches(), 0);
    for c in routes {
        assert!(super::super::path_batch::ready_route_available(sim.path_batch.as_ref(), c.id));
    }
}

#[test]
fn spatial_closed_movement_cell_union_rejects_duplicate_actor_grant() {
    use crate::sim::occupancy::{ClosedMovementCellEdit, ClosedRouteReorder, ClosedWalkCell};
    let (mut sim, _, routes, candidates) = spatial_ready_route_mixed_fixture(true);
    spatial_track_install(&mut sim, 16, true);
    let walk = candidates[0];
    let cell = {
        let actor = sim.substrate.entities.get(routes[0].id).unwrap();
        (actor.position.rx(), actor.position.ry())
    };
    let grid = &mut sim.substrate.occupancy;
    // A deliberately inconsistent membership fixture: each edit by itself
    // has a valid recipient, but one actor cannot own two edits in this lane.
    grid.add_with_slot(cell.0, cell.1, walk.id, Some(walk.slot),
        MovementLayer::Ground, Some(2), CellListInsertion::PrependNonBuilding);
    let cross = ClosedWalkCell {
        actor: walk.id, slot: walk.slot, old_cell: (15, 14), old_layer: MovementLayer::Ground,
        new_cell: (16, 14), new_layer: MovementLayer::Ground, sub_cell: Some(2),
    };
    let reorder = ClosedRouteReorder {
        actor: walk.id, slot: walk.slot, cell, layer: MovementLayer::Ground, sub_cell: Some(2),
    };
    assert!(grid.closed_walk_cells_valid(&[cross]));
    assert!(grid.closed_route_reorders_valid(&[reorder]));
    grid.drain_entry_dirty(|_| {});
    let before = crate::util::save_codec::serialize(&*grid).unwrap();
    let generation = grid.generation();
    for edits in [
        [ClosedMovementCellEdit::Cross(cross), ClosedMovementCellEdit::Reorder(reorder)],
        [ClosedMovementCellEdit::Reorder(reorder), ClosedMovementCellEdit::Cross(cross)],
    ] {
        assert!(!grid.closed_movement_cells_valid(&edits));
        assert!(grid.publish_closed_movement_cells(&edits, true).is_none());
    }
    assert_eq!(grid.generation(), generation);
    assert_eq!(crate::util::save_codec::serialize(&*grid).unwrap(), before);
    assert!(!grid.drain_entry_dirty(|cell| panic!("unexpected dirty cell {cell:?}")));
}
