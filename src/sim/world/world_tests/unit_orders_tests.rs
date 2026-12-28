//! Unit order tests: selection admission and select events, Drive and Ship state
//! preserved across move and stop orders, move-event ownership, refused move
//! orders and Construction Yard undeploy into an MCV.

use super::*;
use crate::sim::trigger_runtime::attach_object_trigger_tag;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::world_commands::try_select_object;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::world_spawn::spawn_object_limbo_at_height;

/// One ordinary type plus one carrying `Selectable=no` — the flag stock puts on
/// the scripted aircraft (`PDPLANE`, `SPYP`, `BPLN`), walls, and civilian props.
/// The gate is type-driven, so a ground type exercises it without dragging the
/// aircraft spawn path into the fixture.
fn selection_gate_test_rules() -> RuleSet {
    let ini: IniFile = IniFile::from_str(
        "[InfantryTypes]\n\n\
         [VehicleTypes]\n0=MTNK\n1=NOSEL\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\n\
         [NOSEL]\nStrength=150\nArmor=light\nSpeed=6\nSelectable=no\n",
    );
    RuleSet::from_ini(&ini).expect("selection gate rules should parse")
}

/// Declare one human house and one AI house, the ordinary skirmish shape.
fn declare_selection_gate_houses(sim: &mut Simulation) {
    for (name, is_human) in [("Americans", true), ("Soviet", false)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                id, 0, None, is_human, 0, 10,
            ));
    }
}

#[test]
fn item83_final_select_allows_caller_admitted_nonlocal_entity() {
    let mut sim: Simulation = Simulation::new();
    let rules = selection_gate_test_rules();
    let mine = sim
        .spawn_object("MTNK", "Americans", 20, 22, 0, &rules)
        .expect("spawn own MTNK");
    let theirs = sim
        .spawn_object("MTNK", "Soviet", 24, 22, 0, &rules)
        .expect("spawn AI MTNK");
    declare_selection_gate_houses(&mut sim);

    // The snapshot a band-box swept across a fight would produce.
    let select = cmd_envelope(
        &sim,
        "Americans",
        1,
        Command::Select {
            entity_ids: vec![mine, theirs],
            additive: false,
        },
    );
    let _ = sim.advance_tick(&[select], Some(&rules), None, None, 33);

    assert!(sim.substrate.entities.is_selected(mine));
    assert!(sim.substrate.entities.is_selected(theirs));
}

#[test]
fn test_select_command_rejects_limbo_object() {
    let mut sim: Simulation = Simulation::new();
    let rules = selection_gate_test_rules();
    // Never revealed onto the map — the state a paradrop passenger sits in while
    // it rides inside the plane.
    let cargo = spawn_object_limbo_at_height(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.houses,
        &mut sim.planning,
        "MTNK",
        "Americans",
        20,
        22,
        0,
        0,
        &rules,
    )
    .expect("spawn limbo MTNK");

    let select = cmd_envelope(
        &sim,
        "Americans",
        1,
        Command::Select {
            entity_ids: vec![cargo],
            additive: false,
        },
    );
    let _ = sim.advance_tick(&[select], Some(&rules), None, None, 33);

    assert!(
        !sim.substrate.entities.is_selected(cargo),
        "an in-limbo object has no map presence to select"
    );
}

