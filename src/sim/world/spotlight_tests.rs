use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::lifecycle::classify_object;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_object_admission::debug_assert_logic_membership_consistent;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_next_stable_object_id_for_test;
use crate::sim::{combat::Health, game_entity::GameEntity};

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str("[General]\nSpotlightMovementRadius=2000\nSpotlightLocationRadius=1000\nSpotlightSpeed=.015\nSpotlightAcceleration=.0025\nSpotlightAngle=.5\n[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\n[BuildingTypes]\n0=LIGHT\n[LIGHT]\nHasSpotlight=yes\nStrength=100\nFoundation=1x1\n")).unwrap()
}

/// BuildingLight Draw_It (`0x00435C44..0x00435C4C`) draws nothing while its
/// building is fogged (`+0x6E7`) on the drawing player's map.
#[test]
fn a_fogged_building_draws_no_spotlight() {
    let rules = rules();
    let mut sim = Simulation::with_seed(9);
    let p = parent(&mut sim, EntityCategory::Structure);
    construct_spotlight(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.object_placement_scope.depth(),
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.smudge_grid.as_ref(),
        sim.session.binary_frame(),
        p,
        &rules,
    );
    let id = sim
        .substrate
        .entities
        .get(p)
        .unwrap()
        .building
        .building_light
        .light()
        .unwrap();
    set_spotlight_behavior(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.spotlights,
        &sim.interner,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        id,
        2,
    );
    let (player, other) = (
        sim.interner.intern("Americans"),
        sim.interner.intern("Russians"),
    );
    assert!(
        building_spotlight(
            &sim.substrate.entities,
            &sim.substrate.spotlights,
            &sim.interner,
            &sim.fog,
            sim.map.resolved_terrain.as_ref(),
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            Some(player),
            &rules
        )
        .is_some()
    );
    sim.fog.set_object_fogged_for_test(player, p, true);
    assert!(
        building_spotlight(
            &sim.substrate.entities,
            &sim.substrate.spotlights,
            &sim.interner,
            &sim.fog,
            sim.map.resolved_terrain.as_ref(),
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            Some(player),
            &rules
        )
        .is_none()
    );
    assert!(
        building_spotlight(
            &sim.substrate.entities,
            &sim.substrate.spotlights,
            &sim.interner,
            &sim.fog,
            sim.map.resolved_terrain.as_ref(),
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            Some(other),
            &rules
        )
        .is_some()
    );
}
fn parent(sim: &mut Simulation, category: EntityCategory) -> u64 {
    parent_id(sim, category, 1)
}
fn parent_id(sim: &mut Simulation, category: EntityCategory, id: u64) -> u64 {
    let owner = sim.interner.intern("Americans");
    let ty = sim
        .interner
        .intern(if category == EntityCategory::Structure {
            "LIGHT"
        } else {
            "TANK"
        });
    let (mut e, e_hot) = GameEntity::new_at_frame_zero_for_test(
        id,
        12,
        16,
        0,
        0,
        owner,
        Health::new(100),
        ty,
        category,
        0,
        3,
        false,
    );
    e.position = crate::sim::components::Position::new(
        12,
        16,
        0,
        Some(384),
        crate::util::fixed_math::SimFixed::from_num(128),
        crate::util::fixed_math::SimFixed::ZERO,
    );
    e.building.building_light.stamp(true);
    sim.substrate.entities.insert_with_hot_for_test(e, e_hot);
    sim.substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id().max(id + 1));
    id
}
#[test]
fn original_constructor_endpoints_and_full_ai_motion_controls() {
    let corpus: &serde_json::Value =
        crate::test_fixture::json("tools/spatial_oracle/spotlight.json");
    let params = rules().general.spotlight;
    for case in corpus["constructors"].as_array().unwrap() {
        let p: [i32; 3] = serde_json::from_value(case["parent"].clone()).unwrap();
        let facing = case["facing"].as_u64().unwrap() as u16;
        assert_eq!(
            initial_endpoint(p, facing, params.location_radius),
            serde_json::from_value::<[i32; 3]>(case["endpoint"].clone()).unwrap()
        );
        assert_eq!(
            initial_endpoint(p, facing, -params.movement_radius),
            serde_json::from_value::<[i32; 3]>(case["pivot"].clone()).unwrap()
        );
    }
    let rules = rules();
    for case in corpus["motions"].as_array().unwrap() {
        let mut sim = Simulation::with_seed(19);
        // These controls execute the original game's circular light AI.
        // Use its retail-reachable Building parent: Ares intentionally gives
        // Foot parents a different fixed-facing path (1004EC10).
        let parent = parent(&mut sim, EntityCategory::Structure);
        let c = &case["constructor"];
        let endpoint = serde_json::from_value(c["endpoint"].clone()).unwrap();
        sim.substrate.spotlights.objects.insert(
            2,
            Spotlight {
                stable_id: 2,
                native_id: 10,
                coord: endpoint,
                pivot: serde_json::from_value(c["pivot"].clone()).unwrap(),
                endpoint,
                angle: NativeF64Bits::from_bits(0),
                rate: NativeF64Bits::from_bits(0),
                increasing: case["direction"].as_bool().unwrap(),
                mode: case["mode"].as_i64().unwrap() as i32,
                target: None,
                parent: Some(parent),
                alive: true,
                in_logic_vector: false,
            },
        );
        for frame in 1..=160 {
            sim.visit_spotlight(2, &rules, UninitContext::new(&rules));
            if let Some(expected) = case["states"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["frame"] == frame)
            {
                let light = sim.substrate.spotlights.get(2).unwrap();
                assert_eq!(
                    light.coord,
                    serde_json::from_value::<[i32; 3]>(expected["coord"].clone()).unwrap(),
                    "mode{} frame{frame}",
                    light.mode
                );
                assert_eq!(
                    format!("{:016x}", light.angle.bits()),
                    expected["angle_bits"].as_str().unwrap()
                );
                assert_eq!(
                    format!("{:016x}", light.rate.bits()),
                    expected["rate_bits"].as_str().unwrap()
                );
                assert_eq!(light.increasing, expected["direction"].as_bool().unwrap());
            }
        }
    }
}
#[test]
fn shared_ids_logic_snapshot_and_parent_limbo_retire_the_independent_child() {
    let rules = rules();
    let mut sim = Simulation::with_seed(9);
    let p = parent(&mut sim, EntityCategory::Structure);
    construct_spotlight(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.object_placement_scope.depth(),
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.smudge_grid.as_ref(),
        sim.session.binary_frame(),
        p,
        &rules,
    );
    let id = sim
        .substrate
        .entities
        .get(p)
        .unwrap()
        .building
        .building_light
        .light()
        .unwrap();
    assert!(id > p);
    assert_eq!(
        classify_object(
            &sim.substrate.logic,
            &sim.substrate.entities,
            &sim.substrate.anims,
            &sim.substrate.voxel_anims,
            &sim.substrate.spotlights,
            &sim.substrate.particle_systems,
            &sim.terrain_objects,
            &sim.projectiles,
            &sim.waves,
            sim.map.smudge_grid.as_ref(),
            id
        ),
        Some(super::super::substrate::ObjectKind::Spotlight)
    );
    assert!(sim.substrate.logic.as_slice().contains(&id));
    debug_assert_logic_membership_consistent(
        &sim.substrate.logic,
        &sim.substrate.entities,
        &sim.substrate.anims,
        &sim.substrate.voxel_anims,
        &sim.substrate.spotlights,
        &sim.substrate.particle_systems,
        &sim.terrain_objects,
        &sim.projectiles,
        &sim.waves,
        sim.map.smudge_grid.as_ref(),
    );
    set_spotlight_behavior(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.spotlights,
        &sim.interner,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        id,
        0x100,
    );
    let state = sim.substrate.spotlights.get(id).unwrap().clone();
    let bytes = GameSnapshot::save(&sim, 0, 0, "searchlight", 0);
    let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
    loaded.restore_after_snapshot_load().unwrap();
    assert_eq!(loaded.substrate.spotlights.get(id), Some(&state));
    debug_assert_logic_membership_consistent(
        &loaded.substrate.logic,
        &loaded.substrate.entities,
        &loaded.substrate.anims,
        &loaded.substrate.voxel_anims,
        &loaded.substrate.spotlights,
        &loaded.substrate.particle_systems,
        &loaded.terrain_objects,
        &loaded.projectiles,
        &loaded.waves,
        loaded.map.smudge_grid.as_ref(),
    );
    loaded.destroy_spotlight_for_parent(p, UninitContext::new(&rules));
    assert!(!loaded.substrate.spotlights.contains_key(id));
    assert!(!loaded.substrate.logic.as_slice().contains(&id));
    assert_eq!(
        loaded
            .substrate
            .entities
            .get(p)
            .unwrap()
            .building
            .building_light
            .light(),
        None
    );
}

