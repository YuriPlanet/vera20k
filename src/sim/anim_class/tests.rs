use super::ai::{AnimBoundary, advance_anim_boundary};
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::ai::switch_anim_type;
use crate::sim::anim_class::damage_fire::update_building_damage_fire;
use crate::sim::anim_class::lifecycle::anim_absolute_coord;
use crate::sim::anim_class::lifecycle::anim_display_layer;
use crate::sim::anim_class::lifecycle::anim_owner_coords;
use crate::sim::anim_class::lifecycle::anim_pointer_expired;
use crate::sim::anim_class::lifecycle::destroy_anim;
use crate::sim::anim_class::lifecycle::destroy_anim_with_context;
use crate::sim::anim_class::lifecycle::detach_anim_from_owner;
use crate::sim::anim_class::lifecycle::presentation_anims;
use crate::sim::anim_class::lifecycle::scalar_delete_anim;
use crate::sim::anim_class::lifecycle::set_anim_owner_object;
use crate::sim::anim_class::lifecycle::submit_anim_display;
use crate::sim::anim_class::spawn::spawn_anim_at_world_with_constructor;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::anim_class::spawn::spawn_anim_object;
use crate::sim::anim_class::spawn::spawn_combat_explosion_anim;
use crate::sim::anim_class::store::present_effect_anims;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::native_identity::next_native_runtime_id;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::resubmit_entity_display_for_test;
use crate::sim::world::retain_process_state_for_load;
use crate::sim::world::rng_state;
use serde::Serialize;
#[path = "make_infantry_tests.rs"]
mod make_infantry;
#[path = "owner_attachment_tests.rs"]
mod owner_attachment;
#[path = "phobos_crater_sound_tests.rs"]
mod phobos_crater_sound;
#[path = "phobos_fire_tests.rs"]
mod phobos_fire;

/// Phobos' `AnimClass_AI_Early @ 0x423B95` replacement of the stock
/// `HideIfNoOre` test: the anim's cell `Get_Tiberium_Value @ 0x00485020`
/// hides it at or below `abs(HideIfNoOre.Threshold=)`, not only at zero.
/// Stock rules keep the equality, so the threshold is inert with Phobos off.
#[test]
fn hide_if_no_ore_threshold_moves_the_value_cut_off() {
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::world::Simulation;

    let ini = IniFile::from_str(&format!(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n{}",
        crate::sim::tiberium::test_support::tiberium_rules_text(),
    ));
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let make_rules = || {
        let mut rules = RuleSet::from_ini(&ini).expect("twinkle rules");
        let mut art = ArtRegistry::from_ini(&IniFile::from_str(
            "[TWNK1]\nLoopCount=-1\nDetailLevel=2\nHideIfNoOre=true\n\
             HideIfNoOre.Threshold=-60\nRate=450\n",
        ));
        art.bind_anim_frame_count_for_test("TWNK1", 8);
        rules.replace_art_registry_for_test(art);
        rules
    };

    let hidden_over = |rules: &RuleSet, density: u8| {
        let mut sim = Simulation::new();
        sim.session.set_map_width_for_test(16);
        sim.session.set_map_height_for_test(16);
        let mut grid = OverlayGrid::new(16, 16);
        grid.place_overlay(8, 8, overlays.id_for_name("TIB01").unwrap(), density);
        *sim.overlay_grid_mut_for_test() = Some(grid);
        let type_id = sim.interner.intern("TWNK1");
        let id = spawn_anim_at_world(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            AnimClassSpawnDescriptor {
                loop_count: -1,
                ..runtime_descriptor(type_id, 0)
            },
            AnimWorldCoord {
                x: 8 * 256 + 128,
                y: 8 * 256 + 128,
                z: 0,
            },
            None,
        )
        .expect("the twinkle constructs");
        sim.visit_anim(
            id,
            rules,
            Some(&overlays),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        sim.anim(id)
            .expect("the looping twinkle survives its visit")
            .draw_runtime
            .hidden
    };

    // With Phobos off the threshold is read but not consulted: 50 draws.
    let stock = make_rules();
    assert_eq!(
        stock
            .art()
            .anim_runtime_config("TWNK1")
            .expect("the twinkle art")
            .hide_if_no_ore_threshold,
        -60,
        "every build reads the threshold"
    );
    assert!(
        !hidden_over(&stock, 1),
        "the stock test hides only at zero, so 50 draws"
    );

    // `TiberiumClass::Value` times `OverlayData + 1`, so 50 against the
    // threshold's 60 and 125 over it.
    let mut phobos = make_rules();
    phobos.set_phobos_for_test(true);
    assert!(hidden_over(&phobos, 1), "50 <= abs(-60) hides the twinkle");
    assert!(!hidden_over(&phobos, 4), "125 > 60 leaves it drawing");
}

#[test]
fn damage_fire_references_follow_original_owner_then_anim_expiry() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/anim_damage_fire_expiry.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let slot = row["slot"].as_u64().unwrap() as usize;
        let (mut sim, rules, building_id) = damage_fire_fixture(false);
        let owner_coord = anim_owner_coords(
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            building_id,
        )
        .unwrap();
        let type_id = sim.interner.intern("FIRE01");
        let id = spawn_anim_at_world(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            runtime_descriptor(type_id, 0),
            AnimWorldCoord {
                x: owner_coord.x + 128,
                y: owner_coord.y + 256,
                z: owner_coord.z + 300,
            },
            None,
        )
        .unwrap();
        set_anim_owner_object(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            id,
            Some(building_id),
            &rules,
        );
        sim.substrate
            .entities
            .get_mut(building_id)
            .unwrap()
            .damage_fires_mut()
            .fill_slot(slot, id);
        sim.substrate
            .anims
            .get_mut(id)
            .unwrap()
            .enter_damage_fire_slot(building_id, slot as u8);
        sim.detach_all_pointer_expired(
            building_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        for phase in ["owner_expiry", "anim_expiry"] {
            if phase == "anim_expiry" {
                destroy_anim(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.building_upgrade_art_names,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.expiry_listeners,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &sim.power_states,
                    &mut sim.alpha_shapes,
                    id,
                    &rules,
                );
            }
            let expected = &row[phase];
            let anim = sim.anim(id).unwrap();
            assert_eq!(
                anim.owner_entity.is_some(),
                expected["owner"].as_bool().unwrap()
            );
            assert_eq!(
                anim.display.marked_on_map,
                expected["marked"].as_bool().unwrap()
            );
            assert_eq!(
                anim.runtime.inactive,
                expected["expired"].as_bool().unwrap()
            );
            assert_eq!(
                [anim.world_coord.x, anim.world_coord.y, anim.world_coord.z],
                std::array::from_fn::<_, 3, _>(|i| expected["stored"][i].as_i64().unwrap() as i32)
            );
            let building = sim.substrate.entities.get(building_id).unwrap();
            for (i, id) in building.damage_fires().anim_ids().iter().enumerate() {
                assert_eq!(id.is_some(), expected["slots"][i].as_bool().unwrap());
            }
            assert_eq!(sim.substrate.display.layer_of(id), None);
        }
    }
}

