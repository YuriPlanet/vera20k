//! Wave lifecycle tests: pointer expiry of wave owners and targets, terminal
//! wave damage, cliff collapse and the death-weapon craters a fatal hit
//! starts.

use super::*;
use crate::sim::world::sim_object_admission::admit_wave;
use crate::sim::world::techno_ai::wave_update_context;

fn gsi_01_05_damage_rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
        &crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n\
             [VehicleTypes]\n0=VICTIM\n1=SUCCESSOR\n2=FIRER\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n0=DUPBLDG\n\
             [Warheads]\n0=KILLWH\n\
             [VICTIM]\nStrength=30\nArmor=light\n\
             [SUCCESSOR]\nStrength=30\nArmor=light\n\
             [FIRER]\nStrength=30\nArmor=light\nPrimary=SONIC\nElitePrimary=SONICE\n\
             [DUPBLDG]\nStrength=10\nArmor=concrete\n\
             [SONIC]\nDamage=1\nAmbientDamage=10\nWarhead=KILLWH\nIsSonic=yes\n\
             [SONICE]\nDamage=2\nAmbientDamage=15\nWarhead=KILLWH\nIsSonic=yes\n\
             [KILLWH]\nCellSpread=0\nPercentAtMax=1\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ),
        &crate::rules::ini_parser::IniFile::from_str("[DUPBLDG]\nFoundation=2x1\n"),
    )
    .expect("Logic-slot damage fixture rules")
}

#[test]
fn wave_pointer_expiry_target_survives_dying_then_uninit_starts_decay_tail() {
    let rules = receiver_authority_rules();
    let mut sim = Simulation::new();
    let owner_id = sim.substrate.allocate_stable_id();
    let target_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, owner_id, EntityCategory::Unit);
    insert_entity(&mut sim, target_id, EntityCategory::Unit);
    {
        let owner = sim.substrate.entities.get_mut(owner_id).unwrap();
        owner.position.set_rx_for_test(0);
        owner.position.set_ry_for_test(0);
        sim.substrate
            .entities
            .attack_target_mut_for_test(owner_id)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(target_id)));
    }
    {
        let (target, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(target_id)
            .unwrap();
        target.position.set_rx_for_test(4);
        target.position.set_ry_for_test(0);
        hot.health_mut().set_for_test(0);
        hot.status_mut().death_mut_for_test().set_dying_for_test(true);
    }

    let wave_id = sim.substrate.allocate_stable_id();
    let wave = Wave::new_owned(
        0,
        owner_id,
        TargetKind::Entity(target_id),
        ProjectileCoord::new(128, 128, 0),
        ProjectileCoord::new(4 * 256 + 128, 128, 50),
    );
    admit_wave(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        wave_id,
        wave,
    );
    sim.active_wave_links.link(owner_id, wave_id);

    let represented = wave_update_context(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.capture_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        sim.waves.get(wave_id).unwrap(),
        &rules,
    );
    assert_eq!(
        represented.target_position,
        Some(ProjectileCoord::new(4 * 256 + 128, 128, 0)),
        "health zero and the death animation do not expire a Wave pointer",
    );
    let _ = sim
        .waves
        .advance_one(wave_id, represented, sim.map.resolved_terrain.as_ref())
        .expect("represented Wave AI");
    assert!(sim.waves.get(wave_id).unwrap().active_geometry());
    assert!(!sim.waves.get(wave_id).unwrap().decaying());

    sim.uninit_with_rules(target_id, &rules);

    let wave = sim.waves.get(wave_id).expect("Wave remains represented");
    assert_eq!(wave.owner_id(), Some(owner_id));
    assert_eq!(
        wave.target_ref(),
        None,
        "UnInit synchronously expires +0xAC"
    );
    assert_eq!(sim.active_wave_links.wave_of(owner_id), Some(wave_id));
    let expired = wave_update_context(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.capture_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        sim.waves.get(wave_id).unwrap(),
        &rules,
    );
    assert_eq!(expired.target_position, None);
    let _ = sim
        .waves
        .advance_one(wave_id, expired, sim.map.resolved_terrain.as_ref())
        .expect("post-expiry Wave AI");
    let wave = sim.waves.get(wave_id).unwrap();
    assert!(!wave.active_geometry());
    assert!(wave.decaying(), "null target activates the decay/fade tail");
}