#[test]
fn item83_fresh_selection_rejects_warp_out_but_keeps_preexisting_selection() {
    let mut sim = Simulation::new();
    let rules = selection_gate_test_rules();
    let tank = sim
        .spawn_object("MTNK", "Americans", 20, 22, 0, &rules)
        .expect("spawn MTNK");
    let wingman = sim
        .spawn_object("MTNK", "Americans", 21, 22, 0, &rules)
        .expect("spawn second MTNK");
    assert!(try_select_object(
        &mut sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.lifecycle_outputs,
        &sim.houses,
        tank,
        UninitContext::new(&rules)
    ));
    sim.apply_call_follow_ups_for_test(&rules);
    // BeingWarpedOut (`+0x270`): a Temporal chain's head.
    let (tank_entity, tank_status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(tank)
        .unwrap();
    tank_entity.set_temporal_for_test(
        tank_status,
        crate::sim::temporal::TemporalState::warped_by_for_test(wingman),
    );

    assert!(
        sim.substrate.entities.hot_of(tank).unwrap().is_selected(),
        "entering warp-out does not retroactively remove an existing selection"
    );
    assert!(sim.apply_command(
        "Americans",
        &Command::Select {
            entity_ids: vec![tank, wingman],
            additive: true,
        },
        Some(&rules),
    ));
    assert!(sim.substrate.entities.hot_of(tank).unwrap().is_selected());
    assert!(
        sim.substrate
            .entities
            .hot_of(wingman)
            .unwrap()
            .is_selected()
    );

    assert!(sim.apply_command(
        "Americans",
        &Command::Select {
            entity_ids: vec![wingman],
            additive: false,
        },
        Some(&rules),
    ));
    assert!(
        !sim.substrate.entities.hot_of(tank).unwrap().is_selected(),
        "an ordinary replacement still deselects an omitted warp-out member"
    );
    assert!(!try_select_object(
        &mut sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.lifecycle_outputs,
        &sim.houses,
        tank,
        UninitContext::new(&rules)
    ));
    sim.apply_call_follow_ups_for_test(&rules);
}

#[test]
fn event33_select_command_raises_tags_once_in_payload_order_after_admission() {
    let mut sim = Simulation::new();
    let rules = selection_gate_test_rules();
    let first = sim
        .spawn_object("MTNK", "Americans", 20, 22, 0, &rules)
        .unwrap();
    let second = sim
        .spawn_object("MTNK", "Americans", 21, 22, 0, &rules)
        .unwrap();
    let refused = sim
        .spawn_object("NOSEL", "Americans", 22, 22, 0, &rules)
        .unwrap();
    // Both admitted objects have already passed the graphical input discovery
    // gate. The command below is the same ordered payload kept in a replay.
    for id in [first, second] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(true);
    }
    let map = crate::map::map_file::MapFile::from_bytes(
        b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
          [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
          [Basic]\nNewINIFormat=4\n\
          [Triggers]\nFIRST=<none>,<none>,First selected,0,1,1,1,0\n\
          SECOND=<none>,<none>,Second selected,0,1,1,1,0\n\
          [Tags]\nONE=2,First selection,FIRST\nTWO=2,Second selection,SECOND\n\
          [Events]\nFIRST=1,33,0,0\nSECOND=1,33,0,0\n\
          [Actions]\nFIRST=1,11,4,MISSION:First,0,0,0,0,A\n\
          SECOND=1,11,4,MISSION:Second,0,0,0,0,A\n",
    )
    .unwrap();
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        None,
        None,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &rules,
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        first,
        Some("ONE"),
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        second,
        Some("TWO"),
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        refused,
        Some("ONE"),
    );
    let _ = sim.trigger_effects.take_for_test();
    let command = Command::Select {
        entity_ids: vec![second, refused, second, first],
        additive: false,
    };
    assert!(sim.apply_command("Americans", &command, Some(&rules)));
    assert_eq!(
        sim.trigger_effects.take_for_test(),
        vec![
            crate::sim::trigger_runtime::TriggerEffect::LocalizedMessage {
                csf_label: "MISSION:Second".to_string(),
            },
            crate::sim::trigger_runtime::TriggerEffect::LocalizedMessage {
                csf_label: "MISSION:First".to_string(),
            },
        ],
        "native6FBFCE refuses the event after failed ObjectSelect; duplicates do not select twice",
    );
    assert!(
        !sim.substrate
            .entities
            .hot_of(refused)
            .unwrap()
            .is_selected()
    );
    assert!(sim.apply_command("Americans", &command, Some(&rules)));
    assert!(
        sim.trigger_effects.take_for_test().is_empty(),
        "retained members do not run Select again"
    );
    assert!(sim.apply_command(
        "Americans",
        &Command::Select {
            entity_ids: Vec::new(),
            additive: false
        },
        Some(&rules),
    ));
    assert!(sim.apply_command("Americans", &command, Some(&rules)));
    assert_eq!(
        sim.trigger_effects.take_for_test().len(),
        2,
        "a fresh selection raises the repeat2 Tags again"
    );
}