#[test]
fn building_uninit_expires_attached_fires_then_limbo_uninits_them_and_survives_save() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .health_mut_for_test(building_id)
        .unwrap()
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
        Some(&sim.houses),
    );
    let ids = *sim
        .entities()
        .get(building_id)
        .unwrap()
        .damage_fires()
        .anim_ids();
    // This is the explicit attached-owner expiry control, as in the
    // native eight-slot corpus. The ordinary fire producer leavesCC0.
    for id in ids.into_iter().flatten() {
        set_anim_owner_object(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            id,
            Some(building_id),
            &rules,
        );
    }
    let coords: Vec<_> = ids
        .iter()
        .flatten()
        .map(|id| (*id, sim.anim(*id).unwrap().world_coord))
        .collect();
    sim.sound_events.clear_for_test();
    sim.uninit_with_rules(building_id, &rules);
    // ObjectUnInit5F6616 expires the owner first (Anim425150: owner
    // cleared, +19B set), then its Limbo call reaches Building Limbo
    // 4458E4, which UnInits each fire (Release4255D5) and nulls its slot
    // before TechnoLimbo6F6C6B releases the empty4A4 handle.
    assert!(matches!(
        sim.sound_events.as_slice().last(),
        Some(SimSoundEvent::GattlingLoopRelease { owner })
            if *owner == crate::sim::combat::gattling::gattling_sound_owner(building_id)
    ));
    assert!(
        sim.entities()
            .get(building_id)
            .unwrap()
            .damage_fires()
            .anim_ids()
            .iter()
            .all(Option::is_none)
    );
    for (id, coord) in &coords {
        let anim = sim.anim(*id).unwrap();
        assert_eq!(anim.world_coord, *coord);
        assert_eq!(anim.owner_entity, None);
        assert!(anim.runtime.inactive);
        assert_eq!(anim.damage_fire_slot(), None);
        assert!(sim.substrate.pending_delete.contains_object(id));
        assert_eq!(sim.substrate.display.layer_of(*id), None);
        assert!(sim.sound_events.iter().any(|event| matches!(event,
            SimSoundEvent::ObjectSoundReleased { owner } if *owner == *id)));
    }
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let hash = sim.state_hash();
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "building-expiry", 0);
    sim = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    sim.restore_after_snapshot_load().unwrap();
    assert_eq!(sim.state_hash(), hash);
    sim.process_pending_delete();
    assert!(sim.entities().get(building_id).is_none());
    for (id, _) in coords {
        assert!(sim.anim(id).is_none());
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn animation_display_owner_histories_match_native_and_survive_save() {
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::display_layers::DisplayLayer;
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/display_anim_owner.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 24);
    for row in rows {
        let input = &row["input"];
        let layer_name = match input["layer"].as_i64().unwrap() {
            -1 => "None",
            0 => "Underground",
            1 => "Surface",
            2 => "Ground",
            3 => "Air",
            4 => "Top",
            _ => unreachable!(),
        };
        let rules = runtime_rules(
            &format!(
                "[A]\nLayer={layer_name}\nYSortAdjust={}\n[A_NEXT]\nLayer={layer_name}\nYSortAdjust=999\n",
                input["adjust"].as_i64().unwrap()
            ),
            &[("A", 10), ("A_NEXT", 10)],
        );
        let mut sim = Simulation::with_seed(0);
        let owner_id = sim.substrate.allocate_stable_id();
        let owner_name = sim.interner.intern("HOUSE");
        let type_ref = sim.interner.intern("UNIT");
        let (mut owner, owner_hot) = GameEntity::new_at_frame_zero_for_test(
            owner_id,
            10,
            10,
            0,
            0,
            owner_name,
            Health::new(100),
            type_ref,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        owner.position.set_sub_x_for_test(SimFixed::from_num(128));
        owner.position.set_sub_y_for_test(SimFixed::from_num(128));
        owner.position.set_exact_z_leptons_for_test(Some(0));
        sim.substrate.entities.insert_pair((owner, owner_hot));
        let type_id = sim.interner.intern("A");
        let id = spawn_anim_at_world(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            runtime_descriptor(type_id, 0),
            AnimWorldCoord {
                x: 2816,
                y: 2944,
                z: 300,
            },
            None,
        )
        .unwrap();
        // Native corpus deliberately has type+340=999 and a different
        // retained instance+104. Exercise the real Next type transition.
        switch_anim_type(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            id,
            "A_NEXT",
            &rules,
            None,
            Some(&sim.houses),
        );
        assert_eq!(
            sim.anim(id).unwrap().display.y_sort_adjust,
            input["adjust"].as_i64().unwrap() as i32
        );
        sim.substrate
            .mark_anim_display(id, input["marked"].as_bool().unwrap());
        for observation in row["observations"].as_array().unwrap() {
            match observation["op"].as_str().unwrap() {
                "submit" => submit_anim_display(
                    &mut sim.substrate,
                    &sim.interner,
                    sim.map.resolved_terrain.as_ref(),
                    id,
                    &rules,
                ),
                "attach" => {
                    assert!(set_anim_owner_object(
                        &mut sim.substrate,
                        &sim.interner,
                        &mut sim.terrain_objects,
                        sim.map.resolved_terrain.as_ref(),
                        id,
                        Some(owner_id),
                        &rules
                    ));
                }
                "detach" => {
                    assert!(set_anim_owner_object(
                        &mut sim.substrate,
                        &sim.interner,
                        &mut sim.terrain_objects,
                        sim.map.resolved_terrain.as_ref(),
                        id,
                        None,
                        &rules
                    ));
                }
                "move_owner" => {
                    let owner = sim.substrate.entities.get_mut(owner_id).unwrap();
                    owner.position.set_rx_for_test(3000 / 256);
                    owner.position.set_ry_for_test(3100 / 256);
                    owner
                        .position
                        .set_sub_x_for_test(SimFixed::from_num(3000 % 256));
                    owner
                        .position
                        .set_sub_y_for_test(SimFixed::from_num(3100 % 256));
                    owner.position.set_exact_z_leptons_for_test(Some(700));
                }
                "expire" => {
                    assert!(anim_pointer_expired(
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &mut sim.interner,
                        &sim.building_upgrade_art_names,
                        &mut sim.terrain_objects,
                        &sim.ore_growth_config,
                        &mut sim.ore_growth_state,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        &mut sim.fog,
                        &mut sim.lifecycle_test_events,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.waves,
                        &mut sim.expiry_listeners,
                        &mut sim.map.resolved_terrain,
                        &sim.map.shared_cell_dummy,
                        &mut sim.map.overlay_grid,
                        &mut sim.map.smudge_grid,
                        &mut sim.dirty_cells,
                        &sim.power_states,
                        &mut sim.alpha_shapes,
                        id,
                        owner_id,
                        crate::rules::ruleset::RuleSet::empty_for_test()
                    ));
                }
                other => panic!("unexpected {other}"),
            }
            let expected = &observation["state"];
            let anim = sim.anim(id).unwrap();
            let coord = |key: &str| AnimWorldCoord {
                x: expected[key][0].as_i64().unwrap() as i32,
                y: expected[key][1].as_i64().unwrap() as i32,
                z: expected[key][2].as_i64().unwrap() as i32,
            };
            assert_eq!(
                anim.world_coord,
                coord("stored"),
                "{}: {observation}",
                input["name"]
            );
            assert_eq!(
                anim_absolute_coord(
                    &sim.substrate.entities,
                    &sim.substrate.anims,
                    sim.map.resolved_terrain.as_ref(),
                    id
                ),
                Some(coord("absolute"))
            );
            assert_eq!(
                anim.owner_entity.is_some(),
                expected["owner"].as_bool().unwrap()
            );
            assert_eq!(
                anim.display.marked_on_map,
                expected["marked"].as_bool().unwrap()
            );
            assert_eq!(
                anim.runtime.inactive,
                expected["detached"].as_bool().unwrap()
            );
            assert_eq!(
                anim_display_sort_key(anim, &sim.substrate.entities),
                expected["y_sort"].as_i64().unwrap() as i32
            );
            let queried = expected["queried_layer"].as_i64().unwrap();
            let queried = u8::try_from(queried)
                .ok()
                .and_then(DisplayLayer::from_index);
            assert_eq!(
                anim_display_layer(
                    &sim.substrate.anims,
                    &sim.substrate.entities,
                    &sim.interner,
                    sim.map.resolved_terrain.as_ref(),
                    id,
                    &rules,
                ),
                queried
            );
            for layer in 0..5 {
                let expected_ids = if expected["layers"][layer] == 0 {
                    vec![]
                } else {
                    vec![id]
                };
                assert_eq!(
                    sim.substrate
                        .display
                        .members(DisplayLayer::from_index(layer as u8).unwrap()),
                    expected_ids
                );
            }
            let bytes = GameSnapshot::save(&sim, 0, 0, "anim-display", 0);
            let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
            restored.restore_after_snapshot_load().unwrap();
            assert_eq!(
                restored.state_hash(),
                sim.state_hash(),
                "{}: save {observation}",
                input["name"]
            );
            sim = restored;
        }
        destroy_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            id,
            &rules,
        );
        assert_eq!(sim.substrate.display.layer_of(id), None);
        sim.process_pending_delete();
        assert!(sim.anim(id).is_none());
    }
}