#[test]
fn wave_pointer_expiry_ignores_unrelated_object_and_preserves_owner_link() {
    let mut sim = Simulation::new();
    let owner_id = sim.substrate.allocate_stable_id();
    let target_id = sim.substrate.allocate_stable_id();
    let unrelated_id = sim.substrate.allocate_stable_id();
    for id in [owner_id, target_id, unrelated_id] {
        insert_entity(&mut sim, id, EntityCategory::Unit);
    }
    sim.substrate
        .entities
        .attack_target_mut_for_test(owner_id)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(target_id)));
    let wave_id = sim.substrate.allocate_stable_id();
    admit_wave(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        wave_id,
        Wave::new_owned(
            0,
            owner_id,
            TargetKind::Entity(target_id),
            ProjectileCoord::new(0, 0, 0),
            ProjectileCoord::new(1_024, 0, 50),
        ),
    );
    sim.active_wave_links.link(owner_id, wave_id);

    sim.uninit(unrelated_id);

    let wave = sim.waves.get(wave_id).expect("unrelated expiry keeps Wave");
    assert_eq!(wave.owner_id(), Some(owner_id));
    assert_eq!(wave.target_ref(), Some(TargetKind::Entity(target_id)));
    assert_eq!(sim.active_wave_links.wave_of(owner_id), Some(wave_id));
}

#[test]
fn terminal_type_zero_wave_with_empty_recorded_vector_has_no_damage_area_tail() {
    let rules = gsi_01_05_damage_rules();
    let mut sim = Simulation::new();
    let firer_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, firer_id, EntityCategory::Unit);
    {
        let firer = sim.substrate.entities.get_mut(firer_id).unwrap();
        firer.set_type_ref_for_test(sim.interner.intern("FIRER"));
        sim.substrate
            .entities
            .attack_target_mut_for_test(firer_id)
            .unwrap()
            .set_for_test(Some(TargetKind::Cell(4, 5)));
    }
    let wave_id = sim.substrate.allocate_stable_id();
    let mut wave = Wave::new_owned(
        0,
        firer_id,
        TargetKind::Cell(4, 5),
        ProjectileCoord::new(4 * 256, 5 * 256, 0),
        ProjectileCoord::new(5 * 256, 5 * 256, 0),
    );
    wave.set_active_geometry_for_test(false);
    wave.set_decaying_for_test(true);
    wave.set_fade_in_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    wave.set_fade_out_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    admit_wave(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        wave_id,
        wave,
    );
    sim.active_wave_links.link(firer_id, wave_id);
    sim.scenario_rng = crate::sim::rng::SimRng::new(0x45_4d_50_54_59);
    let expected_rng = sim.scenario_rng.logical_state();

    assert!(sim.object_ai_visit_one(wave_id, Some(&rules), &mut ObjectAiCtx::default()));

    assert_eq!(sim.scenario_rng.logical_state(), expected_rng);
    assert!(sim.active_wave_links.wave_of(firer_id).is_none());
    assert!(sim.map.dynamic_terrain_cells.is_empty());
    assert!(sim.dirty_cells.radar().is_empty());
    assert!(sim.dirty_cells.tactical_for_test().is_empty());
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![wave_id]);
}

