//! Anims and the objects they attach to: what construct and Attach leave in the
//! display, and the owner and attachment pointers through transfer, expiry, removal
//! and saves.

use super::*;
use crate::sim::snapshot::GameSnapshot;

/// A producer's `owner` attaches inside the constructor without Reveal's
/// own Display submit. Destroy follows the shared SetOwner(NULL) detach
/// and conceal sequence, leaving Display as those native calls do.
#[test]
fn an_owned_anim_leaves_display_as_construct_then_attach_does() {
    let rules = runtime_rules("[A]\nLayer=Ground\n", &[("A", 10)]);
    let coord = AnimWorldCoord {
        x: 2816,
        y: 2944,
        z: 0,
    };
    let scene = || {
        let mut sim = Simulation::with_seed(0);
        let house = sim.interner.intern("HOUSE");
        let unit = sim.interner.intern("UNIT");
        let ids: Vec<u64> = [(10, 10), (14, 3), (6, 9), (12, 12), (8, 15)]
            .into_iter()
            .map(|(rx, ry)| {
                let id = sim.substrate.allocate_stable_id();
                sim.substrate
                    .entities
                    .insert_pair(GameEntity::new_at_frame_zero_for_test(
                        id,
                        rx,
                        ry,
                        0,
                        0,
                        house,
                        Health::new(100),
                        unit,
                        EntityCategory::Unit,
                        0,
                        5,
                        false,
                    ));
                resubmit_entity_display_for_test(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.map.resolved_terrain,
                    id,
                );
                id
            })
            .collect();
        let type_id = sim.interner.intern("A");
        (sim, ids[3], type_id)
    };
    let layers = |sim: &Simulation| -> Vec<Vec<u64>> {
        (0..5)
            .map(|index| {
                let layer = crate::sim::world::display_layers::DisplayLayer::from_index(index);
                sim.substrate.display.members(layer.unwrap()).to_vec()
            })
            .collect()
    };

    let (mut native, owner, type_id) = scene();
    let id = spawn_anim_at_world(
        native.object_placement_scope_depth(),
        &mut native.substrate,
        &mut native.interner,
        &mut native.terrain_objects,
        &native.ore_growth_config,
        &mut native.ore_growth_state,
        &native.session,
        &mut native.scenario_rng,
        &mut native.native_unique_ids,
        &mut native.lifecycle_test_events,
        &mut native.sound_events,
        &mut native.projectiles,
        &mut native.map.resolved_terrain,
        &native.map.shared_cell_dummy,
        &mut native.map.overlay_grid,
        &mut native.map.smudge_grid,
        &mut native.dirty_cells,
        &mut native.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
        coord,
        None,
    )
    .unwrap();
    assert!(set_anim_owner_object(
        &mut native.substrate,
        &native.interner,
        &mut native.terrain_objects,
        native.map.resolved_terrain.as_ref(),
        id,
        Some(owner),
        &rules
    ));
    let (mut sim, _, _) = scene();
    let descriptor = AnimClassSpawnDescriptor {
        owner: Some(owner),
        ..runtime_descriptor(type_id, 0)
    };
    assert_eq!(
        spawn_anim_at_world(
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
            coord,
            None,
        )
        .unwrap(),
        id
    );
    assert_eq!(sim.anim(id).unwrap().owner_entity, Some(owner));
    assert_eq!(
        sim.anim(id).unwrap().world_coord,
        native.anim(id).unwrap().world_coord
    );
    assert!(sim.anim(id).unwrap().display.marked_on_map);
    assert_eq!(layers(&sim), layers(&native));

    assert!(set_anim_owner_object(
        &mut native.substrate,
        &native.interner,
        &mut native.terrain_objects,
        native.map.resolved_terrain.as_ref(),
        id,
        None,
        &rules
    ));
    destroy_anim(
        native.object_placement_scope_depth(),
        &mut native.substrate,
        &mut native.interner,
        &native.building_upgrade_art_names,
        &mut native.terrain_objects,
        &native.ore_growth_config,
        &mut native.ore_growth_state,
        &native.session,
        &mut native.scenario_rng,
        &mut native.native_unique_ids,
        &mut native.fog,
        &mut native.lifecycle_test_events,
        &mut native.sound_events,
        &mut native.projectiles,
        &mut native.waves,
        &mut native.expiry_listeners,
        &mut native.map.resolved_terrain,
        &native.map.shared_cell_dummy,
        &mut native.map.overlay_grid,
        &mut native.map.smudge_grid,
        &mut native.dirty_cells,
        &native.power_states,
        &mut native.alpha_shapes,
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
    assert_eq!(
        sim.anim(id).unwrap().world_coord,
        native.anim(id).unwrap().world_coord
    );
    assert_eq!(sim.anim(id).unwrap().owner_entity, None);
    assert_eq!(layers(&sim), layers(&native));
    assert_eq!(sim.substrate.display.layer_of(id), None);
}

/// Techno710443..71044E clears the matching retained animation pointer,
/// leaving Unit deployment state for the mission's next visit.
#[test]
fn deployment_attachment_expiry_clears_only_the_matching_pointer() {
    for detach_with_coords in [false, true] {
        let rules = runtime_rules("[DEPLOY]\nEnd=3\n", &[("DEPLOY", 3)]);
        let mut sim = Simulation::new();
        let owner_id = 100;
        let owner = sim.interner.intern("Americans");
        let type_ref = sim.interner.intern("UNIT");
        let (mut entity, entity_hot) = GameEntity::new_at_frame_zero_for_test(
            owner_id,
            10,
            10,
            0,
            0,
            owner,
            Health::new(100),
            type_ref,
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        entity.set_unit_simple_deploy_for_test(false, true, false);
        sim.substrate.entities.insert_pair((entity, entity_hot));
        let type_id = sim.interner.intern("DEPLOY");
        let other = spawn_anim_object(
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
        let retained = spawn_anim_object(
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
        for id in [other, retained] {
            set_anim_owner_object(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                id,
                Some(owner_id),
                &rules,
            );
        }
        sim.substrate
            .entities
            .get_mut(owner_id)
            .unwrap()
            .retain_deploy_anim(retained);
        for (id, expected) in [(other, Some(retained)), (retained, None)] {
            if detach_with_coords {
                assert_eq!(
                    detach_anim_from_owner(
                        &mut sim.substrate,
                        &sim.interner,
                        &mut sim.terrain_objects,
                        sim.map.resolved_terrain.as_ref(),
                        id,
                        &rules
                    ),
                    Some(owner_id)
                );
            } else {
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
                    &rules
                ));
            }
            assert_eq!(sim.anim(id).unwrap().owner_entity, None);
            let entity = sim.substrate.entities.get(owner_id).unwrap();
            assert_eq!(entity.deploy_anim(), expected);
            assert!(entity.unit_deploying());
            assert!(!entity.is_fully_deployed());
        }
    }
}

/// SetOwnerObject424B50, destructor4228E0 and PointerExpired425150 have
/// distinct effects on the retained Object+84 byte and owner+60 links.
#[test]
fn attached_animation_transfer_and_expiry_preserve_shared_owner_state() {
    let rules = runtime_rules("[A]\nEnd=3\n", &[("A", 3)]);
    let mut sim = Simulation::new();
    sim.interner = crate::sim::intern::test_interner();
    for owner in [100, 101] {
        sim.substrate
            .entities
            .insert(GameEntity::test_default(owner, "UNIT", "Americans", 10, 10));
    }
    let type_id = sim.interner.intern("A");
    let first = spawn_anim_object(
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
    let second = spawn_anim_object(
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
    for anim in [first, second] {
        assert!(set_anim_owner_object(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            anim,
            Some(100),
            &rules
        ));
    }
    // The native scan includes an inactive Anim while its CC still names
    // this owner; filtering to Logic/Display/live entries clears too early.
    sim.substrate
        .anims
        .get_mut(second)
        .unwrap()
        .runtime
        .inactive = true;
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        first,
        Some(101),
        &rules
    ));
    assert!(sim.substrate.entities.get(100).unwrap().is_parachuted());
    assert!(sim.substrate.entities.get(101).unwrap().is_parachuted());

    scalar_delete_anim(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.fog,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.expiry_listeners,
        &mut sim.alpha_shapes,
        second,
    );
    assert!(sim.anim(second).is_none());
    assert!(!sim.substrate.entities.get(100).unwrap().is_parachuted());
    sim.substrate
        .entities
        .hold_parachute_animation(101, first)
        .unwrap();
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
        first,
        101,
        &rules
    ));
    assert_eq!(sim.anim(first).unwrap().owner_entity, None);
    let owner = sim.substrate.entities.get(101).unwrap();
    assert_eq!(
        owner.parachute_animation(),
        None,
        "owner+60 ran before unlink"
    );
    assert!(owner.is_parachuted(), "PointerExpired retains Object+84");
    scalar_delete_anim(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.fog,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.expiry_listeners,
        &mut sim.alpha_shapes,
        first,
    );
    assert!(sim.anim(first).is_none());
    assert!(
        sim.substrate.entities.get(101).unwrap().is_parachuted(),
        "a later destructor cannot reconstruct the already-cleared owner"
    );

    // GameEntity serde is the production snapshot payload. Preserve the
    // orphaned raw flag, then let ObjectAI consume it in a subsequent fall.
    let cap = rules.general.parachute_max_fall_rate;
    let owner = sim.substrate.entities.get_mut(101).unwrap();
    owner.set_fall_rate_for_test(cap);
    let bytes = serde_json::to_vec(owner).unwrap();
    let mut restored: GameEntity = serde_json::from_slice(&bytes).unwrap();
    restored.position.put_z(512);
    restored.begin_bomb_fall();
    *sim.substrate.entities.get_mut(101).unwrap() = restored;
    let status = sim.substrate.entities.status_mut_for_test(101).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(false);
    sim.object_ai_fall(101, &rules, None, &mut FrameEffects::default())
        .unwrap();
    let owner = sim.substrate.entities.get(101).unwrap();
    assert!(owner.is_parachuted());
    assert_eq!(owner.parachute_animation(), None);
    assert_eq!(
        owner.fall_rate(),
        cap,
        "restored raw flag still selects canopy cap"
    );
}