#[test]
fn gsi_13_06_stop_preserves_committed_ship_segment_and_speed_state() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=DLPH\n[DLPH]\nSpeed=6\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    sim.spawn_from_map(
        &[MapEntity {
            cell_x: 4,
            cell_y: 4,
            ..make_test_entity("DLPH", EntityCategory::Unit)
        }],
        Some(&rules),
    );
    {
        let (entity, body_facing) = sim.substrate.entities.get_mut_with_body_facing(1).unwrap();
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .install_ship_state_for_test(Some(ShipLocomotionRuntime::default()))
        );
        body_facing.snap(0x4000, 0);
    }

    install_rectangular_test_map(&mut sim, 16, 16);
    sim.map.resolved_terrain = Some(water_terrain(16, 16));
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
    let grid = (*path_grid_snapshot(&sim.map.path_grid).unwrap()).clone();
    assert!(sim.set_unit_destination(
        1,
        crate::sim::components::NavTargetRef::cell(8, 4),
        &rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
        .expect("Ship Process must commit the first segment before Stop");
    let (committed_head, committed_track) = {
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        let ship = entity.locomotor.as_mut().unwrap();
        assert!(
            ship.track_progress(crate::sim::movement::track_process::TrackFamily::Ship)
                .unwrap()
                .turn_index()
                >= 0
        );
        assert!(ship.store_track_target_fraction(
            crate::sim::movement::track_process::TrackFamily::Ship,
            SIM_ONE
        ));
        entity.foot_speed.set_speed_fraction(SIM_HALF);
        (
            ship.track_head(crate::sim::movement::track_process::TrackFamily::Ship)
                .expect("Ship curve has a committed head"),
            ship.track_progress(crate::sim::movement::track_process::TrackFamily::Ship)
                .unwrap(),
        )
    };
    let committed_cell = (
        u16::try_from(committed_head.x.div_euclid(256)).unwrap(),
        u16::try_from(committed_head.y.div_euclid(256)).unwrap(),
    );

    assert!(sim.apply_command("Americans", &Command::Stop { entity_id: 1 }, Some(&rules)));

    let blocks_landing = sim.substrate.entities.flight_attitude(1).blocks_landing();
    let stopped = sim.substrate.entities.get(1).unwrap();
    assert!(
        crate::sim::movement::motion_query::is_moving(&stopped, blocks_landing) == Some(true),
        "committed Ship segment survives Stop"
    );
    // Stop retires every Foot+5E0 word beyond the committed head; the head
    // itself is pinned below.
    assert!(
        stopped
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty()
    );
    assert_eq!(
        crate::sim::movement::movement_goal_cell(stopped, blocks_landing),
        Some(committed_cell)
    );
    let ship = stopped
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_ship_runtime())
        .and_then(|r| r.retained())
        .expect("Ship runtime");
    assert_eq!(
        ship.track(),
        committed_track,
        "Stop preserves the active track"
    );
    assert_eq!(ship.destination(), None);
    assert_eq!(ship.head_to(), Some(committed_head));
    assert_eq!(ship.target_speed_fraction(), SimFixed::lit("0.3"));
    assert_eq!(stopped.foot_speed.applied_fraction(), SIM_HALF);
}