#[test]
fn wave_elite_ambient_damage_carries_within_cell_and_resets_on_next_cell() {
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n\
             [VehicleTypes]\n0=FIRST\n1=SECOND\n2=NEXT\n3=FIRER\n\
             [AircraftTypes]\n[BuildingTypes]\n\
             [FIRST]\nStrength=100\nArmor=flak\n\
             [SECOND]\nStrength=100\nArmor=none\n\
             [NEXT]\nStrength=100\nArmor=none\n\
             [FIRER]\nStrength=100\nArmor=light\nPrimary=SONIC\nElitePrimary=SONICE\n\
             [SONIC]\nDamage=4\nAmbientDamage=10\nWarhead=WH\nIsSonic=yes\n\
             [SONICE]\nDamage=8\nAmbientDamage=15\nWarhead=WH\nIsSonic=yes\n\
             [WH]\nCellSpread=0\nPercentAtMax=1\n\
             Verses=100%,50%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .expect("Wave shared-damage fixture");
    let mut sim = Simulation::new();
    let second_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, second_id, EntityCategory::Unit);
    sim.substrate
        .entities
        .get_mut(second_id)
        .unwrap()
        .set_type_ref_for_test(sim.interner.intern("SECOND"));
    assert!(matches!(
        sim.try_reveal_entity(second_id, common_raw_request(4, 5, 0, 128, 128)),
        RevealOutcome::Revealed { .. }
    ));

    let first_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, first_id, EntityCategory::Unit);
    sim.substrate
        .entities
        .get_mut(first_id)
        .unwrap()
        .set_type_ref_for_test(sim.interner.intern("FIRST"));
    assert!(matches!(
        sim.try_reveal_entity(first_id, common_raw_request(4, 5, 0, 128, 128)),
        RevealOutcome::Revealed { .. }
    ));

    let next_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, next_id, EntityCategory::Unit);
    sim.substrate
        .entities
        .get_mut(next_id)
        .unwrap()
        .set_type_ref_for_test(sim.interner.intern("NEXT"));
    assert!(matches!(
        sim.try_reveal_entity(next_id, common_raw_request(5, 5, 0, 128, 128)),
        RevealOutcome::Revealed { .. }
    ));

    let firer_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, firer_id, EntityCategory::Unit);
    {
        let firer = sim.substrate.entities.get_mut(firer_id).unwrap();
        firer.set_type_ref_for_test(sim.interner.intern("FIRER"));
        firer.veterancy.set_rank_for_test(200);
        sim.substrate
            .entities
            .attack_target_mut_for_test(firer_id)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(next_id)));
    }

    let wave_id = sim.substrate.allocate_stable_id();
    let mut wave = Wave::new_owned(
        0,
        firer_id,
        TargetKind::Entity(next_id),
        ProjectileCoord::new(4 * 256, 5 * 256, 0),
        ProjectileCoord::new(6 * 256, 5 * 256, 0),
    );
    wave.set_active_geometry_for_test(false);
    wave.set_decaying_for_test(true);
    wave.set_fade_in_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    wave.set_fade_out_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    wave.replace_recorded_cells(vec![
        WaveRecordedCell::real(4, 5),
        WaveRecordedCell::real(5, 5),
    ]);
    admit_wave(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        wave_id,
        wave,
    );
    sim.active_wave_links.link(firer_id, wave_id);
    sim.lifecycle_test_events.clear();

    assert!(sim.object_ai_visit_one(wave_id, Some(&rules), &mut ObjectAiCtx::default()));

    assert_eq!(
        sim.substrate
            .entities
            .health(first_id)
            .unwrap()
            .current(),
        93
    );
    assert_eq!(
        sim.substrate
            .entities
            .health(second_id)
            .unwrap()
            .current(),
        93,
        "second occupant receives the first callback's 7-point mutable value",
    );
    assert_eq!(
        sim.substrate
            .entities
            .health(next_id)
            .unwrap()
            .current(),
        85,
        "the next recorded cell reloads elite AmbientDamage=15, never Damage=8",
    );
    assert!(sim.active_wave_links.wave_of(firer_id).is_none());
    let selected = sim
        .lifecycle_test_events
        .iter()
        .filter_map(|event| match event {
            LifecycleTestEvent::WaveDamageReceiverSelected {
                wave_id: selected_wave,
                target_id,
                ..
            } if *selected_wave == wave_id => Some(*target_id),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(selected, vec![first_id, second_id, next_id]);
}

/// A unit still inside the War Factory in its radio contact 0 returns at the
/// head of `UnitClass::ReceiveDamage` (`0x00737CB6..0x00737D2E`): it takes no
/// damage and leaves the wave's shared damage alone, so the cell's next
/// occupant takes the whole `AmbientDamage=`, not the flak-halved value.
#[test]
fn wave_shared_damage_passes_a_unit_inside_its_war_factory() {
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n\
             [VehicleTypes]\n0=FIRST\n1=SECOND\n2=FIRER\n\
             [AircraftTypes]\n[BuildingTypes]\n0=WEAP\n\
             [FIRST]\nStrength=100\nArmor=flak\n\
             [SECOND]\nStrength=100\nArmor=none\n\
             [WEAP]\nStrength=1000\nArmor=concrete\nWeaponsFactory=yes\n\
             [FIRER]\nStrength=100\nArmor=light\nPrimary=SONIC\n\
             [SONIC]\nDamage=4\nAmbientDamage=10\nWarhead=WH\nIsSonic=yes\n\
             [WH]\nCellSpread=0\nPercentAtMax=1\n\
             Verses=100%,50%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .expect("Wave war-factory fixture");
    let mut sim = Simulation::new();
    let unit = |sim: &mut Simulation, kind: &str| {
        let id = sim.substrate.allocate_stable_id();
        insert_entity(sim, id, EntityCategory::Unit);
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_type_ref_for_test(sim.interner.intern(kind));
        assert!(matches!(
            sim.try_reveal_entity(id, common_raw_request(4, 5, 0, 128, 128)),
            RevealOutcome::Revealed { .. }
        ));
        id
    };
    let second_id = unit(&mut sim, "SECOND");
    let first_id = unit(&mut sim, "FIRST");
    let factory_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, factory_id, EntityCategory::Structure);
    {
        let factory = sim.substrate.entities.get_mut(factory_id).unwrap();
        factory.set_type_ref_for_test(sim.interner.intern("WEAP"));
        factory
            .seldom
            .type_facts
            .set_foundation_for_test("1x1".to_string().into());
    }
    assert!(matches!(
        sim.try_reveal_entity(factory_id, common_raw_request(4, 5, 0, 128, 128)),
        RevealOutcome::Revealed { .. }
    ));
    sim.substrate
        .entities
        .get_mut(first_id)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(factory_id)
        .unwrap();

    let firer_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, firer_id, EntityCategory::Unit);
    {
        let firer = sim.substrate.entities.get_mut(firer_id).unwrap();
        firer.set_type_ref_for_test(sim.interner.intern("FIRER"));
        sim.substrate
            .entities
            .attack_target_mut_for_test(firer_id)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(second_id)));
    }
    let wave_id = sim.substrate.allocate_stable_id();
    let mut wave = Wave::new_owned(
        0,
        firer_id,
        TargetKind::Entity(second_id),
        ProjectileCoord::new(4 * 256, 5 * 256, 0),
        ProjectileCoord::new(6 * 256, 5 * 256, 0),
    );
    wave.set_active_geometry_for_test(false);
    wave.set_decaying_for_test(true);
    wave.set_fade_in_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    wave.set_fade_out_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    wave.replace_recorded_cells(vec![WaveRecordedCell::real(4, 5)]);
    admit_wave(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        wave_id,
        wave,
    );

    assert!(sim.object_ai_visit_one(wave_id, Some(&rules), &mut ObjectAiCtx::default()));
    let health = |id: u64| sim.substrate.entities.health(id).unwrap().current();
    assert_eq!(health(first_id), 100);
    assert_eq!(health(second_id), 90);
}