#[test]
fn spotlight_cone_geometry_matches_original_before_projection() {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/spotlight.json");
    let rules = rules();
    for row in corpus["draw_geometry"].as_array().unwrap() {
        let mut sim = Simulation::with_seed(8);
        let p = parent(&mut sim, EntityCategory::Structure);
        construct_spotlight(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.object_placement_scope.depth(),
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.map.smudge_grid.as_ref(),
            sim.session.binary_frame(),
            p,
            &rules,
        );
        let id = sim
            .substrate
            .entities
            .get(p)
            .unwrap()
            .building
            .building_light
            .light()
            .unwrap();
        sim.substrate.spotlights.get_mut(id).unwrap().coord =
            serde_json::from_value(row["coord"].clone()).unwrap();
        let light = building_spotlight(
            &sim.substrate.entities,
            &sim.substrate.spotlights,
            &sim.interner,
            &sim.fog,
            sim.map.resolved_terrain.as_ref(),
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            None,
            &rules,
        )
        .expect("operational spotlight draws");
        assert_eq!(
            light.beam_origin,
            serde_json::from_value::<[i32; 3]>(row["origin"].clone()).unwrap()
        );
        assert_eq!(
            light.beam_edges,
            Some(serde_json::from_value::<[[i32; 3]; 2]>(row["edges"].clone()).unwrap())
        );
    }
}

