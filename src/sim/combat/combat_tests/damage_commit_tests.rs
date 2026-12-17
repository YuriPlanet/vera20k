//! Damage commit and its receivers: condition crossings, considered-aircraft
//! infantry, WAD/wall/wood routing, area dispatch, terrain receivers and the
//! combat death handoff to lifecycle.

use super::*;

#[test]
fn gsi_04_10_projectile_inert_suppresses_bridge_ore_and_collector_rng() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [Warheads]\n0=WH\n\
         [WH]\nWall=yes\nCellSpread=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
    ))
    .expect("inert projectile rules");
    let mut interner = test_interner();
    let warhead = interner.intern("WH");
    let weapon = interner.intern("MissingWeapon");
    let detonation = ProjectileDetonation {
        projectile_id: 1,
        source_id: 99,
        target: ProjectileTarget::Cell { rx: 8, ry: 5 },
        impact: ProjectileCoord::new(8 * 256 + 128, 5 * 256 + 128, 0),
        payload: payload_from_weapon(100, warhead, weapon, &rules, &mut interner),
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    let mut entities = EntityStore::new();
    let mut scenario_rng = SimRng::new(77);
    let before_rng = scenario_rng.state();

    let emit = emit_detonations(
        &[detonation],
        &mut entities,
        &rules,
        &mut interner,
        true,
        &mut scenario_rng,
        None,
    );

    assert!(emit.damage_events.is_empty());
    assert!(emit.effects.wall_mutations.is_empty());
    assert!(emit.effects.cell_target_detaches.is_empty());
    assert!(!emit.effects.bridge_state_changed);
    assert!(emit.effects.tiberium_reduction_requests.is_empty());
    assert_eq!(scenario_rng.state(), before_rng);
}

#[test]
fn lifecycle_authority_immediate_combat_death_reaches_uninit_without_precleanup() {
    let rules = test_rules();
    let mut sim = crate::sim::world::Simulation::new();
    let store = &mut sim.substrate.entities;

    let mut dead = make_entity(1, "MTNK", 5, 5, 0);
    dead.seldom.selection.set_selected_for_test(true);
    dead.navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(9, 9)));
    dead.seldom.radio_contacts.insert(2);
    insert_marked(store, dead);
    store
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(2)));

    let observer = make_entity(2, "MTNK", 6, 5, 300);
    insert_live(store, observer);
    store
        .attack_target_mut_for_test(2)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(1)));

    assert!(sim.register_live_object(1));
    let store = &mut sim.substrate.entities;
    let mut interner = test_interner();
    let result = run_combat_death_handoff(store, &rules, &mut interner, &[1], &[]);

    assert_eq!(result.immediate_uninit_ids, vec![1]);
    assert_eq!(result.despawned_ids, vec![1]);
    let (dead, dead_core) = store
        .get_with_core(1)
        .expect("world must still be able to UnInit the victim");
    let dead_status = dead_core.status();
    assert_eq!(dead_core.health().current(), 0);
    assert!(
        !dead_status.is_dying(),
        "immediate UnInit, not combat, owns the death gate"
    );
    assert!(
        dead.seldom.selection.is_selected(),
        "UnInit owns deselection"
    );
    assert!(
        store.attack_target_of(1).is_some(),
        "UnInit owns attack cleanup"
    );
    assert!(
        dead.navigation.nav_com().is_some(),
        "UnInit owns movement cleanup"
    );
    assert!(
        sim.substrate.logic.contains(1),
        "UnInit owns LogicVector removal"
    );
    assert!(dead_status.is_object_alive());
    assert!(!dead_status.in_limbo());
    assert!(dead_status.cell_marked());
    assert!(
        dead.seldom.radio_contacts.contains(2),
        "Techno Limbo owns BREAK"
    );
    assert!(
        !dead.seldom.kill_record.is_recorded(),
        "world lifecycle owns count release"
    );
    assert!(
        store.attack_target_of(2).is_some(),
        "combat must not bulk-clear other objects' targets"
    );
}