#[test]
fn wave_tail_consumes_wall_roll_before_mandatory_cliff_chance_roll() {
    wave_tail_consumes_wall_roll_before_mandatory_cliff_chance_roll_with(false, false);
}

/// Fix Original Gameplay Bugs leaves Ares's `0x75F46E` out: a wave still
/// rolls for a wall under a non-`Wall=` warhead, as the original does.
#[test]
fn fix_original_bugs_wave_tail_keeps_the_wall_roll_of_a_non_wall_warhead() {
    wave_tail_consumes_wall_roll_before_mandatory_cliff_chance_roll_with(true, false);
}

/// Ares leaves the wall to a `Wall=yes` warhead: no wall roll.
#[test]
fn ares_wave_tail_skips_the_wall_roll_of_a_non_wall_warhead() {
    wave_tail_consumes_wall_roll_before_mandatory_cliff_chance_roll_with(false, true);
}

fn wave_tail_consumes_wall_roll_before_mandatory_cliff_chance_roll_with(fix: bool, ares: bool) {
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[CombatDamage]\nCollapseChance=0\n\
         [InfantryTypes]\n\
         [VehicleTypes]\n0=FIRER\n\
         [AircraftTypes]\n[BuildingTypes]\n\
         [OverlayTypes]\n0=WALLX\n\
         [FIRER]\nStrength=100\nArmor=light\nPrimary=SONIC\n\
         [SONIC]\nDamage=4\nAmbientDamage=10\nWarhead=WH\nIsSonic=yes\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WALLX]\nWall=yes\nChainReaction=yes\nStrength=100\nDamageLevels=4\n",
    );
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("wall+cliff rules");
    rules.general.fix_original_bugs = fix;
    rules.set_ares_for_test(ares);
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let mut sim = Simulation::new();
    let firer_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, firer_id, EntityCategory::Unit);
    {
        let firer = sim.substrate.entities.get_mut(firer_id).unwrap();
        firer.set_type_ref_for_test(sim.interner.intern("FIRER"));
        sim.substrate
            .entities
            .attack_target_mut_for_test(firer_id)
            .unwrap()
            .set_for_test(Some(TargetKind::Cell(4, 1)));
    }

    let mut cells = Vec::new();
    for ry in 0..4 {
        for rx in 0..6 {
            let mut cell = common_raw_terrain_cell(rx, ry, 1, false);
            let sub_tile = (ry * 6 + rx) as u8;
            if ![0, 5, 18, 23].contains(&usize::from(sub_tile)) {
                cell.final_tile_index = 100;
                cell.final_sub_tile = sub_tile;
            }
            cells.push(cell);
        }
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(6, 4, cells);
    terrain.test_install_destroyable_cliff_catalog(100);
    sim.map.resolved_terrain = Some(terrain);
    let mut overlay = crate::sim::overlay_grid::OverlayGrid::new(6, 4);
    overlay.place_overlay(
        4,
        1,
        registry.id_for_name("WALLX").expect("wall overlay"),
        0,
    );
    sim.map.overlay_grid = Some(overlay);

    let wave_id = sim.substrate.allocate_stable_id();
    let mut wave = Wave::new_owned(
        0,
        firer_id,
        TargetKind::Cell(4, 1),
        ProjectileCoord::new(0, 0, 0),
        ProjectileCoord::new(4 * 256, 256, 50),
    );
    if ares {
        // CreateWave registers the firing weapon, so the wave runs Ares's order.
        wave = wave.with_ares_weapon(sim.interner.intern("SONIC"));
    }
    wave.set_active_geometry_for_test(false);
    wave.set_decaying_for_test(true);
    wave.set_fade_in_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    wave.set_fade_out_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    wave.replace_recorded_cells(vec![WaveRecordedCell::real(4, 1)]);
    admit_wave(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        wave_id,
        wave,
    );

    sim.scenario_rng = crate::sim::rng::SimRng::new(0x57_41_4c_4c);
    let mut expected = sim.scenario_rng.clone();
    // Ares WaveClass_DamageCell_Wall (1005D7A0, hook 0x75F46E) leaves the
    // wall to a `Wall=yes` warhead; WH is not one, so no wall roll.
    assert_eq!(rules.wave_wall_needs_wall_warhead(), ares);
    if !ares {
        let _wall_roll = expected.next_range_u32_inclusive(0, 100);
    }
    let _cliff_chance_roll = expected.next_range_u32_inclusive(0, 99);

    assert!(sim.object_ai_visit_one(
        wave_id,
        Some(&rules),
        &mut ObjectAiCtx {
            overlay_registry: Some(&registry),
            ..ObjectAiCtx::default()
        },
    ));

    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    assert!(
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .is_destroyable_cliff(4, 1)
    );
    assert!(sim.map.dynamic_terrain_cells.is_empty());
}