/// The owners' counts answer SetOwnerObject424B79's and the destructor
/// 42291A's Anim array scan through each owner write, a load, and a
/// removal of an Anim that still names its owner.
#[test]
fn the_last_anim_naming_an_owner_releases_it_through_writes_loads_and_removals() {
    let rules = runtime_rules("[A]\nEnd=3\n", &[("A", 3)]);
    let mut sim = Simulation::new();
    sim.interner = crate::sim::intern::test_interner();
    for owner in [100, 101] {
        sim.substrate
            .entities
            .insert(GameEntity::test_default(owner, "UNIT", "Americans", 10, 10));
    }
    let type_id = sim.interner.intern("A");
    let [a, b, c] = [0; 3].map(|_| {
        spawn_anim_object(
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
        .unwrap()
    });
    for (anim, owner) in [(a, 100), (b, 100), (c, 101)] {
        assert!(set_anim_owner_object(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            anim,
            Some(owner),
            &rules
        ));
    }
    let parachuted =
        |sim: &Simulation, owner| sim.substrate.entities.get(owner).unwrap().is_parachuted();
    sim.substrate.anims = crate::util::save_codec::deserialize(
        &crate::util::save_codec::serialize(&sim.substrate.anims).unwrap(),
    )
    .unwrap();
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        a,
        Some(101),
        &rules
    ));
    assert!(parachuted(&sim, 100), "the loaded b still names 100");
    // PointerExpired's bare CC clear leaves b no longer naming 100.
    assert_eq!(sim.substrate.release_anim_owner_reference(b), Some(100));
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        c,
        Some(100),
        &rules
    ));
    assert!(parachuted(&sim, 101), "a still names 101");
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        c,
        None,
        &rules
    ));
    assert!(!parachuted(&sim, 100), "c was the last Anim naming 100");
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        b,
        Some(101),
        &rules
    ));
    assert!(sim.substrate.anims.remove(b).is_some());
    scalar_delete_anim(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.fog,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.expiry_listeners,
        &mut sim.alpha_shapes,
        a,
    );
    assert!(
        !parachuted(&sim, 101),
        "a was the last stored Anim naming 101"
    );
}