#[test]
fn move_event_issuer_does_not_replace_actor_owner() {
    let rules = driving_combat_test_rules();
    let mut sim: Simulation = Simulation::new();
    sim.spawn_from_map(
        &[MapEntity {
            owner: "Americans".to_string(),
            type_id: "MTNK".to_string(),
            health: 256,
            cell_x: 2,
            cell_y: 2,
            facing: 64,
            category: EntityCategory::Unit,
            sub_cell: 0,
            veterancy: Some(0),
            high: false,
            mission: None,
            recruitable_a: true,
            recruitable_b: true,
            group: -1,
            follows: None,
            structure_columns: Default::default(),
            structure_ai_sellable: false,
            structure_ai_repairable: false,
            structure_online: true,
            trigger_tag: None,
        }],
        Some(&rules),
    );
    let grid = PathGrid::new(32, 32);
    sim.interner.intern("Russians"); // Ensure "Russians" is in sim's interner for cmd_envelope lookup.
    let cmd = cmd_envelope(
        &sim,
        "Russians",
        1,
        Command::Move {
            entity_id: 1,
            target_rx: 8,
            target_ry: 2,
        },
    );

    let _ = sim.advance_tick(&[cmd], Some(&rules), Some(&grid), None, 33);
    assert!(
        sim.substrate
            .entities
            .get(1)
            .is_some_and(|e| e.navigation.nav_com()
                == Some(crate::sim::components::NavTargetRef::cell(8, 2))),
        "Event4C71CA resolves the actor independently of the issuer"
    );
    assert_eq!(
        sim.interner
            .resolve(sim.substrate.entities.get(1).unwrap().owner()),
        "Americans"
    );
}

fn legionnaire_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=CLEG\n\n[VehicleTypes]\n\n[AircraftTypes]\n\n[BuildingTypes]\n\n\
         [CLEG]\nStrength=125\nSpeed=4\nTeleporter=yes\nSpeedType=Foot\nMovementZone=Infantry\n\
         Locomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .expect("legionnaire rules")
}

/// A Chrono Legionnaire's move order runs the Infantry setter
/// (`0x0051AA40`), whose Foot tail writes NavCom and calls
/// `TeleportLocomotionClass::Move_To @ 0x00718100`. Move_To refuses a
/// timer-locked owner (Foot+0x6A0, `vt+0x380`) or one still warping in
/// (`vt+0x1D8`) with a raw NavCom clear (`0x0071820F`); the warp's arrival
/// assigns the NULL destination (`0x0071973C`). The order entry this replaced
/// armed a new warp anyway.
#[test]
fn a_paralyzed_or_warping_in_teleport_infantryman_refuses_a_move_order() {
    let rules = legionnaire_rules();
    let grid = PathGrid::new(32, 32);
    let tick = |sim: &mut Simulation, commands: &[Command]| {
        let envelopes: Vec<_> = commands
            .iter()
            .map(|command| cmd_envelope(sim, "Americans", 1, command.clone()))
            .collect();
        let _ = sim.advance_tick(&envelopes, Some(&rules), Some(&grid), None, 33);
    };
    let order = |id: u64, rx: u16| move_command(id, (rx, 2));
    let spawn = |sim: &mut Simulation| {
        // Infantry718B70/51BF90 require allocated cells, a passable Foot row
        // and a usable playfield; the command fixture supplies clear ground.
        install_rectangular_test_map(sim, 32, 32);
        install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
            gsi_04_10_clear_terrain(32, 32),
        );
        sim.spawn_object("CLEG", "Americans", 2, 2, 64, &rules)
            .expect("spawn legionnaire")
    };
    let cell = |rx: u16| Some(crate::sim::components::NavTargetRef::cell(rx, 2));

    // The order runs in the frame's event tail; Process warps next frame.
    let mut sim: Simulation = Simulation::new();
    let id = spawn(&mut sim);
    tick(&mut sim, &[order(id, 8)]);
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(entity.navigation.nav_com(), cell(8));
    assert!(entity.teleport_state().is_some());
    tick(&mut sim, &[]);
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!((entity.position.rx(), entity.position.ry()), (8, 2));
    assert!(entity.is_warping_in());
    assert_eq!(entity.navigation.nav_com(), None);

    // Ordered again while warping in: NavCom is written, then cleared.
    tick(&mut sim, &[order(id, 12)]);
    tick(&mut sim, &[]);
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!((entity.position.rx(), entity.position.ry()), (8, 2));
    assert_eq!(entity.navigation.nav_com(), None);
    assert!(entity.is_warping_in());

    // Stop reaches Teleport Stop_Moving (`0x00718230`), which keeps the
    // owner's warp-in.
    tick(&mut sim, &[Command::Stop { entity_id: id }]);
    assert!(sim.substrate.entities.get(id).unwrap().is_warping_in());

    // A paralyzed one never warps.
    let mut sim: Simulation = Simulation::new();
    let id = spawn(&mut sim);
    let frame = sim.session.binary_frame() as i32;
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .parasite_mut()
        .set_paralysis_for_test(crate::sim::timer::CdTimer::started(frame, 100));
    tick(&mut sim, &[order(id, 8)]);
    tick(&mut sim, &[]);
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!((entity.position.rx(), entity.position.ry()), (2, 2));
    assert!(entity.teleport_state().is_none());
    assert_eq!(entity.navigation.nav_com(), None);
}

