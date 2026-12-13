//! Raw cell occupation tests: the ground, deck and air occupation bits that
//! units, infantry, buildings and Fly aircraft mark and clear across reveal,
//! limbo, takeoff and landing.

use super::*;

#[test]
fn gsi_04_12_common_raw_occupation_high_nonstructural_unit_keeps_native_stale_ground_bit() {
    let mut sim = Simulation::new();
    install_common_raw_terrain(&mut sim, 8, 8, 2, None);
    insert_entity(&mut sim, 1, EntityCategory::Unit);

    let _ = sim.try_reveal_entity(1, common_raw_request(3, 4, 6, 128, 128));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0x20);
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(3, 4), 0);

    let _ = sim.object_conceal(1);

    // Ares 3.0 UnitClass_UnmarkOccupationBits 1004C3E0 (hook 0x00744216)
    // also clears the ground plane UnitClass_MarkOccupationBits recorded
    // (`Simulation::track_raw_mark_at`). Reveal and Conceal ran on the empty
    // rules.
    let ares = crate::rules::ruleset::RuleSet::empty_for_test().ares_form();
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(3, 4),
        if ares { 0 } else { 0x20 },
        "height-only clear targets deck even though nonstructural mark used ground"
    );
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(3, 4), 0);
}

#[test]
fn gsi_04_12_common_raw_occupation_building_foundation_is_ground_only() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Structure);
    {
        let (building, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(1)
            .expect("building");
        building
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        status.set_on_bridge_for_test(true);
    }

    let _ = sim.try_reveal_entity(1, common_raw_request(3, 4, 9, 128, 128));

    for (rx, ry) in [(3, 4), (3, 5), (4, 4), (4, 5)] {
        assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(rx, ry), 0x80);
        assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(rx, ry), 0);
        assert_eq!(
            sim.substrate
                .occupancy
                .count_on_layer(rx, ry, MovementLayer::Bridge),
            1
        );
    }

    let _ = sim.object_conceal(1);
    for (rx, ry) in [(3, 4), (3, 5), (4, 4), (4, 5)] {
        assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(rx, ry), 0);
        assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(rx, ry), 0);
    }
}

/// Mark asks the object's layer (vt+0x78, `0x004D37A6`), which a Drive
/// locomotor answers as Ground whatever VERA's path layer says.
#[test]
fn gsi_04_12_common_raw_occupation_follows_the_layer_query_not_the_path_layer() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 2, EntityCategory::Unit);
    let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Drive);
    locomotor.set_layer_for_test(MovementLayer::Air);
    sim.substrate.entities.get_mut(2).unwrap().locomotor = Some(locomotor);
    let _ = sim.try_reveal_entity(2, common_raw_request(5, 6, 0, 128, 128));
    assert!(sim.substrate.occupancy.contains_entity(5, 6, 2));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(5, 6), 0x20);
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(5, 6), 0);
}

#[test]
fn gsi_04_12_object_raw_occupation_production_fly_tick_unmarks_takeoff_and_marks_landing() {
    let mut sim = Simulation::new();
    install_common_raw_terrain(&mut sim, 8, 8, 0, None);
    install_fly_aircraft(&mut sim, 1, SimFixed::from_num(0));
    let _ = sim.try_reveal_entity(1, common_raw_request(3, 4, 0, 128, 128));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0x40);

    {
        let locomotor = sim
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();

        locomotor.set_fly_target_height(600);
    }
    sim.tick_air_movement_with_cell_lists_one(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    let (aircraft, status) = sim.substrate.entities.get_with_status(1).unwrap();
    assert!(
        crate::sim::movement::air_movement::current_fly_height(
            aircraft,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref()
        ) > 0
    );
    assert!(
        status.cell_marked(),
        "the post-process Mark transaction completed"
    );
    assert!(!sim.substrate.occupancy.contains_entity(3, 4, 1));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);

    {
        let locomotor = sim
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        locomotor.begin_fly_landing();
        locomotor.set_fly_target_height(0);
    }
    // Supply the matching physical state for this independent landing visit.
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(1));
    sim.tick_air_movement_with_cell_lists_one(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    let (aircraft, status) = sim.substrate.entities.get_with_status(1).unwrap();
    assert_eq!(
        crate::sim::movement::air_movement::current_fly_height(
            aircraft,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref()
        ),
        0
    );
    assert!(status.cell_marked());
    assert_eq!(
        sim.substrate
            .occupancy
            .count_on_layer(3, 4, MovementLayer::Ground),
        1
    );
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0x40);
}