#[test]
fn deployment_attachment_retirement_without_rules_keeps_absolute_sound_position() {
    let rules = runtime_rules("[DEPLOY]\nEnd=3\nStopSound=DeployDone\n", &[("DEPLOY", 3)]);
    let mut sim = Simulation::new();
    let owner_id = 100;
    let mut entity = GameEntity::test_default(owner_id, "UNIT", "Americans", 10, 10);
    entity.set_owner_for_test(sim.interner.intern("Americans"));
    entity.set_type_ref_for_test(sim.interner.intern("UNIT"));
    sim.substrate.entities.insert(entity);
    let type_id = sim.interner.intern("DEPLOY");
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
    set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        id,
        Some(owner_id),
        &rules,
    );
    let entity = sim.substrate.entities.get_mut(owner_id).unwrap();
    entity.retain_deploy_anim(id);
    entity.position.set_rx_for_test(entity.position.rx() + 1);
    let absolute = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.map.resolved_terrain.as_ref(),
        id,
    )
    .unwrap();
    assert_ne!(sim.anim(id).unwrap().world_coord, absolute);

    destroy_anim_with_context(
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
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );

    let anim = sim.anim(id).unwrap();
    assert_eq!(anim.world_coord, absolute);
    assert_eq!(anim.owner_entity, None);
    assert_eq!(
        sim.substrate.entities.get(owner_id).unwrap().deploy_anim(),
        None
    );
    assert!(sim.substrate.pending_delete.contains_object(&id));
    assert!(sim.sound_events.iter().any(|event| matches!(event,
        SimSoundEvent::AnimationStopped { anim_id, world, .. }
            if *anim_id == id && *world == absolute
    )));
}

#[test]
fn native_anim_boundary_and_reset_vectors() {
    let golden: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/anim_oracle/boundary.json")).unwrap();
    let rules = runtime_rules("[TEST]\nEnd=64\n", &[("TEST", 64)]);
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("TEST");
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
    let template = sim.anim(id).unwrap().clone();
    let mut config = rules.art().anim_runtime_config("TEST").unwrap().clone();
    let rows = golden["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 13_312);
    for row in rows {
        let name = row[0].as_str().unwrap();
        let bounds = golden["bounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|bounds| bounds[0].as_str() == Some(name))
            .unwrap();
        let mut anim = template.clone();
        config.start = bounds[1].as_i64().unwrap() as i32;
        config.loop_start = bounds[2].as_i64().unwrap() as i32;
        anim.effective_loop_end = bounds[3].as_i64().unwrap() as i32;
        anim.effective_end = bounds[4].as_i64().unwrap() as i32;
        anim.runtime.loop_remaining = row[1].as_u64().unwrap() as u8;
        anim.runtime.current_frame = row[2].as_i64().unwrap() as i32;
        config.shadow = row[3].as_u64().unwrap() != 0;
        config.reverse = row[4].as_u64().unwrap() != 0;
        anim.runtime.constructor_reverse = row[5].as_u64().unwrap() != 0;
        config.ping_pong = row[6].as_u64().unwrap() != 0;
        anim.runtime.frame_step = row[7].as_i64().unwrap() as i32;
        let expected = match row[8].as_str().unwrap() {
            "continue" => AnimBoundary::Continue,
            "bounce" => AnimBoundary::Bounce,
            "boundary_loop" => AnimBoundary::Loop,
            "boundary_terminal" => AnimBoundary::Complete,
            other => panic!("unknown native decision {other}"),
        };
        assert_eq!(advance_anim_boundary(&mut anim, &config), expected, "{row}");
        assert_eq!(
            anim.runtime.frame_step,
            row[9].as_i64().unwrap() as i32,
            "{row}"
        );
        assert_eq!(
            anim.runtime.loop_remaining,
            row[10].as_u64().unwrap() as u8,
            "{row}"
        );
        assert_eq!(
            anim.runtime.current_frame,
            row[11].as_i64().unwrap() as i32,
            "{row}"
        );
    }
}

#[test]
fn combat_anim_shadow_endpoint_retires_in_runtime_and_survives_restore() {
    use crate::sim::runtime::{SimResources, SimRuntime};
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::TickLane;

    fn run(restore: bool) -> Vec<u64> {
        // Explicit ART override on the existing combat producer. Bounds
        // match native stock_FDHD rows; Rate=900/Normalized=no selects one
        // frame per visit for this fixture. This is not a claim that retail
        // NAMISL is produced by combat or that its Building host is bound.
        let rules = runtime_rules(
            "[TWLT036]\nStart=16\nLoopStart=0\nLoopEnd=32\nEnd=31\nShadow=yes\nRate=900\nNormalized=no\n\n\
             [NEIGHBOR]\nEnd=64\nLoopCount=-1\nRate=900\nNormalized=no\n",
            &[("TWLT036", 64), ("NEIGHBOR", 64)],
        );
        // Native load resets Scenario RNG to seed zero. Keep this fixture
        // on that stream so endpoint continuation is comparable across load.
        let mut sim = Simulation::with_seed(0);
        sim.session
            .set_map_name_for_test("anim-boundary".to_string());
        let explosion_type = sim.interner.intern("TWLT036");
        let neighbor_type = sim.interner.intern("NEIGHBOR");
        let explosion = spawn_combat_explosion_anim(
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
            explosion_type,
            7,
            9,
            crate::util::fixed_math::SIM_ZERO,
            crate::util::fixed_math::SIM_ZERO,
            0,
            0,
        )
        .unwrap();
        let neighbor = spawn_combat_explosion_anim(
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
            neighbor_type,
            7,
            9,
            crate::util::fixed_math::SIM_ZERO,
            crate::util::fixed_math::SIM_ZERO,
            0,
            0,
        )
        .unwrap();
        assert_eq!(sim.live_object_order_snapshot(), vec![explosion, neighbor]);
        assert_eq!(sim.anim(explosion).unwrap().runtime.rate_reload, 1);
        let mut resources = SimResources::empty();
        resources.rules = rules;
        let mut runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(resources),
        };
        let mut hashes = Vec::new();
        for frame in 0..=17 {
            assert_eq!(runtime.simulation.session.binary_frame(), frame);
            if restore && frame == 8 {
                assert_eq!(
                    rng_state(
                        &runtime.simulation.scenario_rng,
                        &runtime.simulation.main_rng,
                        &runtime.simulation.mapgen_rng
                    )
                    .scenario,
                    Simulation::with_seed(0).rng_state().scenario,
                    "endpoint fixture has consumed no Scenario RNG"
                );
                let before = runtime.simulation.state_hash();
                let rules_hash = runtime.resources.rules.simulation_config_hash();
                let bytes = GameSnapshot::save_validated(
                    &runtime.simulation,
                    0x1234,
                    rules_hash,
                    "Anim boundary fixture",
                    0,
                );
                let mut restored =
                    GameSnapshot::load_validated(&bytes, 0x1234, rules_hash, "anim-boundary")
                        .expect("valid live Anim snapshot")
                        .sim;
                restored
                    .restore_after_snapshot_load()
                    .expect("live Anim references restore");
                retain_process_state_for_load(
                    &mut restored.substrate.raw_cell_occupation,
                    &mut restored.session,
                    &mut restored.main_rng,
                    &mut restored.mapgen_rng,
                    &mut restored.map.resolved_terrain,
                    &mut restored.map.shared_cell_dummy,
                    crate::sim::world::SnapshotProcessState::Live(&runtime.simulation),
                );
                assert_eq!(
                    rng_state(
                        &restored.scenario_rng,
                        &restored.main_rng,
                        &restored.mapgen_rng
                    ),
                    rng_state(
                        &runtime.simulation.scenario_rng,
                        &runtime.simulation.main_rng,
                        &runtime.simulation.mapgen_rng
                    )
                );
                runtime.replace_simulation(restored);
                assert_eq!(runtime.simulation.state_hash(), before);
            }
            let output = runtime
                .advance_frame(
                    &[],
                    67,
                    TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("fixture frame must complete");
            assert!(output.tick.frame_committed);
            if frame < 16 {
                assert_eq!(
                    runtime
                        .simulation
                        .anim(explosion)
                        .unwrap()
                        .runtime
                        .current_frame,
                    frame as i32
                );
                assert_eq!(
                    runtime.simulation.live_object_order_snapshot(),
                    vec![explosion, neighbor]
                );
            } else {
                // Native golden stock_FDHD, loop1, stage16, Shadow1,
                // reverse0/constructor_reverse0/pingpong0 is terminal.
                // The actual live-vector pass removes the first object;
                // its shifted neighbor is skipped until the next pass.
                assert!(runtime.simulation.anim(explosion).is_none());
                assert_eq!(
                    runtime.simulation.live_object_order_snapshot(),
                    vec![neighbor]
                );
            }
            let neighbor_stage = if frame < 16 { frame } else { frame - 1 };
            assert_eq!(
                runtime
                    .simulation
                    .anim(neighbor)
                    .unwrap()
                    .runtime
                    .current_frame,
                neighbor_stage as i32
            );
            hashes.push(runtime.simulation.state_hash());
        }
        hashes
    }
    assert_eq!(run(false), run(true));
}

// ---- Phobos AttachedAnimPosition and Layer.UseObjectLayer ----

fn phobos_attach_scene(
    anim_props: &str,
    phobos: bool,
) -> (Simulation, RuleSet, u64, crate::sim::intern::InternedId) {
    let mut rules = runtime_rules(&format!("[A]\nLayer=Top\n{anim_props}"), &[("A", 8)]);
    rules.set_phobos_for_test(phobos);
    let mut sim = Simulation::with_seed(0);
    let house = sim.interner.intern("HOUSE");
    let unit = sim.interner.intern("UNIT");
    let id = sim.substrate.allocate_stable_id();
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            id,
            12,
            12,
            0,
            0,
            house,
            Health::new(100),
            unit,
            EntityCategory::Unit,
            0,
            5,
            false,
        ));
    resubmit_entity_display_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.map.resolved_terrain,
        id,
    );
    let type_id = sim.interner.intern("A");
    (sim, rules, id, type_id)
}