/// A sonic wave's wall damage (`WaveClass::DamageArea`, `0x0075F46E`) has no
/// cell-target detach sweep, so its firer keeps the destroyed wall's Cell as
/// its target; Fix Original Gameplay Bugs sweeps it (Phobos `0x480EF6`).
#[test]
fn wave_destroyed_wall_keeps_its_attacker_on_the_ground_natively() {
    wave_destroyed_wall_detaches_its_attacker_with(false);
}

#[test]
fn fix_original_bugs_detaches_the_attacker_of_a_wave_destroyed_wall() {
    wave_destroyed_wall_detaches_its_attacker_with(true);
}

fn wave_destroyed_wall_detaches_its_attacker_with(fix: bool) {
    // AmbientDamage 10 is not below the wall's Strength 1, so DestroyOverlay
    // skips its roll, and one level destroys a DamageLevels=1 wall.
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[CombatDamage]\nCollapseChance=0\n\
         [InfantryTypes]\n\
         [VehicleTypes]\n0=FIRER\n\
         [AircraftTypes]\n[BuildingTypes]\n\
         [OverlayTypes]\n0=WALLX\n\
         [FIRER]\nStrength=100\nArmor=light\nPrimary=SONIC\n\
         [SONIC]\nDamage=4\nAmbientDamage=10\nWarhead=WH\nIsSonic=yes\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WALLX]\nWall=yes\nStrength=1\nDamageLevels=1\n",
    );
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("wall rules");
    rules.general.fix_original_bugs = fix;
    assert_eq!(rules.detaches_destroyed_wall_targets(), fix);
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let mut sim = Simulation::new();
    let firer_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, firer_id, EntityCategory::Unit);
    {
        let firer = sim.substrate.entities.get_mut(firer_id).unwrap();
        firer.set_type_ref_for_test(sim.interner.intern("FIRER"));
        sim.substrate
            .entities
            .attack_target_mut_for_test(firer_id)
            .unwrap()
            .set_for_test(Some(TargetKind::Cell(4, 1)));
    }
    let cells = (0..4)
        .flat_map(|ry| (0..6).map(move |rx| common_raw_terrain_cell(rx, ry, 1, false)))
        .collect();
    sim.map.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(6, 4, cells));
    let mut overlay = crate::sim::overlay_grid::OverlayGrid::new(6, 4);
    overlay.place_overlay(4, 1, registry.id_for_name("WALLX").unwrap(), 0);
    sim.map.overlay_grid = Some(overlay);

    let wave_id = sim.substrate.allocate_stable_id();
    let mut wave = Wave::new_owned(
        0,
        firer_id,
        TargetKind::Cell(4, 1),
        ProjectileCoord::new(0, 0, 0),
        ProjectileCoord::new(4 * 256, 256, 50),
    );
    wave.set_active_geometry_for_test(false);
    wave.set_decaying_for_test(true);
    wave.set_fade_in_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    wave.set_fade_out_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
    wave.replace_recorded_cells(vec![WaveRecordedCell::real(4, 1)]);
    admit_wave(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        wave_id,
        wave,
    );

    assert!(sim.object_ai_visit_one(
        wave_id,
        Some(&rules),
        &mut ObjectAiCtx {
            overlay_registry: Some(&registry),
            ..ObjectAiCtx::default()
        },
    ));

    assert_eq!(
        sim.map.overlay_grid.as_ref().unwrap().cell(4, 1).overlay_id,
        None,
        "the wave destroyed the wall"
    );
    let target = sim
        .substrate
        .entities
        .attack_target(firer_id)
        .unwrap()
        .target();
    if fix {
        assert_eq!(target, None, "the sweep drops the vanished wall");
    } else {
        assert_eq!(target, Some(TargetKind::Cell(4, 1)));
    }
}

#[test]
fn wave_fatal_death_weapon_starts_crater_with_live_smudge_authority() {
    assert_direct_fatal_death_weapon_starts_crater(false);
}