#[test]
fn spotlight_tracking_selects_first_nearest_enemy_and_expiry_clears_the_pointer() {
    let rules = rules();
    let mut sim = Simulation::with_seed(8);
    let p = parent(&mut sim, EntityCategory::Structure);
    construct_spotlight(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.object_placement_scope.depth(),
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.smudge_grid.as_ref(),
        sim.session.binary_frame(),
        p,
        &rules,
    );
    let id = sim
        .substrate
        .entities
        .get(p)
        .unwrap()
        .building
        .building_light
        .light()
        .unwrap();
    let c = sim.substrate.spotlights.get(id).unwrap().coord;
    for (unit_id, house) in [(3, "Enemy"), (4, "Enemy"), (5, "Americans")] {
        let owner = sim.interner.intern(house);
        let ty = sim.interner.intern("TANK");
        let (mut e, e_hot) = GameEntity::new_at_frame_zero_for_test(
            unit_id,
            0,
            0,
            0,
            0,
            owner,
            Health::new(0),
            ty,
            EntityCategory::Unit,
            0,
            3,
            false,
        );
        e.position.put_location(crate::sim::components::DriveCoord {
            x: c[0],
            y: c[1],
            z: c[2],
        });
        sim.substrate.entities.insert_with_hot_for_test(e, e_hot);
        sim.substrate.occupancy.add(
            (c[0] / 256) as u16,
            (c[1] / 256) as u16,
            unit_id,
            MovementLayer::Ground,
            None,
            crate::sim::occupancy::CellListInsertion::PrependNonBuilding,
        );
    }
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 6);
    set_spotlight_behavior(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.spotlights,
        &sim.interner,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        id,
        3,
    );
    assert_eq!(sim.substrate.spotlights.get(id).unwrap().target, Some(4));
    set_spotlight_behavior(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.spotlights,
        &sim.interner,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        id,
        2,
    );
    assert_eq!(sim.substrate.spotlights.get(id).unwrap().target, Some(4));
    sim.notify_pointer_expired(4, UninitContext::new(&rules));
    assert_eq!(sim.substrate.spotlights.get(id).unwrap().target, None);
    // AI436321: a lost target goes through SetBehaviour(1); the pose stays.
    let light = sim.substrate.spotlights.get_mut(id).unwrap();
    light.mode = 3;
    light.angle = NativeF64Bits::from_bits(0x3ff0000000000000);
    let before = light.coord;
    sim.visit_spotlight(id, &rules, UninitContext::new(&rules));
    let light = sim.substrate.spotlights.get(id).unwrap();
    assert_eq!(
        (light.mode, light.angle.bits(), light.coord),
        (1, 0, before)
    );
}