/// Hovering or clicking a player's own MCV near an unallocated map corner, or a
/// loaded hover or ground transport standing on an unallocated corner, runs
/// `unit_self_deploy_site_refused`; its placement, land, and flight-height
/// queries must stay isolated so local cursor checks never stamp the
/// simulation's fallback cell or diverge `state_hash()` between peers.
#[test]
fn unit_self_deploy_site_refused_leaves_shared_cell_dummy_untouched() {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=E1\n\
         [VehicleTypes]\n0=AMCV\n1=LCRF\n2=HTK\n\
         [BuildingTypes]\n0=GACNST\n\
         [E1]\nStrength=100\nSpeed=4\n\
         [AMCV]\nStrength=1000\nSpeed=4\nDeploysInto=GACNST\n\
         [LCRF]\nStrength=300\nSpeed=6\nSpeedType=Hover\nPassengers=5\n\
         [HTK]\nStrength=300\nSpeed=6\nSpeedType=Track\nPassengers=5\n\
         [GACNST]\nStrength=1000\n\
         [Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\nHover=100%\nFloat=0%\n",
    );
    let art = IniFile::from_str("[GACNST]\nFoundation=4x4\n");
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5E1F);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let mcv = sim
        .spawn_object("AMCV", "Americans", 3, 3, 0, &rules)
        .unwrap();
    let hover_transport = sim
        .spawn_object("LCRF", "Americans", 1, 1, 0, &rules)
        .unwrap();
    let tracked_transport = sim
        .spawn_object("HTK", "Americans", 1, 2, 0, &rules)
        .unwrap();
    let gi = sim
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let gi2 = sim
        .spawn_object("E1", "Americans", 11, 10, 0, &rules)
        .unwrap();
    let mut hover_cargo = crate::sim::passenger::PassengerCargo::new(5, 0.0);
    hover_cargo.board_forced_chain(&[(gi, 1.0)]);
    sim.entities_mut_for_test()
        .get_mut(hover_transport)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(hover_cargo));
    let mut tracked_cargo = crate::sim::passenger::PassengerCargo::new(5, 0.0);
    tracked_cargo.board_forced_chain(&[(gi2, 1.0)]);
    let tracked_entity = sim.entities_mut_for_test().get_mut(tracked_transport).unwrap();
    tracked_entity.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(
        tracked_cargo,
    ));
    // Ensure the non-Hover transport exercises the flight-height query path.
    tracked_entity.position.set_exact_z_leptons_for_test(Some(0));
    let side = 32u16;
    let allocated: Vec<_> = (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .filter(|&(x, y)| x >= 4 || y >= 4)
        .collect();
    sim.resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .test_set_native_allocated_cells(&allocated);
    // Retain the fallback cell on an entity so `state_hash()` observes its coord.
    sim.entity_mut_for_test(gi)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(2, 0)));
    sim.effective_shared_cell_dummy().stamp_coord(2, 0);

    let dummy_before = sim.effective_shared_cell_dummy().snapshot();
    let hash_before = sim.state_hash();

    let _ = sim.unit_self_deploy_site_refused(mcv, &rules, None);
    let _ = sim.unit_self_deploy_site_refused(hover_transport, &rules, None);
    assert!(
        !sim.unit_self_deploy_site_refused(tracked_transport, &rules, None),
        "clear-ground Track transport must reach and pass the isolated flight-height check"
    );

    assert_eq!(sim.effective_shared_cell_dummy().snapshot(), dummy_before);
    assert_eq!(sim.state_hash(), hash_before);
}