#[test]
fn lifecycle_authority_combat_leaves_transport_cargo_for_carrier_uninit() {
    let rules = test_rules();
    let mut store = EntityStore::new();

    let mut cargo = crate::sim::passenger::PassengerCargo::new(2, 1.0);
    cargo.board_forced_chain(&[(2, 1.0)]);
    let mut carrier = make_entity(1, "MTNK", 5, 5, 0);
    carrier.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(cargo));
    insert_live(&mut store, carrier);

    let mut passenger = make_infantry_entity(2, "E1", 5, 5, 125);
    passenger.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::inside_for_test(
        1, false,
    ));
    passenger.seldom.selection.set_selected_for_test(true);
    passenger
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(9, 9)));
    insert_live(&mut store, passenger);
    store
        .attack_target_mut_for_test(2)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(3)));
    insert_live(&mut store, make_entity(3, "MTNK", 6, 5, 300));

    let mut interner = test_interner();
    let result = run_combat_death_handoff(&mut store, &rules, &mut interner, &[1], &[]);

    assert_eq!(result.immediate_uninit_ids, vec![1]);
    let carrier = store.get(1).unwrap();
    assert_eq!(
        carrier.passenger_role().cargo().unwrap().passengers(),
        vec![2]
    );
    let (passenger, passenger_core) = store.get_with_core(2).unwrap();
    assert_eq!(passenger_core.health().current(), 125);
    assert!(!passenger_core.status().is_dying());
    assert_eq!(passenger.passenger_role().inside_transport_id(), Some(1));
    assert!(passenger.seldom.selection.is_selected());
    assert!(store.attack_target_of(2).is_some());
    assert!(passenger.navigation.nav_com().is_some());
}

// Phobos `ROF.RandomDelay` (`0x006FD0B5`) redraws the full-rearm jitter, so
// this stock golden only holds without the capability.
#[cfg(not(feature = "phobos"))]
#[test]
fn gsi_04_07_damage_wall_dies_in_the_tail_after_both_attackers_fire() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [OverlayTypes]\n0=TESTWALL\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=Gun\n\
         [Gun]\nDamage=1\nROF=50\nRange=8\nWarhead=WH\n\
         [WH]\nWallAbsoluteDestroyer=yes\nWall=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [TESTWALL]\nWall=yes\nArmor=concrete\nStrength=400\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("live-order wall rules");
    let registry = OverlayTypeRegistry::from_ini(&ini, None);
    let mut entities = EntityStore::new();
    insert_live(&mut entities, make_entity(10, "MTNK", 5, 5, 300));
    // Both tanks fire at the wall cell in the object pass. Their (Inviso)
    // bullets detonate in the same frame's Logic tail, where the first one
    // razes the wall and its detach restores the second tank's suspended
    // target (`0x0070D4A0`) for its next AI.
    let mut second = make_entity(20, "MTNK", 4, 5, 300);
    set_mission(
        second.hot.mission_mut_for_test(),
        MissionType::Attack,
        MissionId::from_known(MissionType::Guard),
    );
    second
        .seldom
        .suspended_attack_target
        .set_for_test(Some(TargetKind::Entity(10)));
    insert_live(&mut entities, second);
    let mut interner = test_interner();
    let _handles =
        crate::sim::type_handle_table::ResolvedRuleHandles::resolve(&rules, &mut interner);
    assert!(install_cell_attack_target_for_test(
        &mut entities,
        10,
        8,
        5,
        Some(&rules),
        &interner,
    ));
    assert!(install_cell_attack_target_for_test(
        &mut entities,
        20,
        8,
        5,
        Some(&rules),
        &interner,
    ));

    let mut overlays = OverlayGrid::new(16, 16);
    let mut terrain = crate::sim::tiberium::test_support::flat_terrain(16, 16);
    overlays.place_overlay(8, 5, 0, 0);
    let mut scenario_rng = SimRng::new(31);
    // Two attackers fire this tick, so the scenario stream advances by exactly
    // two `GetROF` reload jitters (`RandomRanged(0, 2)` @ `0x006FD0B0`) and
    // nothing else — in particular the WAD warhead still draws no Strength.
    let mut expected_rng = scenario_rng.clone();
    expected_rng.next_range_u32_inclusive(0, 2);
    expected_rng.next_range_u32_inclusive(0, 2);
    let before = expected_rng.state();
    align_attackers_to_targets(&mut entities);
    let result = tick_with_map(
        &mut entities,
        &rules,
        &mut interner,
        Some(&mut overlays),
        Some(&registry),
        Some(&mut terrain),
        &[10, 20],
        &mut scenario_rng,
    );

    assert_eq!(overlays.cell(8, 5).overlay_id, None);
    assert_eq!(
        scenario_rng.state(),
        before,
        "WAD consumes no Strength draw beyond the two reload jitters"
    );
    assert_eq!(
        result
            .consequences
            .fire_events()
            .iter()
            .map(|event| (event.attacker_id, event.target))
            .collect::<Vec<_>>(),
        vec![(10, TargetKind::Cell(8, 5)), (20, TargetKind::Cell(8, 5))],
        "both shots are Inviso bullets, so the wall stands until the tail"
    );
    assert_eq!(
        result
            .consequences
            .effects()
            .cell_target_detaches
            .iter()
            .map(|event| (event.listener_id, event.restored, event.cleared))
            .collect::<Vec<_>>(),
        vec![(20, true, false), (10, false, true)]
    );
}

