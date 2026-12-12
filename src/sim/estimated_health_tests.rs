use crate::sim::estimated_health::EstimatedHealth;
use crate::map::entities::EntityCategory;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::Simulation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_logic_order_for_test;

#[test]
fn recovery_matches_original_techno_ai_instructions() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/estimated_health.json",
    ))
    .unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 546);
    for row in rows {
        let mut estimated = EstimatedHealth::from_raw(row["estimated"].as_i64().unwrap() as i32);
        estimated.recover(
            row["actual"].as_i64().unwrap() as i32,
            row["frame"].as_u64().unwrap() as u32,
        );
        assert_eq!(
            estimated.get(),
            row["result"].as_i64().unwrap() as i32,
            "{row}"
        );
    }
}

#[test]
fn actual_object_ai_recovers_each_category_on_binary_frame_mask() {
    for category in [
        EntityCategory::Unit,
        EntityCategory::Infantry,
        EntityCategory::Aircraft,
        EntityCategory::Structure,
    ] {
        let mut sim = Simulation::new();
        let mut entity = GameEntity::test_default(1, "ESTIMATE", "Americans", 2, 2);
        entity.set_category_for_test(category);
        sim.test_parts_mut().substrate.entities.insert(entity);
        sim.test_parts_mut()
            .substrate
            .entities
            .health_mut_for_test(1)
            .unwrap()
            .set_for_test(100);
        sim.test_parts_mut()
            .substrate
            .entities
            .status_mut_for_test(1)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        *sim.test_parts_mut().substrate
            .entities
            .estimated_health_mut_for_test(1)
            .unwrap() = EstimatedHealth::from_raw(-100);
        *sim.test_parts_mut().interner = crate::sim::intern::test_interner();
        { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); set_logic_order_for_test(
            __tp.substrate,
            __tp.terrain_objects,
            __tp.projectiles,
            __tp.waves,
            __tp_map.smudge_grid.as_ref(),
            vec![1],
        ) };
        sim.test_parts_mut().session.set_tick_for_test(4);
        sim.test_parts_mut().session.set_binary_frame_for_test(3);
        sim.object_ai_stage(None);
        assert_eq!(
            sim.test_parts_mut().substrate.entities.estimated_health(1).unwrap().get(),
            -100
        );
        sim.test_parts_mut().session.set_tick_for_test(8);
        sim.test_parts_mut().session.set_binary_frame_for_test(4);
        sim.object_ai_stage(None);
        assert_eq!(
            sim.test_parts_mut().substrate.entities.estimated_health(1).unwrap().get(),
            -29
        );
        sim.test_parts_mut().session.set_binary_frame_for_test(5);
        sim.object_ai_stage(None);
        assert_eq!(
            sim.test_parts_mut().substrate.entities.estimated_health(1).unwrap().get(),
            -28
        );
    }
}

#[test]
fn reservations_are_initialized_and_hash_independently_of_actual_health() {
    let mut sim = Simulation::new();
    let entity = GameEntity::test_default(1, "ESTIMATE", "Americans", 2, 2);
    sim.test_parts_mut().substrate.entities.insert(entity);
    let initial_hp = sim.test_parts().substrate.entities.health(1).unwrap().current();
    assert_eq!(
        sim.test_parts_mut().substrate.entities.estimated_health(1).unwrap().get(),
        initial_hp
    );
    let baseline = sim.state_hash();
    *sim.test_parts_mut().substrate
        .entities
        .estimated_health_mut_for_test(1)
        .unwrap() = EstimatedHealth::from_raw(-1);
    assert_ne!(baseline, sim.state_hash());
    let negative = sim.state_hash();
    *sim.test_parts_mut().substrate
        .entities
        .estimated_health_mut_for_test(1)
        .unwrap() = EstimatedHealth::from_raw(-2);
    assert_ne!(negative, sim.state_hash());
}

#[test]
fn active_tube_bypasses_recovery_until_ordinary_ai_resumes() {
    use crate::map::tube_facts::TubeId;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;

    for category in [EntityCategory::Unit, EntityCategory::Infantry] {
        let mut sim = Simulation::new();
        let mut entity = GameEntity::test_default(1, "ESTIMATE", "Americans", 2, 2);
        entity.set_category_for_test(category);
        entity.low_bridge_tube_state = Some(Box::new(LowBridgeTubeMovementState::for_test(
            TubeId(0),
            1,
            DriveCoord {
                x: 384,
                y: 128,
                z: 17,
            },
        )));
        sim.test_parts_mut().substrate.entities.insert(entity);
        sim.test_parts_mut()
            .substrate
            .entities
            .status_mut_for_test(1)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        *sim.test_parts_mut().substrate
            .entities
            .estimated_health_mut_for_test(1)
            .unwrap() = EstimatedHealth::from_raw(-100);
        *sim.test_parts_mut().interner = crate::sim::intern::test_interner();
        { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); set_logic_order_for_test(
            __tp.substrate,
            __tp.terrain_objects,
            __tp.projectiles,
            __tp.waves,
            __tp_map.smudge_grid.as_ref(),
            vec![1],
        ) };
        sim.test_parts_mut().session.set_binary_frame_for_test(4);
        sim.object_ai_stage(None);
        assert_eq!(
            sim.test_parts_mut().substrate.entities.estimated_health(1).unwrap().get(),
            -100
        );
        sim.test_parts_mut().substrate
            .entities
            .get_mut(1)
            .unwrap()
            .low_bridge_tube_state = None;
        sim.object_ai_stage(None);
        assert_eq!(
            sim.test_parts_mut().substrate.entities.estimated_health(1).unwrap().get(),
            -29
        );
    }
}