fn assert_direct_fatal_death_weapon_starts_crater(bridge: bool) {
    use crate::rules::ini_parser::IniFile;

    let ini = IniFile::from_str(
        "[CombatDamage]\nC4Warhead=KILLWH\n[InfantryTypes]\n[VehicleTypes]\n0=VICTIM\n1=FIRER\n\
         [AircraftTypes]\n[BuildingTypes]\n[OverlayTypes]\n\
         [Warheads]\n0=KILLWH\n1=CRATERWH\n[SmudgeTypes]\n0=CR1\n[Animations]\n0=CRATERANIM\n\
         [VICTIM]\nStrength=1\nArmor=light\nExplodes=yes\nDeathWeapon=DeathBoom\n\
         [FIRER]\nStrength=100\nArmor=light\nPrimary=SONIC\n\
         [SONIC]\nDamage=1\nAmbientDamage=10\nWarhead=KILLWH\nIsSonic=yes\n\
         [DeathBoom]\nDamage=1\nWarhead=CRATERWH\n\
         [KILLWH]\nCellSpread=0\nPercentAtMax=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [CRATERWH]\nCellSpread=0\nTiberium=no\nAnimList=CRATERANIM\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [CR1]\nCrater=yes\nWidth=1\nHeight=1\n",
    );
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str("[CRATERANIM]\nCrater=yes\nScorch=no\nStart=0\n"),
    ));
    // One raw frame: no middle frame, so Start runs Middle at construction.
    rules.bind_anim_frame_count_for_test("CRATERANIM", 1);
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let mut sim = Simulation::with_seed(1);
    let mut cells = Vec::new();
    for ry in 0..10 {
        for rx in 0..10 {
            let mut cell = common_raw_terrain_cell(rx, ry, 0, false);
            cell.filled_clear = true;
            cell.accepts_smudge = true;
            cell.allows_tiberium = true;
            cells.push(cell);
        }
    }
    sim.map.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(10, 10, cells));
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(10, 10));
    sim.map.smudge_grid = Some(crate::sim::smudge_grid::SmudgeGrid::new(10, 10));
    sim.ore_growth_state = crate::sim::ore_growth::OreGrowthState::new(10, 10);
    let victim_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, victim_id, EntityCategory::Unit);
    let (victim, health) = sim.substrate.entities.get_mut_with_health(victim_id).unwrap();
    victim.set_type_ref_for_test(sim.interner.intern("VICTIM"));
    *health = Health::new(1);
    assert!(matches!(
        sim.try_reveal_entity(victim_id, common_raw_request(4, 5, 0, 128, 128)),
        RevealOutcome::Revealed { .. }
    ));
    if bridge {
        super::bridge_orchestrator::kill_ground_occupants_at(
            &mut sim,
            &rules,
            4,
            5,
            Some(&registry),
            &mut crate::sim::world::FrameEffects::default(),
        );
    } else {
        let firer_id = sim.substrate.allocate_stable_id();
        insert_entity(&mut sim, firer_id, EntityCategory::Unit);
        let firer = sim.substrate.entities.get_mut(firer_id).unwrap();
        firer.set_type_ref_for_test(sim.interner.intern("FIRER"));
        sim.substrate
            .entities
            .attack_target_mut_for_test(firer_id)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim_id)));
        let wave_id = sim.substrate.allocate_stable_id();
        let mut wave = Wave::new_owned(
            0,
            firer_id,
            TargetKind::Entity(victim_id),
            ProjectileCoord::new(4 * 256, 5 * 256, 0),
            ProjectileCoord::new(5 * 256, 5 * 256, 0),
        );
        wave.set_active_geometry_for_test(false);
        wave.set_decaying_for_test(true);
        wave.set_fade_in_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
        wave.set_fade_out_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
        wave.replace_recorded_cells(vec![WaveRecordedCell::real(4, 5)]);
        admit_wave(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            wave_id,
            wave,
        );

        // Wave vslot call 0x0075F42C -> DeathWeapon Detonate 0x0070D782 ->
        // zero-delay Anim constructor 0x00469C93 -> 0x00422702/0x00424D5A.
        // A type without a middle frame (+0x298 == 0) runs Middle from Start
        // (0x00424D5A), so its crater work, including Reduce_Tiberium at
        // 0x004250E7, is synchronous. Evidence: active gamemd.exe bodies/call
        // instructions.
        assert!(sim.object_ai_visit_one(
            wave_id,
            Some(&rules),
            &mut ObjectAiCtx {
                overlay_registry: Some(&registry),
                ..ObjectAiCtx::default()
            },
        ));
    }
    assert!(!sim.substrate.entities.is_alive(victim_id));
    let crater = rules.smudge_types.find_by_name("CR1").unwrap();
    assert_eq!(
        sim.map.smudge_grid.as_ref().unwrap().cell(4, 5).type_id,
        Some(crater),
        "nested DeathWeapon starts its crater before direct caller returns, without a later effects drain",
    );
}