fn damage_fire_fixture(can_be_occupied: bool) -> (Simulation, RuleSet, u64) {
    damage_fire_fixture_with_strength(can_be_occupied, 100)
}

fn damage_fire_fixture_with_strength(
    can_be_occupied: bool,
    strength: i32,
) -> (Simulation, RuleSet, u64) {
    damage_fire_fixture_with_offsets(
        can_be_occupied,
        strength,
        "DamageFireOffset0=-24,-1\nDamageFireOffset1=64,36\n",
    )
}

/// `offsets` are TESTART's `DamageFireOffsetN=` lines.
fn damage_fire_fixture_with_offsets(
    can_be_occupied: bool,
    strength: i32,
    offsets: &str,
) -> (Simulation, RuleSet, u64) {
    let rules_ini = IniFile::from_str(&format!(
        "[BuildingTypes]\n0=TESTBLD\n\n\
         [TESTBLD]\nStrength={strength}\nImage=TESTART\nCanBeOccupied={}\n\n\
         [General]\nDamageFireTypes=FIRE01,FIRE02,FIRE03\n\n\
         [AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n",
        if can_be_occupied { "yes" } else { "no" },
    ));
    let art_ini = IniFile::from_str(&format!(
        "[TESTART]\nFoundation=4x4\n{offsets}\n\
         [FIRE01]\nRate=450\nLoopCount=-1\nStartSound=BuildingFireBig\n\n\
         [FIRE02]\nRate=450\nLoopCount=-1\nStartSound=BuildingFireMed\n\n\
         [FIRE03]\nRate=450\nLoopCount=-1\nStartSound=BuildingFireSmall\n",
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
        .expect("damage-fire rules and ART");
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("FIRE01", 30);
    art.bind_anim_frame_count_for_test("FIRE02", 64);
    art.bind_anim_frame_count_for_test("FIRE03", 30);
    rules.install_art_fixture(art);

    let mut sim = Simulation::new();
    let owner = sim.interner.intern("A");
    let type_ref = sim.interner.intern("TESTBLD");
    for name in ["FIRE01", "FIRE02", "FIRE03"] {
        sim.interner.intern(name);
    }
    let id = sim.substrate.allocate_stable_id();
    let (mut building, building_hot) = GameEntity::new_at_frame_zero_for_test(
        id,
        10,
        10,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    building
        .seldom
        .type_facts
        .set_foundation_for_test("4x4".to_string().into());
    sim.substrate.entities.insert_pair((building, building_hot));
    sim.reveal(id);
    (sim, rules, id)
}

/// Each `art_text` section is an AnimType, so the ordered Rules processor
/// reads its fixed-ART Type references (`Next=`, `TrailerAnim=`, ...) as
/// in production.
fn runtime_rules(art_text: &str, frame_counts: &[(&str, i32)]) -> RuleSet {
    let art_ini = IniFile::from_str(art_text);
    let animations: String = art_ini
        .section_names()
        .iter()
        .enumerate()
        .map(|(index, name)| format!("{index}={name}\n"))
        .collect();
    // SOUNDMD knows every sound the art names.
    let sounds: Vec<&str> = art_ini
        .section_names()
        .iter()
        .filter_map(|name| art_ini.section(name))
        .flat_map(|section| {
            ["StartSound", "Report", "StopSound", "DetachedReport"]
                .map(|key| section.get_for_test(key))
        })
        .flatten()
        .collect();
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(&format!(
            "[General]\nDamageFireTypes=\n\n[AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n\n\
             [Animations]\n{animations}"
        )),
        &art_ini,
        &sounds,
    )
    .unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    for &(name, frames) in frame_counts {
        art.bind_anim_frame_count_for_test(name, frames);
    }
    rules.install_art_fixture(art);
    rules
}

fn runtime_descriptor(type_name: InternedId, delay: u16) -> AnimClassSpawnDescriptor {
    AnimClassSpawnDescriptor {
        type_name,
        rx: 0,
        ry: 0,
        sub_x: crate::util::fixed_math::SIM_ZERO,
        sub_y: crate::util::fixed_math::SIM_ZERO,
        z: 0,
        delay,
        loop_count: 1,
        draw_flags: TRAILER_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        use_cell_drawer: false,
        terrain_attached: false,
        draw_runtime: AnimDrawRuntime::default(),
        owner: None,
    }
}

/// A presentation anim draws where gamemd's Display would hold it as an
/// ordinary anim: on Ground by its GetYSort key (Anim422BC0, inserted
/// by Ground551A90) among the members, not after all of them.
#[test]
fn a_ground_presentation_anim_sorts_among_the_ground_members() {
    use crate::sim::world::display_layers::DisplayLayer;
    let rules = runtime_rules("[PUFF]\nEnd=8\nLayer=Ground\n", &[("PUFF", 8)]);
    let zero = crate::util::fixed_math::SIM_ZERO;
    let mut sim = Simulation::new();
    present_effect_anims(&mut sim.effect_anims);
    let type_id = sim.interner.intern("PUFF");
    let near = spawn_combat_explosion_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        type_id,
        1,
        1,
        zero,
        zero,
        0,
        0,
    )
    .unwrap();
    let far = spawn_combat_explosion_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        type_id,
        10,
        10,
        zero,
        zero,
        0,
        0,
    )
    .unwrap();
    // X+Y 2000 lies between the kept anims' cells 1,1 and 10,10.
    let point = crate::sim::projectile::ProjectileCoord::new(1000, 1000, 0);
    let packet = crate::sim::combat::detonation_anim::placed_effect(type_id, point);
    crate::sim::world::damage_consequences::admit_explosion_effect(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.houses,
        &sim.effect_anims,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        packet,
    );
    let (puff, layer) = presentation_anims(&sim.substrate.anims).next().unwrap();
    assert_eq!(layer, DisplayLayer::GROUND);
    let mut order = Vec::new();
    sim.fill_picture_draw_order(Some(&rules), &mut order);
    let ground: Vec<_> = order
        .iter()
        .filter(|row| row.layer == DisplayLayer::GROUND)
        .map(|row| row.id)
        .collect();
    assert_eq!(ground, [near, puff, far]);
}