fn phobos_spawn_attached_anim(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: u64,
    type_id: crate::sim::intern::InternedId,
    coord: AnimWorldCoord,
) -> AnimId {
    spawn_anim_at_world(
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
            owner: Some(owner),
            ..runtime_descriptor(type_id, 0)
        },
        coord,
        Some(&sim.houses),
    )
    .unwrap()
}

#[test]
fn phobos_attached_anim_position_default_center_ground_and_detach() {
    use crate::rules::art_data::AttachedAnimPosition;
    let coord = AnimWorldCoord {
        x: 2816,
        y: 2944,
        z: 500,
    };
    let (mut sim, rules, owner, type_id) =
        phobos_attach_scene("AttachedAnimPosition=default\n", true);
    let terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
    sim.install_resolved_terrain_for_new_map(terrain);
    let anim = phobos_spawn_attached_anim(&mut sim, &rules, owner, type_id, coord);
    let owner_coord = {
        let (entity, status) = sim.substrate.entities.get_with_status(owner).unwrap();
        crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    assert_eq!(
        sim.anim(anim).unwrap().phobos_attached_position,
        AttachedAnimPosition::Default
    );
    assert_eq!(
        anim_world_coords(
            sim.anim(anim).unwrap(),
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref()
        ),
        coord,
        "Default keeps the stock owner-relative location"
    );
    assert_eq!(
        sim.anim(anim).unwrap().world_coord.x,
        coord.x - owner_coord.x
    );

    for (position, expected) in [
        (AttachedAnimPosition::Center, AttachedAnimPosition::Center),
        (AttachedAnimPosition::Ground, AttachedAnimPosition::Ground),
    ] {
        let text = if expected == AttachedAnimPosition::Center {
            "center"
        } else {
            "ground"
        };
        let (mut sim, rules, owner, type_id) =
            phobos_attach_scene(&format!("AttachedAnimPosition={text}\n"), true);
        let terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
        sim.install_resolved_terrain_for_new_map(terrain);
        // Give the unit's cell a raised floor (level 4 = 4 * 104 leptons) so
        // ground pinning differs from the owner's elevated coordinate.
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(12, 12)
            .unwrap()
            .level = 4;
        sim.substrate
            .entities
            .get_mut(owner)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(500));
        let anim = phobos_spawn_attached_anim(&mut sim, &rules, owner, type_id, coord);
        let (owner_entity, status) = sim.substrate.entities.get_with_status(owner).unwrap();
        let owner_coord = crate::sim::movement::ground_pose::object_get_coords(
            owner_entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        assert_eq!(
            owner_coord.z, 500,
            "owner coordinate keeps its exact height"
        );
        let world = anim_world_coords(
            sim.anim(anim).unwrap(),
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
        );
        assert_eq!(sim.anim(anim).unwrap().phobos_attached_position, position);
        assert_eq!(
            sim.anim(anim).unwrap().world_coord,
            AnimWorldCoord { x: 0, y: 0, z: 0 }
        );
        assert_eq!(world.x, owner_coord.x);
        assert_eq!(world.y, owner_coord.y);
        // Independent expected values: Center keeps the owner's 500-lepton
        // height, while Ground pins to the level-4 floor (4 * 104 = 416).
        let expected_z = if expected == AttachedAnimPosition::Ground {
            4 * 104
        } else {
            500
        };
        assert_eq!(world.z, expected_z);
        // Detaching converts the attached coordinate to the absolute visual
        // center and resets the cached position.
        assert!(set_anim_owner_object(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            anim,
            None,
            &rules,
        ));
        assert_eq!(
            sim.anim(anim).unwrap().phobos_attached_position,
            AttachedAnimPosition::Default
        );
        let detached = anim_world_coords(
            sim.anim(anim).unwrap(),
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
        );
        assert_eq!((detached.x, detached.y), (owner_coord.x, owner_coord.y));
        assert_eq!(detached.z, expected_z);
    }

    // Phobos off ignores AttachedAnimPosition=center.
    let (mut sim, rules, owner, type_id) =
        phobos_attach_scene("AttachedAnimPosition=center\n", false);
    let anim = phobos_spawn_attached_anim(&mut sim, &rules, owner, type_id, coord);
    assert_eq!(
        sim.anim(anim).unwrap().phobos_attached_position,
        AttachedAnimPosition::Default
    );
    assert_eq!(
        sim.anim(anim).unwrap().world_coord.x,
        coord.x
            - crate::sim::movement::ground_pose::object_get_coords(
                sim.substrate.entities.get(owner).unwrap(),
                false,
                sim.map.resolved_terrain.as_ref(),
            )
            .x
    );
}

#[test]
fn phobos_attached_anim_position_building_and_terrain_use_owner_coords_and_floor() {
    let coord = AnimWorldCoord {
        x: 2816,
        y: 2944,
        z: 500,
    };
    for is_ground in [false, true] {
        let text = if is_ground { "ground" } else { "center" };

        // BuildingClass::GetCoords is the foundation center: a 4x4 at cell
        // (12,12) has its logical origin at the cell center (3200,3200) and
        // its center at 3200 + 384 = 3584 (cell 14 boundary). Its own floor at
        // cell (12,12) is level 4 (416), while cell (14,14) is level 6 (624),
        // so Center and Ground have independent Z expectations.
        let mut rules = runtime_rules(
            &format!("[A]\nLayer=Top\nAttachedAnimPosition={text}\n"),
            &[("A", 8)],
        );
        rules.set_phobos_for_test(true);
        let mut sim = Simulation::with_seed(0);
        let house = sim.interner.intern("HOUSE");
        let building_type = sim.interner.intern("BLD");
        let building = sim.substrate.allocate_stable_id();
        let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
            building,
            12,
            12,
            0,
            0,
            house,
            Health::new(100),
            building_type,
            EntityCategory::Structure,
            0,
            5,
            false,
        );
        entity
            .seldom
            .type_facts
            .set_foundation_for_test("4x4".to_string().into());
        sim.substrate.entities.insert_pair((entity, hot));
        let terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
        sim.install_resolved_terrain_for_new_map(terrain);
        {
            let grid = sim.map.resolved_terrain.as_mut().unwrap();
            grid.cell_mut_for_test(12, 12).unwrap().level = 4;
            grid.cell_mut_for_test(14, 14).unwrap().level = 6;
        }
        resubmit_entity_display_for_test(
            &mut sim.substrate,
            &sim.interner,
            &sim.map.resolved_terrain,
            building,
        );
        let type_id = sim.interner.intern("A");
        let anim = phobos_spawn_attached_anim(&mut sim, &rules, building, type_id, coord);
        let world = anim_world_coords(
            sim.anim(anim).unwrap(),
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
        );
        assert_eq!((world.x, world.y), (3584, 3584), "building {text}");
        assert_eq!(
            world.z,
            if is_ground { 6 * 104 } else { 4 * 104 },
            "building {text}"
        );

        // TerrainObjectState::for_test centers a tree at cell (12,12) with
        // its constructor Z=0; raising the cell to level 4 afterwards leaves
        // Center at 0 and pins Ground to the level-4 floor (416).
        let mut rules = runtime_rules(
            &format!("[A]\nLayer=Top\nAttachedAnimPosition={text}\n"),
            &[("A", 8)],
        );
        rules.set_phobos_for_test(true);
        let mut sim = Simulation::with_seed(0);
        let terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
        sim.install_resolved_terrain_for_new_map(terrain);
        let tree_type = sim.interner.intern("TREE");
        let tree = sim.substrate.allocate_stable_id();
        sim.terrain_objects.insert_constructed(
            crate::sim::terrain_object::TerrainObjectState::for_test(tree, tree_type, 12, 12),
            false,
        );
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(12, 12)
            .unwrap()
            .level = 4;
        let type_id = sim.interner.intern("A");
        let anim = phobos_spawn_attached_anim(&mut sim, &rules, tree, type_id, coord);
        let world = anim_world_coords(
            sim.anim(anim).unwrap(),
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
        );
        assert_eq!((world.x, world.y), (3200, 3200), "terrain {text}");
        assert_eq!(
            world.z,
            if is_ground { 4 * 104 } else { 0 },
            "terrain {text}"
        );
    }
}