#[test]
fn gsi_04_07_damage_repair_bullet_cellspread_zero_keeps_signed_area_record() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=REPAIRER\n1=TARGET\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [REPAIRER]\nStrength=100\nArmor=light\nPrimary=RepairBullet\n\
         [TARGET]\nStrength=180\nArmor=heavy\n\
         [RepairBullet]\nDamage=-50\nROF=80\nRange=1.8\nProjectile=Invisible\nSpeed=100\nWarhead=Mechanical\n\
         [Mechanical]\nVerses=0%,0%,0%,100%,100%,100%,0%,0%,0%,100%,100%\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("RepairBullet/Mechanical rules");
    let weapon = rules.weapon("RepairBullet").expect("RepairBullet");
    let warhead = rules.warhead("Mechanical").expect("Mechanical");
    assert_eq!(weapon.damage, -50);
    assert_eq!(warhead.cell_spread_f64, 0.0);

    let mut entities = EntityStore::new();
    let mut target = make_entity(10, "TARGET", 8, 5, 180);
    target.hot.health_mut_for_test().set_for_test(100);
    insert_live(&mut entities, target);
    let mut interner = test_interner();
    let warhead_ref = interner.intern("Mechanical");
    let weapon_ref = interner.intern("RepairBullet");
    let detonation = ProjectileDetonation {
        projectile_id: 1,
        source_id: 77,
        target: ProjectileTarget::Entity(10),
        impact: ProjectileCoord::new(8 * 256 + 128, 5 * 256 + 128, 0),
        payload: payload_from_weapon(
            weapon.damage,
            warhead_ref,
            weapon_ref,
            &rules,
            &mut interner,
        ),
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    let emitted = emit_detonations(
        &[detonation],
        &mut entities,
        &rules,
        &mut interner,
        false,
        &mut SimRng::new(9),
        None,
    );
    // Firer 77 is gone, so the bullet has no Owner and DamageArea takes no
    // source house (`0x00469A69..0x00469A75`).
    let mut expected = EntityDamageEvent::area(10, -50, 0, 77, None, warhead_ref);
    expected.near_center_ic_isolation_eligible = true;
    assert_eq!(
        emitted.damage_events,
        vec![combat_aoe::AreaDamageReceiver::Entity(expected)],
        "CellSpread=0 still enters the center receiver scan with raw signed damage"
    );

    // The detonation commits its receivers inline: one heal of 50.
    assert_eq!(entities.health(10).unwrap().current(), 150);
}