/// Client-side cell lookups used by UI modules (`Simulation::trigger_cell_coord`)
/// and presentation-only laser tracking (`combat::laser::laser_tracking_update`)
/// must leave the simulation's canonical fallback cell and `state_hash()`
/// untouched when querying an unallocated map corner.
#[test]
fn client_trigger_cell_coord_and_laser_tracking_leave_shared_cell_dummy_untouched() {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=E1\n\
         [E1]\nStrength=100\nSpeed=4\n\
         [Clear]\nBuildable=yes\nFoot=100%\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x1A5E);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let gi = sim.spawn_object("E1", "Americans", 10, 10, 0, &rules).unwrap();
    let side = 32u16;
    let allocated: Vec<_> = (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .filter(|&(x, y)| x >= 4 || y >= 4)
        .collect();
    sim.resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .test_set_native_allocated_cells(&allocated);
    sim.entity_mut_for_test(gi)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(2, 0)));
    sim.effective_shared_cell_dummy().stamp_coord(2, 0);

    let dummy_before = sim.effective_shared_cell_dummy().snapshot();
    let hash_before = sim.state_hash();

    assert!(sim.trigger_cell_coord((1, 1)).is_some());
    let follow = crate::sim::combat::laser::LaserFollow {
        shooter: None,
        target: Some(crate::sim::projectile::ProjectileTarget::Cell { rx: 1, ry: 1 }),
        weapon_index: 0,
        local_flh: crate::rules::flh::Flh {
            forward: 0,
            lateral: 0,
            height: 0,
        },
        frozen_burst_index: 0,
        saved_offset: crate::sim::projectile::ProjectileCoord::new(0, 0, 0),
        stop_on_firer_convert: false,
        original_type: None,
    };
    assert!(
        crate::sim::combat::laser::laser_tracking_update(
            sim.entities(),
            sim.interner(),
            sim.terrain_objects(),
            sim.resolved_terrain(),
            &sim.effective_shared_cell_dummy(),
            sim.session().binary_frame(),
            &rules,
            &follow,
        )
        .to
        .is_some()
    );

    assert_eq!(sim.effective_shared_cell_dummy().snapshot(), dummy_before);
    assert_eq!(sim.state_hash(), hash_before);
}

