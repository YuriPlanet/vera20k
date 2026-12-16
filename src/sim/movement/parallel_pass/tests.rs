use super::*;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::movement::drive_locomotion::DriveLocomotionRuntime;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::track_process::TrackProgress;
use crate::sim::world::Simulation;

fn move_view<'a>(
    sim: &'a Simulation,
    rules: &'a RuleSet,
    dummy: &'a SharedCellDummy,
) -> ParallelMoveView<'a> {
    ParallelMoveView {
        entities: &sim.substrate.entities,
        spawn_managers: &sim.substrate.spawn_managers,
        slave_managers: &sim.substrate.slave_managers,
        playfield_bounds: sim.playfield_bounds(),
        playfield_size_height: sim.playfield_size_height(),
        object_placement_scope_depth: sim.object_placement_scope_depth(),
        occupancy: &sim.substrate.occupancy,
        raw_cell_occupation: &sim.substrate.raw_cell_occupation,
        interner: &sim.interner,
        terrain_objects: &sim.terrain_objects,
        session: &sim.session,
        debug_tools: &sim.debug_tools,
        fog: &sim.fog,
        alliances: &sim.house_alliances,
        teams: &*sim.team_script_vm,
        houses: &sim.houses,
        zone_grid: sim.map.zone_grid.as_ref(),
        path_grid: sim.map.path_grid.as_deref(),
        resolved_terrain: sim.map.resolved_terrain.as_ref(),
        dummy,
        overlay_grid: sim.map.overlay_grid.as_ref(),
        ares_firestorm: &sim.ares_firestorm,
        path_batch: sim.path_batch.as_ref(),
        entry_facts: None,
        terrain_speed_config: *sim.terrain_speed_config(),
        rules,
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
                PureMove::TrackActiveSameCell(Box::new(TrackActiveSameCellPlan {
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
                }))
            }
            _ => PureMove::BlockedWait { defer_path: None },
        };
        sim.substrate.entities.insert(actor);
        let slot = sim.substrate.entities.slot_of(id).unwrap();
        candidates.push(MoveCandidate {
            id,
            slot,
            entered_quiet: false,
            body_frame_before_process: None,
        });
        plans.push(MovePlan::Pure { slot, update });
    }
    candidates.reverse();
    plans.reverse();
    let packed = MovementBatch::pack(&plans);
    let mut local_count = 0usize;
    let mut page_movers = 0u32;
    let mut page_steps = 0u32;
    for (page_idx, page) in packed.pages().iter().enumerate() {
        assert!(page.ordered.is_empty(), "no world-touching ordered plans expected");
        page_movers += page.movers_total;
        page_steps += page.moved_steps;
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
    assert_eq!(page_movers, 1801);
    assert_eq!(page_steps, 600);
    let run = |sim: &mut Simulation, chunk| {
        sim.substrate.entities.begin_pass();
        let mut stats = MovementTickStats::default();
        let mut rests = 0;
        for (ids, updates) in candidates.chunks(chunk).zip(plans.chunks(chunk)) {
            let (admitted, deferred) = apply_pure_movement_batch(
                &mut sim.substrate.entities,
                &mut sim.substrate.occupancy,
                &sim.substrate.hidden_occupation,
                &mut sim.substrate.raw_cell_occupation,
                &mut sim.path_batch,
                &mut rests,
                &mut stats,
                None,
                None,
                None,
                false,
                0,
                ids,
                &MovementBatch::pack(updates),
            );
            assert!(deferred.is_empty() && admitted.iter().all(|&ok| ok));
        }
        assert_eq!(stats.moved_steps, 600);
        assert_eq!(stats.movers_total, 1801);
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];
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
            update: PureMove::TrackFreshAccept(plan),
            ..
        } if plan.handoff_plane.is_some() => {
            assert_eq!(plan.accepted_cell, (11, 9));
            plan.handoff_plane.unwrap()
        }
        other => panic!("expected 2-node TrackFreshAccept with handoff, got {other:?}"),
    };
    let mut rests = 0;
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    assert_ne!(
        sim.substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Real(h_at.0, h_at.1), h_layer)
            & VEHICLE_OCCUPATION_BIT,
        0,
        "2-node TrackFreshAccept must mark RawTrack handoff cell {h_at:?}"
    );
    assert_ne!(
        sim.substrate.raw_cell_occupation.ground_bits(11, 9) & VEHICLE_OCCUPATION_BIT,
        0,
        "2-node TrackFreshAccept must mark accepted head cell (11, 9)"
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];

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

    // Pre-gate TrackTail (count_mover: false) keeps residual untouched.
    seed_residual(&mut sim, 19);
    let plans = MovementBatch::pack(&[MovePlan::Pure {
        slot,
        update: PureMove::TrackTail {
            family: TrackFamily::Drive,
            slope: None,
            latch: None,
            clear_head: false,
            clear_residual: false,
            rest_speed_zero: false,
            defer_path: None,
            count_mover: false,
        },
    }]);
    let mut rests = 0;
    let mut stats = MovementTickStats::default();
    let _ = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
    assert_eq!(current_residual(&sim), 19);

    // Post-gate TrackTail, TrackDoorWait, TrackFreshDoTurn, and TrackBlockedCode2 clear residual.
    let post_gate_updates = [
        &PureMove::TrackTail {
            family: TrackFamily::Drive,
            slope: None,
            latch: None,
            clear_head: false,
            clear_residual: true,
            rest_speed_zero: false,
            defer_path: None,
            count_mover: true,
        },
        &PureMove::TrackDoorWait {
            family: TrackFamily::Drive,
            slope: None,
            latch: None,
            bridge_mismatch: false,
            clear_residual: true,
            rest_speed_zero: false,
            install_batched_path: false,
        },
        &PureMove::TrackFreshDoTurn {
            family: TrackFamily::Drive,
            slope: None,
            latch: None,
            bridge_mismatch: false,
            target_dir: 0x4000,
            rest_speed_zero: false,
            install_batched_path: false,
        },
        &PureMove::TrackBlockedCode2 {
            family: TrackFamily::Drive,
            slope: None,
            latch: None,
            bridge_mismatch: false,
            new_runtime: FootPathRuntime::default(),
            defer_path: None,
            rest_speed_zero: false,
            install_batched_path: None,
            clear_head_and_retire: true,
        },
    ];
    for update in post_gate_updates {
        seed_residual(&mut sim, 23);
        let plans = MovementBatch::pack(&[MovePlan::Pure {
            slot,
            update: update.clone(),
        }]);
        let _ = apply_pure_movement_batch(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            &mut stats,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.session.binary_frame(),
            &candidates,
            &plans,
        );
        assert_eq!(
            current_residual(&sim),
            0,
            "failed to clear residual for {update:?}"
        );
    }
}