#[test]
fn phobos_layer_use_object_layer_selects_owner_type_or_ground_layer() {
    use crate::sim::world::display_layers::DisplayLayer;
    let coord = AnimWorldCoord {
        x: 2816,
        y: 2944,
        z: 0,
    };
    for (prop, expected) in [
        ("Layer.UseObjectLayer=yes\n", DisplayLayer::AIR),
        ("Layer.UseObjectLayer=no\n", DisplayLayer::TOP),
        ("", DisplayLayer::GROUND),
    ] {
        let (mut sim, rules, owner, type_id) = phobos_attach_scene(prop, true);
        sim.substrate.entities.get_mut(owner).unwrap().locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Rocket,
            ),
        );
        let anim = phobos_spawn_attached_anim(&mut sim, &rules, owner, type_id, coord);
        let layer = anim_display_layer(
            &sim.substrate.anims,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            anim,
            &rules,
        );
        assert_eq!(layer, Some(expected), "{prop:?}");
    }
}

#[test]
fn phobos_attached_anim_layers_refresh_only_at_has_parachute_wrapper_submit() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::world::display_layers::DisplayLayer;
    let (mut sim, rules, owner, type_id) = phobos_attach_scene(
        "Layer.UseObjectLayer=yes\nAttachedAnimPosition=ground\n",
        true,
    );
    let terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
    sim.install_resolved_terrain_for_new_map(terrain);
    {
        let entity = sim.substrate.entities.get_mut(owner).unwrap();
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));
        entity.position.set_exact_z_leptons_for_test(Some(2000));
    }
    assert!(
        crate::sim::movement::parachute_descent::begin_parachute_descent(
            &mut sim.substrate.entities,
            owner,
            2000
        )
    );
    sim.substrate
        .entities
        .get_mut(owner)
        .unwrap()
        .set_fall_rate_for_test(-3000);
    sim.substrate
        .entities
        .status_mut_for_test(owner)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    let coord = AnimWorldCoord {
        x: 2816,
        y: 2944,
        z: 2000,
    };
    let anim = phobos_spawn_attached_anim(&mut sim, &rules, owner, type_id, coord);
    crate::sim::anim_class::submit_anim_display(
        &mut sim.substrate,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        anim,
        &rules,
    );
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::TOP),
        "the Fly owner starts airborne"
    );
    sim.object_ai_fall(owner, &rules, None, &mut FrameEffects::default())
        .unwrap();
    assert_eq!(
        sim.substrate.display.layer_of(owner),
        Some(DisplayLayer::GROUND),
        "the owner has landed"
    );
    // Landing is an ObjectClass::AI path, not a Phobos Jumpjet/Fly
    // DisplayClass::Submit wrapper call site; ordinary display submission
    // leaves the attached anim's layer alone.
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::TOP),
        "ordinary landing/display submit must not refresh attached anims"
    );
    sim.resubmit_entity_display_for_test(owner);
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::TOP),
        "ordinary resubmit does not refresh attached anim layers"
    );

    // The Jumpjet/Fly DisplayClass::Submit wrappers refresh attached layers
    // only while Object+84 HasParachute is set.
    sim.complete_jumpjet_display_process_for_test(owner, DisplayLayer::AIR, &rules);
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::GROUND),
        "Fly submit with HasParachute refreshes Layer.UseObjectLayer"
    );

    // Put the owner back on the airborne layer and clear HasParachute; the
    // submit helper must leave the stale attached layer untouched.
    sim.substrate
        .entities
        .get_mut(owner)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(2000));
    sim.resubmit_entity_display_for_test(owner);
    assert_eq!(
        sim.substrate.display.layer_of(owner),
        Some(DisplayLayer::TOP)
    );
    sim.substrate
        .entities
        .get_mut(owner)
        .unwrap()
        .set_attached_anim_flag(false);
    sim.complete_jumpjet_display_process_for_test(owner, DisplayLayer::GROUND, &rules);
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::GROUND),
        "without HasParachute the wrapper refreshes nothing"
    );

    // With Phobos off the same callsite never refreshes attached anims.
    let (mut off, off_rules, off_owner, off_type) = phobos_attach_scene(
        "Layer.UseObjectLayer=yes\nAttachedAnimPosition=ground\n",
        false,
    );
    let terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
    off.install_resolved_terrain_for_new_map(terrain);
    let off_anim = phobos_spawn_attached_anim(&mut off, &off_rules, off_owner, off_type, coord);
    crate::sim::anim_class::submit_anim_display(
        &mut off.substrate,
        &off.interner,
        off.map.resolved_terrain.as_ref(),
        off_anim,
        &off_rules,
    );
    let stale = off.substrate.display.layer_of(off_anim);
    Simulation::submit_entity_display_with_attached_anim_layers(
        &off.interner,
        &mut off.substrate,
        &off.map.resolved_terrain,
        off_owner,
        &off_rules,
    );
    assert_eq!(
        off.substrate.display.layer_of(off_anim),
        stale,
        "Phobos off keeps the stock submit path"
    );
}