#[test]
fn gsi_05_05_fly_takeoff_commits_absolute_z_after_remove_process() {
    let mut sim = Simulation::new();
    install_common_raw_terrain(&mut sim, 8, 8, 2, None);
    install_fly_aircraft(&mut sim, 1, SimFixed::from_num(0));
    let _ = sim.try_reveal_entity(1, common_raw_request(3, 4, 2, 128, 128));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0x40);

    {
        let locomotor = sim
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();

        locomotor.set_fly_target_height(600);
    }
    sim.tick_air_movement_with_cell_lists_one(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    let (aircraft, status) = sim.substrate.entities.get_with_status(1).unwrap();
    let altitude = crate::sim::movement::air_movement::current_fly_height(
        aircraft,
        status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    assert!(altitude > 0);
    assert_eq!(aircraft.position.exact_z_leptons(), Some(208 + altitude));
    assert!(!sim.substrate.occupancy.contains_entity(3, 4, 1));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(3, 4), 0);
}

#[test]
fn gsi_05_05_object_raw_occupation_uses_exact_sloped_ground_z_for_put_and_remove() {
    let mut sim = Simulation::new();
    install_common_raw_terrain(&mut sim, 8, 8, 1, Some((3, 4)));
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(3, 4)
        .unwrap()
        .slope_type = 1;
    install_fly_aircraft(&mut sim, 1, SimFixed::from_num(0));
    sim.substrate
        .entities
        .status_mut_for_test(1)
        .unwrap()
        .set_on_bridge_for_test(true);
    let _ = sim.try_reveal_entity(1, common_raw_request(3, 4, 0, 64, 192));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0x40);
    sim.remove_entity_occupancy(1);
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);

    // Level 1 plus slope 1 at local X=64 produces exact ground Z 130.
    // Keep coarse Z deliberately above the deck so only exact Object Z can
    // distinguish the two sides of the inclusive 416-lepton threshold.
    {
        let aircraft = sim.substrate.entities.get_mut(1).unwrap();
        aircraft.position.set_z_for_test(0x7f);
        aircraft
            .position
            .set_exact_z_leptons_for_test(Some(130 + 415));
    }
    sim.add_entity_occupancy(1);
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0x40);
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(3, 4), 0);
    sim.remove_entity_occupancy(1);
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);

    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(130 + 416));
    sim.add_entity_occupancy(1);
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(3, 4), 0x40);
    sim.remove_entity_occupancy(1);
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(3, 4), 0);
}

#[test]
fn gsi_05_05_mapless_fly_uses_dummy_ground_then_bridge_height() {
    let mut sim = Simulation::new();
    install_fly_aircraft(&mut sim, 1, SimFixed::from_num(100));
    sim.substrate
        .entities
        .status_mut_for_test(1)
        .unwrap()
        .set_on_bridge_for_test(true);
    let _ = sim.try_reveal_entity(1, common_raw_request(3, 4, 2, 128, 128));
    // A mapless reveal keeps no exact Z; SetHeight writes one over the Dummy
    // cell's ground zero and the OnBridge deck.
    Simulation::set_object_height_unmarked(&mut sim.substrate, &sim.map.resolved_terrain, 1, 100);
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .position
            .exact_z_leptons(),
        Some(416 + 100)
    );

    sim.tick_air_movement_with_cell_lists_one(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .position
            .exact_z_leptons(),
        Some(416 + 100),
        "Fly's GetHeight reads the same dummy ground back, so level flight writes nothing"
    );
}