/// `Apply_area_damage`'s dispatch skips an `InvisibleInGame=` building
/// (BuildingType `+0x1701`, `0x00489A1B..0x00489A29`), such as the invisible
/// light posts, while a visible building in the same blast takes its record.
#[test]
fn gsi_04_07_area_dispatch_skips_an_invisible_in_game_building() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=LAMP\n1=SHED\n\
         [LAMP]\nStrength=6000\nArmor=wood\nInvisibleInGame=yes\n\
         [SHED]\nStrength=300\nArmor=wood\n\
         [Warheads]\n0=HE\n\
         [HE]\nCellSpread=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("invisible-building fixture parses");
    let mut entities = EntityStore::new();
    insert_live(
        &mut entities,
        make_structure_entity(1, "LAMP", 5, 5, 6000, 6000),
    );
    insert_live(
        &mut entities,
        make_structure_entity(2, "SHED", 6, 5, 300, 300),
    );
    let mut interner = test_interner();
    let warhead = interner.intern("HE");
    let house = Some(interner.intern("Test"));
    let receivers = [1, 2].map(|id| {
        combat_aoe::AreaDamageReceiver::Entity(EntityDamageEvent::area(
            id, 100, 0, 77, house, warhead,
        ))
    });
    let mut main_rng = SimRng::new(3);
    let mut scenario_rng = SimRng::new(4);
    let mut handled_deaths = Vec::new();
    let mut houses = crate::sim::houses::Houses::default();
    let mut fatal_lifecycle = None;
    let mut sound_sink = None;
    commit_area_damage_receivers(
        &receivers,
        &mut entities,
        &mut OccupancyGrid::new(),
        &rules,
        &mut interner,
        &mut houses,
        &HouseAllianceMap::new(),
        &mut main_rng,
        &mut scenario_rng,
        &mut handled_deaths,
        None,
        None,
        None,
        None,
        0,
        &mut fatal_lifecycle,
        &mut sound_sink,
    );
    assert_eq!(entities.health(1).unwrap().current(), 6000);
    assert_eq!(entities.health(2).unwrap().current(), 200);
}

#[test]
fn gsi_04_10_entity_fatal_hook_and_later_terrain_share_raw_occupation() {
    use crate::sim::combat::combat_aoe::AreaDamageReceiver;
    use crate::sim::terrain_object::{
        TerrainObjectLifecycle, TerrainObjectState, mark_terrain_raw_occupation,
    };

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nTreeStrength=10\n\
         [InfantryTypes]\n\
         [VehicleTypes]\n0=VICTIM\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [TerrainTypes]\n0=TREE01\n\
         [Warheads]\n0=WOODWH\n\
         [VICTIM]\nStrength=10\nArmor=wood\nSpeed=6\n\
         [TREE01]\nStrength=10\nArmor=wood\nImmune=no\n\
         [WOODWH]\nWood=yes\nCellSpread=1\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
    ))
    .expect("shared raw-occupation rules");
    let mut sim = crate::sim::world::Simulation::new();
    sim.resolve_type_handles(&rules);
    let entity_id = sim
        .spawn_object("VICTIM", "VictimHouse", 4, 5, 0, &rules)
        .expect("fatal vehicle spawns");
    let terrain_id = 701;
    let terrain_ref = sim.interner.intern("TREE01");
    sim.terrain_objects
        .objects_mut_for_test()
        .insert(terrain_id, {
            let mut terrain = TerrainObjectState::for_test(terrain_id, terrain_ref, 5, 5);
            terrain.set_health_for_test(10);
            terrain.set_max_health_for_test(10);
            terrain.set_occupation_bits_for_test(4);
            terrain
        });
    sim.terrain_objects
        .cell_index_mut_for_test()
        .insert((5, 5), terrain_id);
    mark_terrain_raw_occupation(&mut sim.substrate.raw_cell_occupation, (5, 5), 4);
    assert_ne!(sim.substrate.raw_cell_occupation.ground_bits(4, 5), 0);
    assert_ne!(sim.substrate.raw_cell_occupation.ground_bits(5, 5), 0);

    let warhead_ref = sim.interner.intern("WOODWH");
    let receivers = [
        AreaDamageReceiver::Entity(EntityDamageEvent::area(
            entity_id,
            10,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead_ref,
        )),
        AreaDamageReceiver::Terrain(TerrainDamageEvent {
            damage_writeback: None,
            stable_id: terrain_id,
            rx: 5,
            ry: 5,
            damage: 10,
            distance_leptons: 0,
            warhead_ref,
            near_center_ic_isolation_eligible: false,
        }),
    ];
    sim.commit_noncombat_aoe_receivers(
        &rules,
        None,
        &receivers,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(4, 5),
        0,
        "World UnInit clears the Techno bit through the lent authoritative raw grid"
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(5, 5),
        0,
        "the later Terrain finalize observes and mutates that same grid"
    );
    assert_eq!(
        sim.terrain_objects.objects()[&terrain_id].lifecycle(),
        TerrainObjectLifecycle::Destroyed
    );
}