#[test]
fn save_restore_preserves_negative_reservations_and_ai_continuation() {
    use crate::sim::snapshot::GameSnapshot;

    let mut sim = Simulation::new();
    let id = sim.substrate_mut_for_test().allocate_stable_id();
    let mut entity = GameEntity::test_default(id, "E1", "Americans", 5, 5);
    entity.set_category_for_test(EntityCategory::Infantry);
    sim.test_parts_mut().substrate.entities.insert(entity);
    sim.test_parts_mut()
        .substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    *sim.test_parts_mut().substrate
        .entities
        .estimated_health_mut_for_test(id)
        .unwrap() = EstimatedHealth::from_raw(-123);
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); set_logic_order_for_test(
        __tp.substrate,
        __tp.terrain_objects,
        __tp.projectiles,
        __tp.waves,
        __tp_map.smudge_grid.as_ref(),
        vec![id],
    ) };
    sim.add_entity_occupancy(id);
    *sim.test_parts_mut().interner = crate::sim::intern::test_interner();
    *sim.test_parts_mut().scenario_rng = crate::sim::rng::SimRng::new(0);
    sim.test_parts_mut().session.set_binary_frame_for_test(3);
    let bytes = GameSnapshot::save(&sim, 0, 0, "estimated health", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(
        restored
            .test_parts().substrate
            .entities
            .estimated_health(id)
            .unwrap()
            .get(),
        -123
    );
    assert_eq!(restored.state_hash(), sim.state_hash());
    for frame in [3, 4, 5, 8, 12] {
        sim.test_parts_mut().session.set_binary_frame_for_test(frame);
        restored.test_parts_mut().session.set_binary_frame_for_test(frame);
        sim.object_ai_stage(None);
        restored.object_ai_stage(None);
        assert_eq!(restored.state_hash(), sim.state_hash(), "frame {frame}");
    }
    assert_eq!(
        restored
            .test_parts().substrate
            .entities
            .estimated_health(id)
            .unwrap()
            .get(),
        -27
    );
}

#[test]
fn common_ai_recovers_before_self_heal_without_mirroring_actual_health() {
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[General]\nRepairRate=1\n[InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n[E1]\nStrength=100\nSelfHealing=yes\n",
    );
    let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "E1", "Americans", 5, 5);
    entity.set_category_for_test(EntityCategory::Infantry);
    *sim.test_parts_mut().interner = crate::sim::intern::test_interner();
    sim.test_parts_mut().substrate.entities.insert(entity);
    {
        let (_, mut hot) = sim
            .test_parts_mut()
            .substrate
            .entities
            .hot_slot_mut_for_test(1)
            .unwrap();
        hot.health_mut().set_for_test(10);
        hot.status_mut()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
    }
    *sim.test_parts_mut().substrate
        .entities
        .estimated_health_mut_for_test(1)
        .unwrap() = EstimatedHealth::from_raw(10);
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); set_logic_order_for_test(
        __tp.substrate,
        __tp.terrain_objects,
        __tp.projectiles,
        __tp.waves,
        __tp_map.smudge_grid.as_ref(),
        vec![1],
    ) };
    sim.test_parts_mut().session.set_binary_frame_for_test(900);

    sim.object_ai_stage(Some(&rules));
    assert_eq!(sim.test_parts().substrate.entities.health(1).unwrap().current(), 11);
    assert_eq!(
        sim.test_parts_mut().substrate.entities.estimated_health(1).unwrap().get(),
        10
    );

    sim.test_parts_mut().session.set_binary_frame_for_test(904);
    sim.object_ai_stage(Some(&rules));
    assert_eq!(sim.test_parts().substrate.entities.health(1).unwrap().current(), 11);
    assert_eq!(
        sim.test_parts_mut().substrate.entities.estimated_health(1).unwrap().get(),
        10,
        "frame 904 has mask 0x4 clear"
    );

    sim.test_parts_mut().session.set_binary_frame_for_test(908);
    sim.object_ai_stage(Some(&rules));
    assert_eq!(
        sim.test_parts_mut().substrate.entities.estimated_health(1).unwrap().get(),
        11
    );
}