#[test]
fn gsi_13_04_draw_and_terrain_attachment_state_roundtrip_and_hash() {
    let rules = runtime_rules("[DRAW]\nRate=900\nEnd=1\n", &[("DRAW", 1)]);
    let mut sim = Simulation::new();
    let mut descriptor = runtime_descriptor(sim.interner.intern("DRAW"), 0);
    descriptor.draw_runtime = AnimDrawRuntime {
        hidden: false,
        special_hidden: true,
        translucency_ramp: 6,
        forced_translucent: true,
        kratos_translucent: false,
    };
    descriptor.use_cell_drawer = true;
    descriptor.terrain_attached = true;
    let draw_runtime = descriptor.draw_runtime;
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        descriptor,
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().draw_runtime, draw_runtime);

    let serialized = crate::util::save_codec::serialize(&sim.substrate.anims).unwrap();
    let restored: AnimStore = crate::util::save_codec::deserialize(&serialized).unwrap();
    assert_eq!(restored.get(id).unwrap().draw_runtime, draw_runtime);
    assert!(restored.get(id).unwrap().use_cell_drawer);
    assert!(restored.get(id).unwrap().terrain_attached);

    let before = sim.state_hash();
    sim.substrate.anims.get_mut(id).unwrap().terrain_attached = false;
    assert_ne!(sim.state_hash(), before);
}