/// Ares 3.0 TechnoClass_Put_1/_2 (1004EDE0, hooks 0x6F6D0E/0x6F6F20): a
/// `HasSpotlight=` vehicle gets its light when it is put on the map, and a
/// building keeps exactly one (BuildingClass_Put_DontSpawnSpotlight
/// 1004EA10, hook 0x441163).
#[test]
fn ares_spotlighted_technos_get_their_light_at_unlimbo() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nHasSpotlight=yes\n\
         [BuildingTypes]\n0=LIGHT\n[LIGHT]\nHasSpotlight=yes\nStrength=100\nFoundation=1x1\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(9);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let tank = sim
        .spawn_object("TANK", "Americans", 5, 5, 0, &rules)
        .unwrap();
    let light = sim
        .spawn_object("LIGHT", "Americans", 9, 9, 0, &rules)
        .unwrap();
    for parent in [tank, light] {
        assert!(
            sim.substrate
                .entities
                .get(parent)
                .unwrap()
                .building
                .building_light
                .light()
                .is_some(),
            "{parent}"
        );
    }
    assert_eq!(sim.substrate.spotlights.objects.len(), 2);
}

/// `SpotlightAcceleration=1e999` reads as infinity. The first sweep step
/// raises the rate to it (`0x004364AD`); the next carries the angle to
/// infinity, past half the arc, and lowers the rate to `inf - inf`, a NaN
/// that the `TEST AH,0x1` compare at `0x00436484` treats as below zero: the
/// rate resets and the sweep turns back.
#[test]
fn an_infinite_spotlight_acceleration_sweeps_as_the_masked_fpu_does() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nSpotlightAcceleration=1e999\n",
    ))
    .unwrap();
    let mut light = Spotlight {
        stable_id: 1,
        native_id: 1,
        coord: [0; 3],
        pivot: [0; 3],
        endpoint: [0; 3],
        angle: NativeF64Bits::POSITIVE_ZERO,
        rate: NativeF64Bits::POSITIVE_ZERO,
        increasing: true,
        mode: 1,
        target: None,
        parent: None,
        alive: true,
        in_logic_vector: false,
    };
    advance_angle(&mut light, rules.general.spotlight);
    assert_eq!(light.rate.bits(), f64::INFINITY.to_bits());
    advance_angle(&mut light, rules.general.spotlight);
    assert_eq!(light.angle.bits(), f64::INFINITY.to_bits());
    assert_eq!(light.rate, NativeF64Bits::POSITIVE_ZERO);
    assert!(!light.increasing);
}