/// Phobos `WaveClass_DamageAI_AmbientDamageWarhead` (`0x75F39D`) and
/// `WaveClass_DamageAI_AmbientDamageIgnoreTarget` (`0x75F415`):
/// `AmbientDamage.Warhead=` replaces `Warhead=` for every receiver of the
/// cell, `AmbientDamage.IgnoreTarget=` (weapon, else `[General]`) keeps the
/// wave's own target out of the ambient damage, and Phobos off leaves both
/// keys dormant. Returns `(FIRST, SECOND, TARGET)` damage taken.
#[test]
fn wave_ambient_damage_warhead_and_ignore_target_follow_the_phobos_keys() {
    let wave_damage = |general: &str, weapon_extra: &str| {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(&format!(
                "{general}[InfantryTypes]\n\
                     [VehicleTypes]\n0=FIRST\n1=SECOND\n2=TARGET\n3=FIRER\n\
                     [AircraftTypes]\n[BuildingTypes]\n\
                     [Warheads]\n0=WH\n1=WH2\n\
                     [FIRST]\nStrength=100\nArmor=flak\n\
                     [SECOND]\nStrength=100\nArmor=none\n\
                     [TARGET]\nStrength=100\nArmor=none\n\
                     [FIRER]\nStrength=100\nArmor=light\nPrimary=SONIC\n\
                     [SONIC]\nDamage=4\nAmbientDamage=10\nWarhead=WH\nIsSonic=yes\n\
                     {weapon_extra}\
                     [WH]\nCellSpread=0\nPercentAtMax=1\n\
                     Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                     [WH2]\nCellSpread=0\nPercentAtMax=1\n\
                     Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n"
            )),
        )
        .expect("Wave ambient damage fixture");

        let mut sim = Simulation::new();
        let mut place = |name: &str, cell: (u16, u16)| {
            let id = sim.substrate.allocate_stable_id();
            insert_entity(&mut sim, id, EntityCategory::Unit);
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .set_type_ref_for_test(sim.interner.intern(name));
            assert!(matches!(
                sim.try_reveal_entity(id, common_raw_request(cell.0, cell.1, 0, 128, 128)),
                RevealOutcome::Revealed { .. }
            ));
            id
        };
        let second_id = place("SECOND", (4, 5));
        let first_id = place("FIRST", (4, 5));
        let target_id = place("TARGET", (5, 5));
        let firer_id = sim.substrate.allocate_stable_id();
        insert_entity(&mut sim, firer_id, EntityCategory::Unit);
        {
            let firer = sim.substrate.entities.get_mut(firer_id).unwrap();
            firer.set_type_ref_for_test(sim.interner.intern("FIRER"));
            sim.substrate
                .entities
                .attack_target_mut_for_test(firer_id)
                .unwrap()
                .set_for_test(Some(TargetKind::Entity(target_id)));
        }
        let wave_id = sim.substrate.allocate_stable_id();
        let mut wave = Wave::new_owned(
            0,
            firer_id,
            TargetKind::Entity(target_id),
            ProjectileCoord::new(4 * 256, 5 * 256, 0),
            ProjectileCoord::new(6 * 256, 5 * 256, 0),
        );
        wave.set_active_geometry_for_test(false);
        wave.set_decaying_for_test(true);
        wave.set_fade_in_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
        wave.set_fade_out_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
        wave.replace_recorded_cells(vec![
            WaveRecordedCell::real(4, 5),
            WaveRecordedCell::real(5, 5),
        ]);
        admit_wave(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            wave_id,
            wave,
        );
        sim.active_wave_links.link(firer_id, wave_id);
        sim.lifecycle_test_events.clear();
        assert!(sim.object_ai_visit_one(wave_id, Some(&rules), &mut ObjectAiCtx::default()));
        let damage = |id| 100 - sim.substrate.entities.health(id).unwrap().current();
        (damage(first_id), damage(second_id), damage(target_id))
    };

    let stock = wave_damage("[General]\nPhobos=no\n", "");
    assert!(
        stock.0 > 0 && stock.1 > 0 && stock.2 > 0,
        "stock damages both cells: {stock:?}"
    );
    let warhead = wave_damage("[General]\nPhobos=yes\n", "AmbientDamage.Warhead=WH2\n");
    assert_eq!(
        warhead,
        (0, 0, 0),
        "AmbientDamage.Warhead=WH2 (0% verses) replaces WH on every receiver"
    );
    assert_eq!(
        wave_damage("[General]\nPhobos=no\n", "AmbientDamage.Warhead=WH2\n",),
        stock,
        "Phobos=no keeps AmbientDamage.Warhead dormant"
    );

    let ignored = wave_damage(
        "[General]\nPhobos=yes\n",
        "AmbientDamage.IgnoreTarget=yes\n",
    );
    assert_eq!(
        (ignored.0 > 0, ignored.1 > 0, ignored.2),
        (true, true, 0),
        "the weapon's IgnoreTarget skips the wave's own target"
    );
    assert_eq!(
        wave_damage("[General]\nPhobos=no\n", "AmbientDamage.IgnoreTarget=yes\n",),
        stock,
        "Phobos=no keeps AmbientDamage.IgnoreTarget dormant"
    );

    let global = wave_damage(
        "[General]\nPhobos=yes\nAmbientDamage.IgnoreTarget=yes\n",
        "",
    );
    assert_eq!(
        (global.0 > 0, global.1 > 0, global.2),
        (true, true, 0),
        "[General] AmbientDamage.IgnoreTarget is the inherited default"
    );
    let overridden = wave_damage(
        "[General]\nPhobos=yes\nAmbientDamage.IgnoreTarget=yes\n",
        "AmbientDamage.IgnoreTarget=no\n",
    );
    assert!(
        overridden.2 > 0,
        "a weapon's own IgnoreTarget=no overrides the global yes"
    );
}