/// The store saves as the former derived newtype `AnimStore(map)` (the
/// touch log is never saved), and every mutable hand-out is noted for the
/// pointer-expiry listener index.
#[test]
fn anim_store_saves_as_before_and_notes_every_hand_out() {
    #[derive(Serialize)]
    #[serde(rename = "AnimStore")]
    struct Former<'a>(&'a BTreeMap<AnimId, AnimObject>);
    let rules = runtime_rules("[DRAW]\nRate=900\nEnd=1\n", &[("DRAW", 1)]);
    let mut sim = Simulation::new();
    let descriptor = runtime_descriptor(sim.interner.intern("DRAW"), 0);
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        descriptor,
    )
    .unwrap();
    let store = &mut sim.substrate.anims;
    let as_btree: BTreeMap<AnimId, AnimObject> =
        store.iter().map(|(&id, a)| (id, a.clone())).collect();
    let former = Former(&as_btree);
    assert_eq!(
        crate::util::save_codec::serialize(&*store).unwrap(),
        crate::util::save_codec::serialize(&former).unwrap()
    );
    assert_eq!(
        serde_json::to_string(&*store).unwrap(),
        serde_json::to_string(&former).unwrap()
    );
    let bytes = crate::util::save_codec::serialize(&*store).unwrap();
    let restored: AnimStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        crate::util::save_codec::serialize(&restored).unwrap(),
        bytes
    );

    // Nothing has been derived from a fresh store yet.
    assert_eq!(store.take_touched(), Touched::All);
    assert!(store.get(id).is_some());
    assert_eq!(store.take_touched(), Touched::Ids(Vec::new()));
    store.get_mut(id).unwrap().z_adjust += 1;
    let removed = store.remove(id).unwrap();
    store.insert(removed);
    assert_eq!(store.take_touched(), Touched::Ids(vec![id]));
    assert_eq!(store.clone().take_touched(), Touched::All);
    store.restore_building_links([(id, (7, 0))]);
    assert_eq!(store.get(id).unwrap().building_slot(), Some((7, 0)));
    assert_eq!(store.take_touched(), Touched::All);
    assert_eq!(store.take_looks(), Touched::All);
    store.restore_building_links([]);
    assert_eq!(store.get(id).unwrap().building_slot(), None);
    assert_eq!(store.take_touched(), Touched::All);
    assert_eq!(store.take_looks(), Touched::All);
}