fn visit_anim_at(sim: &mut Simulation, rules: &RuleSet, id: AnimId, frame: u32) {
    sim.session_mut_for_test().set_binary_frame_for_test(frame);
    let mut effects = crate::sim::world::FrameEffects::default();
    sim.visit_anim(id, rules, None, &mut effects).unwrap();
}

fn phobos_spawn_unattached_display_anim(
    sim: &mut Simulation,
    rules: &RuleSet,
    type_id: crate::sim::intern::InternedId,
    coord: AnimWorldCoord,
) -> AnimId {
    spawn_anim_at_world(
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
        runtime_descriptor(type_id, 0),
        coord,
        Some(&sim.houses),
    )
    .unwrap()
}

#[test]
fn phobos_attached_anim_next_and_firing_type_switches_wait_for_has_parachute_wrapper() {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::world::display_layers::DisplayLayer;
    let coord = AnimWorldCoord {
        x: 2816,
        y: 2944,
        z: 0,
    };

    // Next= switch: A is Layer Top, B uses the owner's AIR layer. The owner
    // is a Rocket mover, not a Jumpjet/Fly mover, so Next= must not refresh
    // the attached layer behind the Phobos HasParachute wrapper gate.
    let art = IniFile::from_str(
        "[A]\nLayer.UseObjectLayer=no\nLayer=Top\nNext=B\nRate=100\nLoopCount=1\n\
         [B]\nLayer.UseObjectLayer=yes\nRate=100\nLoopCount=-1\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nPhobos=yes\n[Animations]\n0=A\n1=B\n\
             [VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=100\n",
        ),
        &art,
    )
    .unwrap();
    rules.set_phobos_for_test(true);
    let mut art_registry = ArtRegistry::from_ini(&art);
    art_registry.bind_anim_frame_count_for_test("A", 8);
    art_registry.bind_anim_frame_count_for_test("B", 8);
    rules.install_art_fixture(art_registry);
    let mut sim = Simulation::with_seed(0);
    let house = sim.interner.intern("HOUSE");
    let unit = sim.interner.intern("UNIT");
    let owner = sim.substrate.allocate_stable_id();
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            owner,
            12,
            12,
            0,
            0,
            house,
            Health::new(100),
            unit,
            EntityCategory::Unit,
            0,
            5,
            false,
        ));
    sim.substrate.entities.get_mut(owner).unwrap().locomotor =
        Some(LocomotorState::for_test_kind(LocomotorKind::Rocket));
    resubmit_entity_display_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.map.resolved_terrain,
        owner,
    );
    assert_eq!(
        sim.substrate.display.layer_of(owner),
        Some(DisplayLayer::AIR),
        "Rocket owner is on AIR"
    );
    let type_a = sim.interner.intern("A");
    let anim = phobos_spawn_attached_anim(&mut sim, &rules, owner, type_a, coord);
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::TOP)
    );
    let before_order = sim.substrate.display.submission_order(anim);
    let before_unshared = sim.substrate.display.unshared_order();
    let before_draw = sim.display_draw_order(Some(&rules));
    let mut switched = false;
    for step in 1..=20 {
        visit_anim_at(&mut sim, &rules, anim, step * 1000);
        let current = sim.anim(anim).expect("anim survives Next");
        if sim.interner.resolve(current.type_id) == "B" {
            switched = true;
            break;
        }
    }
    assert!(switched, "Next= switches the type");
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::TOP),
        "Next= must not refresh an attached anim outside the HasParachute wrapper"
    );
    assert_eq!(sim.substrate.display.submission_order(anim), before_order);
    assert_eq!(sim.substrate.display.unshared_order(), before_unshared);
    assert_eq!(
        sim.display_draw_order(Some(&rules)),
        before_draw,
        "the attached display entry keeps its position after Next="
    );

    // The Jumpjet/Fly DisplayClass::Submit wrapper still refreshes the
    // attached layer once HasParachute is set.
    sim.substrate
        .entities
        .get_mut(owner)
        .unwrap()
        .set_attached_anim_flag(true);
    sim.complete_jumpjet_display_process_for_test(owner, DisplayLayer::GROUND, &rules);
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::AIR),
        "the HasParachute wrapper refreshes Layer.UseObjectLayer"
    );

    // Firing-anim type switch: the weapon has two facing buckets, A Top and B
    // UseObjectLayer=yes. The owner stays on Ground, so the attached anim
    // waits for the HasParachute wrapper here too.
    let art = IniFile::from_str(
        "[A]\nLayer.UseObjectLayer=no\nLayer=Top\nRate=100\nLoopCount=-1\n\
         [B]\nLayer.UseObjectLayer=yes\nRate=100\nLoopCount=-1\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nPhobos=yes\n[Animations]\n0=A\n1=B\n\
             [WeaponTypes]\n0=W\n[W]\nAnim=A,A,B,A,A,A,A,A\nDamage=0\nROF=10\nRange=5\n\
             [VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=100\nPrimary=W\n",
        ),
        &art,
    )
    .unwrap();
    rules.set_phobos_for_test(true);
    let mut art_registry = ArtRegistry::from_ini(&art);
    art_registry.bind_anim_frame_count_for_test("A", 8);
    art_registry.bind_anim_frame_count_for_test("B", 8);
    rules.install_art_fixture(art_registry);
    let expected_anim = vec![
        "A".to_string(),
        "A".to_string(),
        "B".to_string(),
        "A".to_string(),
        "A".to_string(),
        "A".to_string(),
        "A".to_string(),
        "A".to_string(),
    ];
    assert_eq!(rules.weapon("W").expect("W weapon").anim, expected_anim);
    let mut sim = Simulation::with_seed(0);
    let house = sim.interner.intern("HOUSE");
    let unit = sim.interner.intern("UNIT");
    let owner = sim.substrate.allocate_stable_id();
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            owner,
            12,
            12,
            0,
            0,
            house,
            Health::new(100),
            unit,
            EntityCategory::Unit,
            0,
            5,
            false,
        ));
    resubmit_entity_display_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.map.resolved_terrain,
        owner,
    );
    assert_eq!(
        sim.substrate.display.layer_of(owner),
        Some(DisplayLayer::GROUND)
    );
    let type_a = sim.interner.intern("A");
    let anim = phobos_spawn_attached_anim(&mut sim, &rules, owner, type_a, coord);
    let weapon = sim.interner.intern("W");
    sim.substrate
        .anims
        .get_mut(anim)
        .unwrap()
        .track_firing_anim(weapon, 0, 0);
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::TOP)
    );
    let before_order = sim.substrate.display.submission_order(anim);
    let before_unshared = sim.substrate.display.unshared_order();
    let before_draw = sim.display_draw_order(Some(&rules));
    sim.substrate
        .entities
        .body_facing_mut_for_test(owner)
        .unwrap()
        .set(0x2000, 100);
    assert_eq!(
        sim.substrate
            .entities
            .get_with_hot(owner)
            .unwrap()
            .1
            .body_facing()
            .current(100),
        0x2000,
        "owner facing changed"
    );
    assert_eq!(sim.anim(anim).unwrap().owner_entity, Some(owner));
    assert_eq!(
        sim.interner.weapon_type(weapon, &rules).unwrap().anim,
        expected_anim
    );
    visit_anim_at(&mut sim, &rules, anim, 100);
    assert_eq!(
        sim.interner.resolve(sim.anim(anim).unwrap().type_id),
        "B",
        "facing change selects the second weapon.Anim bucket"
    );
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::TOP),
        "a firing-anim type switch must not refresh an attached layer itself"
    );
    assert_eq!(sim.substrate.display.submission_order(anim), before_order);
    assert_eq!(sim.substrate.display.unshared_order(), before_unshared);
    assert_eq!(
        sim.display_draw_order(Some(&rules)),
        before_draw,
        "the firing-anim switch keeps the attached display position"
    );
    sim.substrate
        .entities
        .get_mut(owner)
        .unwrap()
        .set_attached_anim_flag(true);
    sim.complete_jumpjet_display_process_for_test(owner, DisplayLayer::TOP, &rules);
    assert_eq!(
        sim.substrate.display.layer_of(anim),
        Some(DisplayLayer::GROUND),
        "the HasParachute wrapper refreshes the firing anim's new layer"
    );
}