#[test]
fn apply_pure_movement_batch_defers_conflicting_fresh_claims() {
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
    let base_tank = PureMove::TrackFreshAccept(Box::new(TrackFreshAcceptPlan {
        family: TrackFamily::Drive,
        slope: None,
        latch: None,
        bridge_mismatch: false,
        drive_straight: true,
        accepted_head: target_head,
        accepted_cell: (11, 10),
        claim_plane: ((11, 10), MovementLayer::Ground),
        handoff_plane: None,
        corner_cell: None,
        consumed: 1,
        final_target: NativeF64Bits::ONE,
        new_applied_bits: None,
        new_progress: TrackProgress::for_test(0, 0, false, 0),
        new_pos: sim.substrate.entities.get(t1).unwrap().position,
        new_facing: sim.substrate.entities.body_facing(t1).unwrap(),
        moved_steps: 0,
        unmark_start: None,
        unmark_handoff: None,
        crossing: None,
        install_batched_path: false,
    }));
    let candidates = [
        MoveCandidate {
            id: t1,
            slot: s1,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        },
        MoveCandidate {
            id: t2,
            slot: s2,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        },
        MoveCandidate {
            id: i1,
            slot: si1,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        },
        MoveCandidate {
            id: i2,
            slot: si2,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        },
    ];
    let plans = MovementBatch::pack(&[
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
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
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
        MoveCandidate {
            id: frozen_id,
            slot: s_frozen,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        },
        MoveCandidate {
            id: dying_id,
            slot: s_dying,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        },
    ];
    let dummy = crate::sim::world::effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
    );
    let view = move_view(&sim, &rules, &dummy);
    let plans = compute_movement_batch(&view, &candidates);
    assert!(matches!(*plans.ordered_for_test(0), MovePlan::NotAdmitted));
    assert!(matches!(*plans.ordered_for_test(1), MovePlan::NotAdmitted));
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];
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
            *plans.ordered_for_test(0),
            MovePlan::Pure {
                update: PureMove::TrackTail {
                    latch: Some(false),
                    ..
                },
                ..
            }
        ),
        "turn completion in empty cell must produce Pure TrackTail(latch=Some(false)), got {:?}",
        *plans.ordered_for_test(0)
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
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
    assert_eq!(admitted, vec![false]);
    assert_eq!(
        deferred,
        vec![0],
        "turn completion must defer if another occupant entered its cell before commit"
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];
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
            *plans.ordered_for_test(0),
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
        *plans.ordered_for_test(0)
    );
    let mut rests = 0;
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];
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
                update: PureMove::TrackFreshAccept(plan),
                ..
            } if plan.install_batched_path && plan.accepted_cell == (11, 10)
        ),
        "ready no-queue batched route must be consumed in parallel, got {:?}",
        *plans.ordered_for_test(0)
    );
    assert!(
        std::mem::size_of::<MovePlan>() <= 96,
        "MovePlan size regressed to {} bytes",
        std::mem::size_of::<MovePlan>()
    );
    let mut rests = 0;
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    assert_ne!(
        sim.substrate.raw_cell_occupation.ground_bits(11, 10) & VEHICLE_OCCUPATION_BIT,
        0,
        "pure batched-route TrackFreshAccept must mark (11, 10)"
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];
    let plans = MovementBatch::pack(&[MovePlan::Pure {
        slot,
        update: PureMove::TrackBlockedCode2 {
            family: TrackFamily::Drive,
            slope: None,
            latch: None,
            bridge_mismatch: false,
            new_runtime: FootPathRuntime::default(),
            defer_path: None,
            rest_speed_zero: false,
            install_batched_path: Some(BatchedPathInstall::Code2Route),
            clear_head_and_retire: false,
        },
    }]);
    let mut rests = 0;
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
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
    sim.fog = FogState::new(32, 32);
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];
    let plans = MovementBatch::pack(&[MovePlan::Pure {
        slot,
        update: PureMove::TrackActiveSameCell(Box::new(TrackActiveSameCellPlan {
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
        })),
    }]);
    let mut rests = 0;
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules.ares_form(),
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];
    let plans = MovementBatch::pack(&[MovePlan::Pure {
        slot,
        update: PureMove::TrackActiveSameCell(Box::new(TrackActiveSameCellPlan {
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
        })),
    }]);
    assert!(matches!(
        plans.pages()[0].actions.as_slice(),
        [Action::UnmarkLocal(0, 0)]
    ));
    let mut rests = 0;
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        false,
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
    assert_eq!(admitted, vec![true]);
    assert!(deferred.is_empty());
    assert_eq!(stats.movers_total, 1);
    assert_eq!(stats.moved_steps, 1);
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];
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
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        false,
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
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
    let candidates = [MoveCandidate {
        id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(0),
    }];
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
                update: PureMove::TrackFreshAccept(plan),
                ..
            } if plan.accepted_cell == (11, 10) && plan.consumed == 1 && plan.corner_cell.is_none()
        ),
        "second-stage code 2 should fall back to straight 1-cell TrackFreshAccept, got {:?}",
        *plans.ordered_for_test(0)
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
        let (entity, body_facing) = sim.substrate.entities.get_mut_with_body_facing(tank).unwrap();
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
        MoveCandidate {
            id: tank,
            slot: tank_slot,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        },
        MoveCandidate {
            id: inf,
            slot: inf_slot,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        },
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
        *plans.ordered_for_test(0)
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
        *plans.ordered_for_test(1)
    );
    let mut rests = 0;
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        false,
        sim.session.binary_frame(),
        &candidates,
        &plans,
    );
    assert_eq!(admitted, vec![true, true]);
    assert!(deferred.is_empty());
    assert_eq!(stats.movers_total, 2);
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
fn compacted_page_folds_rests_and_noops_with_exact_counters() {
    let mut sim = Simulation::new();
    let mut candidates = Vec::new();
    let mut plans = Vec::new();
    for id in 1_u64..=6 {
        let actor = GameEntity::test_default(id, "MTNK", "Americans", 10, 10);
        sim.substrate.entities.insert(actor);
        let slot = sim.substrate.entities.slot_of(id).unwrap();
        candidates.push(MoveCandidate {
            id,
            slot,
            entered_quiet: false,
            body_frame_before_process: None,
        });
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
    let batch = MovementBatch::pack(&plans);
    let page = &batch.pages()[0];
    assert_eq!(page.rests, 1);
    assert_eq!(page.movers_total, 1);
    assert_eq!(page.deferred_count, 1);
    assert_eq!(page.actions.len(), 2, "only NotAdmitted and Deferred emit actions");
    let mut rests = 0;
    let mut stats = MovementTickStats::default();
    let (admitted, deferred) = apply_pure_movement_batch(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        &sim.substrate.hidden_occupation,
        &mut sim.substrate.raw_cell_occupation,
        &mut sim.path_batch,
        &mut rests,
        &mut stats,
        None,
        None,
        None,
        false,
        0,
        &candidates,
        &batch,
    );
    assert_eq!(rests, 1);
    assert_eq!(stats.movers_total, 1);
    assert_eq!(admitted, vec![true, true, true, true, false, false]);
    assert_eq!(deferred, vec![5]);
}