/// `AnimClass::AnimClass @ 0x00421EA0`'s `RandomRate=` pick and `Bouncer=`
/// launch (`tools/spatial_oracle/anim_bouncer_launch.py`, the whole
/// constructor executed): the rate draw, the three velocity draws and
/// Init's three, state for state, and the body's position, velocity,
/// elasticity, gravity and clamp bits. `RandomRate=` goes through the
/// production reader; the oracle writes the three doubles into the type
/// directly, so they are set exactly (`ReadDouble` would round them
/// through `%f`; the stock values are integers either way).
#[test]
fn bouncer_launch_matches_the_original() {
    let golden: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/anim_bouncer_launch.json",
    ))
    .unwrap();
    let rows = golden["ctor"].as_array().unwrap();
    assert!(rows.len() >= 150);
    let mut assigned_identity_rows = 0;
    for row in rows {
        let input = &row["input"];
        let rate = input["random_rate"]
            .as_array()
            .map(|pair| format!("RandomRate={},{}\n", pair[0], pair[1]))
            .unwrap_or_default();
        let art = ArtRegistry::from_ini(&IniFile::from_str(&format!("[T]\nBouncer=yes\n{rate}")));
        let mut config = art.anim_runtime_config("T").unwrap().clone();
        let exact = |key: &str| NativeF64Bits::from_bits(input[key].as_f64().unwrap().to_bits());
        config.elasticity = exact("elasticity");
        config.max_xy_vel = exact("max_xy");
        config.min_z_vel = exact("min_z");
        let coord = input["coord"].as_array().unwrap();
        let at = |i: usize| coord[i].as_i64().unwrap() as i32;
        let mut rng = crate::sim::rng::SimRng::new(input["seed"].as_u64().unwrap());
        assert_eq!(
            rng.native_state_hex(),
            row["rng_before"].as_str().unwrap(),
            "{input}"
        );
        let draws = anim_constructor_draws(
            &config,
            AnimWorldCoord {
                x: at(0),
                y: at(1),
                z: at(2),
            },
            &mut rng,
        )
        .unwrap();
        assert_eq!(
            rng.native_state_hex(),
            row["rng_after"].as_str().unwrap(),
            "{input}"
        );
        let rate_pick = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["site"] == "0x004221F5")
            .map(|event| event["result"].as_u64().unwrap() as u16);
        assert_eq!(draws.random_rate, rate_pick, "{input}");
        let body = draws.bounce.expect("a Bouncer= type launches");
        let native = &row["bounce"];
        let bits = |key: &str, i: usize| native[key][i].as_u64().unwrap() as u32;
        for axis in 0..3 {
            assert_eq!(
                body.position()[axis].bits(),
                bits("position_bits", axis),
                "{input}"
            );
            assert_eq!(
                body.velocity()[axis].bits(),
                bits("velocity_bits", axis),
                "{input}"
            );
        }
        assert_eq!(
            body.elasticity().bits(),
            native["elasticity_bits"].as_u64().unwrap(),
            "{input}"
        );
        assert_eq!(
            body.gravity().bits(),
            native["gravity_bits"].as_u64().unwrap(),
            "{input}"
        );
        assert_eq!(
            body.angular_velocity_magnitude().bits(),
            native["clamp_bits"].as_u64().unwrap(),
            "{input}"
        );
        // Exercise the assigned-identity constructor through the real ART
        // reader wherever its %f conversion preserves the supplied native
        // doubles. The body above was compared to the executed constructor,
        // so the former fresh-load/live-slot entry must retain that same
        // body and full RNG state, rather than taking only RandomRate.
        if ["elasticity", "max_xy", "min_z"].iter().all(|key| {
            let value = input[*key].as_f64().unwrap();
            f64::from(value as f32) == value
        }) {
            assigned_identity_rows += 1;
            let rules = runtime_rules(
                &format!(
                    "[T]\nBouncer=yes\n{rate}Elasticity={}\nMaxXYVel={}\nMinZVel={}\nEnd=2\n",
                    input["elasticity"], input["max_xy"], input["min_z"],
                ),
                &[("T", 2)],
            );
            let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap());
            let type_id = sim.interner.intern("T");
            let native_id = next_native_runtime_id(&mut sim.native_unique_ids);
            let id = spawn_anim_at_world_with_constructor(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                &rules,
                runtime_descriptor(type_id, 0),
                AnimWorldCoord {
                    x: at(0),
                    y: at(1),
                    z: at(2),
                },
                AnimConstructorInput::AssignedIdentity(native_id),
                None,
            )
            .unwrap();
            assert_eq!(
                sim.scenario_rng.native_state_hex(),
                row["rng_after"].as_str().unwrap(),
                "{input}: assigned-identity constructor draws"
            );
            let anim = sim.anim(id).unwrap();
            assert_eq!(anim.native_unique_id, native_id);
            assert_eq!(
                sim.native_unique_ids.as_ref().unwrap().current_raw() as i32,
                native_id
            );
            assert_eq!(
                anim.bounce,
                Some(body),
                "{input}: assigned-identity native body"
            );
        }
    }
    assert_eq!(assigned_identity_rows, 134);
}