#[test]
fn unattached_anim_next_updates_display_only_when_the_layer_changes() {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::display_layers::DisplayLayer;
    let art = IniFile::from_str(
        "[A]\nLayer=Top\nNext=B\nRate=100\nLoopCount=1\n\
         [B]\nLayer=Top\nRate=100\nLoopCount=-1\n\
         [C]\nLayer=Top\nNext=D\nRate=100\nLoopCount=1\n\
         [D]\nLayer=Air\nRate=100\nLoopCount=-1\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[General]\nPhobos=yes\n[Animations]\n0=A\n1=B\n2=C\n3=D\n"),
        &art,
    )
    .unwrap();
    rules.set_phobos_for_test(true);
    let mut art_registry = ArtRegistry::from_ini(&art);
    for name in ["A", "B", "C", "D"] {
        art_registry.bind_anim_frame_count_for_test(name, 8);
    }
    rules.install_art_fixture(art_registry);
    let mut sim = Simulation::with_seed(0);
    let coord = AnimWorldCoord {
        x: 2816,
        y: 2944,
        z: 0,
    };
    let type_a = sim.interner.intern("A");
    let first = phobos_spawn_unattached_display_anim(&mut sim, &rules, type_a, coord);
    let second = phobos_spawn_unattached_display_anim(
        &mut sim,
        &rules,
        type_a,
        AnimWorldCoord {
            x: coord.x + 32,
            ..coord
        },
    );
    assert_eq!(
        sim.substrate.display.layer_of(first),
        Some(DisplayLayer::TOP)
    );
    assert_eq!(
        sim.substrate.display.layer_of(second),
        Some(DisplayLayer::TOP)
    );
    let first_order = sim.substrate.display.submission_order(first).unwrap();
    let second_order = sim.substrate.display.submission_order(second).unwrap();
    assert!(second_order > first_order, "second anim submits later");
    let unshared = sim.substrate.display.unshared_order();
    let draw = sim.display_draw_order(Some(&rules));
    let mut switched = false;
    for step in 1..=20 {
        visit_anim_at(&mut sim, &rules, second, step * 1000);
        if sim.interner.resolve(sim.anim(second).unwrap().type_id) == "B" {
            switched = true;
            break;
        }
    }
    assert!(switched, "Next= switches A to B");
    assert_eq!(
        sim.substrate.display.layer_of(second),
        Some(DisplayLayer::TOP),
        "B stays on the anim's Top layer"
    );
    assert_eq!(
        sim.substrate.display.submission_order(second),
        Some(second_order),
        "an unchanged layer must not reorder the same-layer entry"
    );
    assert_eq!(
        sim.substrate.display.submission_order(first),
        Some(first_order)
    );
    assert_eq!(
        sim.substrate.display.unshared_order(),
        unshared,
        "an unchanged layer must not advance the submission counter"
    );
    assert_eq!(
        sim.display_draw_order(Some(&rules)),
        draw,
        "an unchanged layer must not reorder the picture"
    );

    let type_c = sim.interner.intern("C");
    let moved = phobos_spawn_unattached_display_anim(&mut sim, &rules, type_c, coord);
    assert_eq!(
        sim.substrate.display.layer_of(moved),
        Some(DisplayLayer::TOP)
    );
    let old_order = sim.substrate.display.submission_order(moved).unwrap();
    let mut switched = false;
    for step in 1..=20 {
        visit_anim_at(&mut sim, &rules, moved, 100_000 + step * 1000);
        if sim.interner.resolve(sim.anim(moved).unwrap().type_id) == "D" {
            switched = true;
            break;
        }
    }
    assert!(switched, "Next= switches C to D");
    assert_eq!(
        sim.substrate.display.layer_of(moved),
        Some(DisplayLayer::AIR),
        "a changed layer still updates the display entry"
    );
    assert!(
        sim.substrate.display.submission_order(moved).unwrap() > old_order,
        "moving to another layer takes a fresh submission place"
    );
}