/// While the client-thread canonical write guard is armed on the process dummy,
/// `SimRuntime::advance_frame`, offline skirmish cheats (including when invoked
/// inside an outer `detach()` scope such as mobile HUD input), and trainer unit
/// spawns attach cleanly and perform real canonical dummy writes, while
/// unattached off-map lookups outside those scopes fail in debug builds and
/// never mutate the live dummy or `state_hash()`.
#[test]
fn sim_runtime_advance_frame_and_cheats_attach_under_client_canonical_guard() {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=E1\n\
         [E1]\nStrength=100\nSpeed=4\nSight=5\n\
         [Clear]\nBuildable=yes\nFoot=100%\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0xC4A7, 40);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.set_debug_session_context(crate::sim::cheats::DebugSessionContext::Offline);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let americans = sim.interner().get("Americans").unwrap();
    sim.session.install_current_house(Some(americans));
    // Match the arena's 20 by 20 map. Start the guard inside its
    // diamond so he survives to execute the order to a missing cell.
    let allocated: Vec<_> = crate::map::authored_overlay::NativeOverlayMapShape::new(20, 20)
        .recalc_cells()
        .into_iter()
        .map(|(x, y)| (x as u16, y as u16))
        .collect();
    sim.resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .test_set_native_allocated_cells(&allocated);
    let gi = sim
        .spawn_object("E1", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let move_cmd = cmd_envelope(
        &sim,
        "Americans",
        1,
        Command::Move {
            entity_id: gi,
            target_rx: 2,
            target_ry: 0,
        },
    );
    sim.effective_shared_cell_dummy().stamp_coord(99, 99);

    let mut runtime = crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources: std::sync::Arc::new(crate::sim::runtime::SimResources::new(rules)),
    };
    let dummy = runtime.simulation.effective_shared_cell_dummy();
    let _guard = dummy.guard_canonical_writes();

    let hash_before = runtime.simulation.state_hash();
    let unguarded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let terrain = runtime.simulation.resolved_terrain().unwrap();
        let _ = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain).lookup((1, 1));
    }));
    #[cfg(debug_assertions)]
    assert!(unguarded.is_err());
    assert_eq!(dummy.snapshot().coord, (99, 99));
    assert_eq!(runtime.simulation.state_hash(), hash_before);

    // Inline simulation ticks attach cleanly, update the live dummy via real
    // off-map lookups, and re-arm the guard on return.
    runtime
        .advance_frame(
            &[move_cmd],
            67,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("advance_frame must attach canonical writes");
    assert!(dummy.canonical_writes_guarded_on_this_thread());
    assert!(runtime.simulation.entities().get(gi).is_some());
    assert_ne!(
        dummy.snapshot().coord,
        (99, 99),
        "advance_frame must actually exercise a canonical fallback-cell stamp"
    );

    // Offline skirmish cheats attach cleanly and suspend any enclosing UI
    // `detach()` scope so canonical stamps land on the live dummy rather than
    // being swallowed by thread-local scratch.
    {
        let _attach = dummy.attach_canonical();
        dummy.stamp_coord(88, 88);
    }
    let resources = std::sync::Arc::clone(&runtime.resources);
    {
        let _outer_ui_detach = dummy.detach();
        dummy.stamp_coord(77, 77);
        assert!(
            runtime
                .simulation
                .apply_skirmish_cheat(
                    &crate::sim::skirmish_cheats::SkirmishCheat::SpawnAt {
                        type_id: "E1".to_string(),
                        count: 1,
                        cell: (11, 11),
                    },
                    &resources.rules,
                )
                .is_ok()
        );
        // Outer detached scope resumes with its private scratch intact.
        assert!(dummy.detached_on_this_thread());
        assert_eq!(dummy.snapshot().coord, (77, 77));
    }
    assert!(dummy.canonical_writes_guarded_on_this_thread());
    assert_ne!(
        dummy.snapshot().coord,
        (88, 88),
        "apply_skirmish_cheat must stamp the live canonical dummy even under an outer detach()"
    );

    // Trainer unit spawns attach cleanly and perform canonical off-map sight
    // lookups under the armed client guard.
    {
        let _attach = dummy.attach_canonical();
        dummy.stamp_coord(66, 66);
    }
    assert!(
        runtime
            .simulation
            .trainer_spawn_units("E1", 1, Some((11, 11)), None, &resources.rules)
            .is_ok()
    );
    assert!(dummy.canonical_writes_guarded_on_this_thread());
    assert_ne!(
        dummy.snapshot().coord,
        (66, 66),
        "trainer_spawn_units must actually exercise a canonical fallback-cell stamp"
    );
}