/// Original full Anim421EA0 constructor controls, with a supplied genuine
/// Random2Class state that makes one of the Z/Y/X draws INT_MIN. Shared
/// abs_before_modulo must retain the native CDQ/XOR/SUB-before-IDIV sign.
/// Frame count 2 is a declared fixture binding; no image/render claim.
#[test]
fn bouncer_launch_int_min_axes_match_the_original() {
    let golden: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/anim_bouncer_launch_intmin.json",
    ))
    .unwrap();
    let rows = golden["ctor"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for row in rows {
        let input = &row["input"];
        let name = input["type"].as_str().unwrap();
        let rate = &input["random_rate"];
        let rules = runtime_rules(
            &format!(
                "[{name}]\nBouncer=yes\nRandomRate={},{}\nElasticity={}\nMaxXYVel={}\nMinZVel={}\nEnd=2\n",
                rate[0], rate[1], input["elasticity"], input["max_xy"], input["min_z"],
            ),
            &[(name, 2)],
        );
        let mut sim = Simulation::with_seed(0);
        // The recorded seed describes native setup, not this constrained
        // boundary. Import every logical RNG field without reseeding it.
        sim.scenario_rng = crate::sim::rng::SimRng::from_native_state_hex_for_test(
            row["rng_before"].as_str().unwrap(),
        );
        let type_id = sim.interner.intern(name);
        let native_id = next_native_runtime_id(&mut sim.native_unique_ids);
        let at = |axis: usize| input["coord"][axis].as_i64().unwrap() as i32;
        let (id, raw) = crate::sim::rng::trace_draws(|| {
            spawn_anim_at_world_with_constructor(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                &rules,
                runtime_descriptor(type_id, 0),
                AnimWorldCoord {
                    x: at(0),
                    y: at(1),
                    z: at(2),
                },
                AnimConstructorInput::AssignedIdentity(native_id),
                None,
            )
            .unwrap()
        });
        let actual_raw: Vec<u32> = raw
            .iter()
            .map(|draw| draw["value"].as_u64().unwrap() as u32)
            .collect();
        let native_raw: Vec<u32> = row["raw_draws"]
            .as_array()
            .unwrap()
            .iter()
            .map(|draw| draw.as_u64().unwrap() as u32)
            .collect();
        assert_eq!(actual_raw, native_raw, "{input}: all raw words in order");
        assert_eq!(
            raw.len() as u64,
            row["raw_draw_count"].as_u64().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            row["rng_after"].as_str().unwrap(),
            "{input}"
        );

        let velocity_draws: Vec<u32> = row["velocity_draws"]
            .as_array()
            .unwrap()
            .iter()
            .map(|draw| draw.as_i64().unwrap() as i32 as u32)
            .collect();
        assert_eq!(
            &actual_raw[..3],
            velocity_draws.as_slice(),
            "{input}: Z,Y,X first"
        );
        let exceptional_draw = match input["name"].as_str().unwrap() {
            "int_min_z" => 0,
            "int_min_y" => 1,
            "int_min_x" => 2,
            name => panic!("unexpected axis control {name}"),
        };
        assert_eq!(actual_raw[exceptional_draw], i32::MIN as u32, "{input}");
        assert_eq!(
            velocity_draws
                .iter()
                .filter(|&&word| word == i32::MIN as u32)
                .count(),
            1
        );
        let request_sites: Vec<_> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|event| event["site"].as_str())
            .collect();
        assert_eq!(
            request_sites,
            [
                "0x004221F5",
                "0x00422552",
                "0x00422564",
                "0x00422579",
                "0x00439857",
                "0x00439875",
                "0x00439897"
            ],
            "{input}"
        );

        let anim = sim.anim(id).unwrap();
        assert_eq!(anim.native_unique_id, native_id);
        let body = anim.bounce.expect("Bouncer=yes must construct its body");
        // Every stored field, including both quaternions, is compared to
        // the whole original constructor rather than a second launch port.
        let actual = serde_json::json!({
            "elasticity_bits": body.elasticity().bits(),
            "gravity_bits": body.gravity().bits(),
            "clamp_bits": body.angular_velocity_magnitude().bits(),
            "position_bits": body.position().map(|v| v.bits()),
            "velocity_bits": body.velocity().map(|v| v.bits()),
            "orientation_bits": body.orientation().map(|v| v.bits()),
            "rotation_bits": body.rotation().map(|v| v.bits()),
        });
        assert_eq!(actual, row["bounce"], "{input}: whole native Bounce state");
    }
}