#[test]
fn phobos_load_normalizes_attachment_position_multiplier_and_stale_invoker() {
    use crate::rules::art_data::AttachedAnimPosition;
    use crate::util::native_x87::NativeF64Bits;
    let coord = AnimWorldCoord {
        x: 2816,
        y: 2944,
        z: 500,
    };
    let terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
    let (mut sim, rules, owner, type_id) =
        phobos_attach_scene("AttachedAnimPosition=ground\n", true);
    sim.install_resolved_terrain_for_new_map(terrain.clone());
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(64, 64));
    let anim = phobos_spawn_attached_anim(&mut sim, &rules, owner, type_id, coord);
    assert_eq!(
        sim.anim(anim).unwrap().phobos_attached_position,
        AttachedAnimPosition::Ground
    );
    let house = sim.substrate.entities.get(owner).unwrap().owner();
    let half = NativeF64Bits::from_bits(0.5_f64.to_bits());
    {
        let saved = sim.substrate.anims.get_mut(anim).unwrap();
        // Simulate a save whose cached position/multiplier are stale or from
        // an older field default.
        saved.phobos_attached_position = AttachedAnimPosition::Default;
        saved.phobos_firepower_mult = half;
    }
    sim.substrate
        .set_anim_invoker(anim, Some(999_999), Some(house));
    let bytes = GameSnapshot::save(&sim, 0, rules.simulation_config_hash(), "phobos attach", 0);

    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    restored.rebuild_caches_after_load(terrain.clone(), Default::default(), &rules);
    restored
        .restore_map_authority_after_snapshot_load(&rules, rules.overlay_registry(), None)
        .unwrap();
    let loaded = restored.anim(anim).unwrap();
    assert_eq!(
        loaded.phobos_attached_position,
        AttachedAnimPosition::Ground,
        "Phobos derives AttachedAnimPosition from the current type on load"
    );
    assert_eq!(
        loaded.phobos_firepower_mult, half,
        "Phobos saves and restores the cached FirepowerMult"
    );
    assert_eq!(
        loaded.invoker(),
        None,
        "a saved invoker absent from the entity table is cleared on load"
    );
    assert_eq!(
        loaded.invoker_house(),
        Some(house),
        "cached InvokerHouse survives invoker invalidation"
    );

    let mut off_rules = rules.clone();
    off_rules.set_phobos_for_test(false);
    let mut restored_off = GameSnapshot::load(&bytes).unwrap().sim;
    restored_off.restore_after_snapshot_load().unwrap();
    restored_off.rebuild_caches_after_load(terrain, Default::default(), &off_rules);
    restored_off
        .restore_map_authority_after_snapshot_load(&off_rules, off_rules.overlay_registry(), None)
        .unwrap();
    let loaded_off = restored_off.anim(anim).unwrap();
    assert_eq!(
        loaded_off.phobos_attached_position,
        AttachedAnimPosition::Default,
        "with Phobos off no saved non-default attachment mode survives"
    );
    assert_eq!(
        loaded_off.phobos_firepower_mult,
        NativeF64Bits::ONE,
        "with Phobos off the saved firepower multiplier resets to 1.0"
    );
}