/// `WaveClass_DamageAI_AmbientDamageIgnoreTarget` (`0x75F415`) compares the
/// wave's `Target` against every `ObjectClass*` receiver, TerrainObject
/// included, so a terrain target stays undamaged while other cell receivers
/// still take ambient damage.
#[test]
fn wave_ignore_target_skips_terrain_receiver() {
    let wave_hits = |general: &str| {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(&format!(
                "{general}[InfantryTypes]\n\
                 [VehicleTypes]\n0=UNIT\n1=FIRER\n\
                 [TerrainTypes]\n0=TREE\n\
                 [Warheads]\n0=WH\n\
                 [UNIT]\nStrength=100\nArmor=none\n\
                 [FIRER]\nStrength=100\nArmor=light\nPrimary=SONIC\n\
                 [TREE]\nStrength=100\nArmor=wood\n\
                 [SONIC]\nDamage=4\nAmbientDamage=10\nWarhead=WH\nIsSonic=yes\n\
                 [WH]\nCellSpread=0\nPercentAtMax=1\nWood=yes\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )),
        )
        .expect("Wave terrain target fixture");

        let mut sim = Simulation::new();
        let tree_id = sim.substrate.allocate_stable_id();
        sim.terrain_objects.insert_constructed(
            crate::sim::terrain_object::TerrainObjectState::for_test(
                tree_id,
                sim.interner.intern("TREE"),
                5,
                5,
            ),
            false,
        );
        sim.terrain_objects.add_to_cell(tree_id, (5, 5));
        let unit_id = sim.substrate.allocate_stable_id();
        insert_entity(&mut sim, unit_id, EntityCategory::Unit);
        sim.substrate
            .entities
            .get_mut(unit_id)
            .unwrap()
            .set_type_ref_for_test(sim.interner.intern("UNIT"));
        assert!(matches!(
            sim.try_reveal_entity(unit_id, common_raw_request(4, 5, 0, 128, 128)),
            RevealOutcome::Revealed { .. }
        ));
        let firer_id = sim.substrate.allocate_stable_id();
        insert_entity(&mut sim, firer_id, EntityCategory::Unit);
        {
            let firer = sim.substrate.entities.get_mut(firer_id).unwrap();
            firer.set_type_ref_for_test(sim.interner.intern("FIRER"));
            sim.substrate
                .entities
                .attack_target_mut_for_test(firer_id)
                .unwrap()
                .set_for_test(Some(TargetKind::Entity(tree_id)));
        }
        let wave_id = sim.substrate.allocate_stable_id();
        let mut wave = Wave::new_owned(
            0,
            firer_id,
            TargetKind::Entity(tree_id),
            ProjectileCoord::new(4 * 256, 5 * 256, 0),
            ProjectileCoord::new(6 * 256, 5 * 256, 0),
        );
        wave.set_active_geometry_for_test(false);
        wave.set_decaying_for_test(true);
        wave.set_fade_in_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
        wave.set_fade_out_for_test(NativeF64Bits::from_bits(0x3fa9_9999_a000_0000));
        wave.replace_recorded_cells(vec![
            WaveRecordedCell::real(4, 5),
            WaveRecordedCell::real(5, 5),
        ]);
        admit_wave(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            wave_id,
            wave,
        );
        sim.active_wave_links.link(firer_id, wave_id);
        sim.lifecycle_test_events.clear();
        assert!(sim.object_ai_visit_one(wave_id, Some(&rules), &mut ObjectAiCtx::default()));
        let unit_damage = 100 - sim.substrate.entities.health(unit_id).unwrap().current();
        let tree_damage = 100 - sim.terrain_objects.get(tree_id).unwrap().health();
        (unit_damage > 0, tree_damage > 0)
    };

    assert_eq!(
        wave_hits("[General]\nPhobos=yes\nAmbientDamage.IgnoreTarget=yes\n"),
        (true, false),
        "a terrain target is skipped by IgnoreTarget while other receivers are hit"
    );
    assert_eq!(
        wave_hits("[General]\nPhobos=yes\nAmbientDamage.IgnoreTarget=no\n"),
        (true, true),
        "IgnoreTarget=no still damages the terrain target"
    );
}