#[test]
fn destroy_releases_report_before_optional_stop_sound_once() {
    let rules = runtime_rules(
        "[A]\nReport=StartCue\nStopSound=EndCue\nEnd=2\nLoopCount=1\n",
        &[("A", 2)],
    );
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("A");
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
    )
    .unwrap();
    let world = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.map.resolved_terrain.as_ref(),
        id,
    )
    .unwrap();
    let stop = sim.interner.intern("ENDCUE");
    sim.sound_events.clear_for_test();
    destroy_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        &rules,
    );
    destroy_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        &rules,
    );
    // Original4255D5 releases +1A0 before425618 plays the optional
    // StopSound. Repeated queued Destroy cannot stop the released cue.
    assert!(matches!(sim.sound_events.as_slice(), [
        SimSoundEvent::ObjectSoundReleased { owner },
        SimSoundEvent::AnimationStopped { anim_id, stop_sound_id: Some(sound), world: at },
    ] if *owner == id && *anim_id == id && *sound == stop && *at == world));
    // UnInit4255B0/UnInit5F65F0 retire the receiver without changing19B.
    // The retained physical identity cannot be revealed before the drain.
    assert!(!sim.anim(id).unwrap().runtime.inactive);
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![id]);
    assert!(sim.anim(id).is_some() && !sim.in_logic_vector(id));
    assert_eq!(sim.display_layers().layer_of(id), None);
    assert!(!sim.reveal_anim(id, &rules, true));
    sim.process_pending_delete();
    assert!(sim.anim(id).is_none());
}

#[test]
fn anim_store_slots_scheduler_and_hash_roundtrip() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .health_mut_for_test(building_id)
        .unwrap()
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
        Some(&sim.houses),
    );
    assert!(sim.substrate.pending_delete.is_empty());
    // Native in-scenario load restarts Scenario RNG from Seed0; isolate
    // AnimStore/scheduler persistence on that same post-load cursor.
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let expected_hash = sim.state_hash();
    let expected_order = sim.live_object_order_snapshot();
    let bytes = crate::util::save_codec::serialize(&sim).expect("serialize sim with AnimStore");
    let mut restored: Simulation =
        crate::util::save_codec::deserialize(&bytes).expect("deserialize AnimStore");
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.live_object_order_snapshot(), expected_order);
    assert_eq!(restored.state_hash(), expected_hash);
    assert!(restored.sound_events.is_empty());
    let fires = |sim: &Simulation| {
        *sim.entities()
            .get(building_id)
            .unwrap()
            .damage_fires()
            .anim_ids()
    };
    let ids = fires(&restored);
    assert_eq!(ids, fires(&sim));
    assert!(ids.iter().any(Option::is_some));
    for (slot, id) in ids.into_iter().enumerate() {
        let Some(id) = id else { continue };
        let anim = restored.anim(id).unwrap();
        assert_eq!(anim.damage_fire_slot(), Some((building_id, slot as u8)));
        assert_eq!(anim.building_slot(), None);
    }
}
