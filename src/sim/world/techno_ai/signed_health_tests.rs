use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::game_entity::GameEntity;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_object_admission::set_logic_order_for_test;

// The stock pulse these executions record; Ares 3.0 hooks 0x70BE80
// (1004B2F0) and 0x6FA743 (1004B820) replace it with GetSelfHealAmount
// (10044E80), which caps at Strength and never faults
// (`ares_self_heal_tests`).
#[test]
fn original_selfheal_tail_and_192_height_rows_retain_art_and_mark_smoke() {
    use crate::rules::particle_system_type::ParticleSystemTypeId;
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/building_art_transition.json",
    ))
    .unwrap();
    let height: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/selfheal_smoke_height.json",
    ))
    .unwrap();
    let mut checked = 0;
    for row in corpus
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["source"] == "selfheal")
        .chain(height.as_array().unwrap())
    {
        let input = &row["input"];
        let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[BuildingTypes]\n0=SIGNED\n[SIGNED]\nStrength={}\nSelfHealing=yes\n[Particles]\n0=Smk\n[ParticleSystems]\n0=Sys\n[Smk]\nBehavesLike=Smoke\nMaxEC=10\nMaxDC=4\nStartStateAI=0\nEndStateAI=10\nStateAIAdvance=4\n[Sys]\nBehavesLike=Smoke\nHoldsWhat=Smk\nParticleCap=10\nSpawnFrames=1\nLifetime=200\n",
            input["strength"]
        ))).unwrap();
        rules.general.repair_rate_minutes = 1.0;
        rules.general.condition_yellow = 0.5;
        let mut sim = Simulation::new();
        assert_eq!(sim.substrate.allocate_stable_id(), 1);
        let mut entity =
            GameEntity::test_default_of_category(1, "SIGNED", "A", 2, 2, EntityCategory::Structure);
        entity.set_type_ref_for_test(sim.interner.intern("SIGNED"));
        entity.set_owner_for_test(sim.interner.intern("A"));
        entity
            .building_art
            .set_damage_state_active_for_test(input["old_flag"].as_u64().unwrap_or(1) == 1);
        if let Some(xy) = input["xy"].as_array() {
            use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
            let x = xy[0].as_i64().unwrap() as i32;
            let y = xy[1].as_i64().unwrap() as i32;
            entity.position.set_rx_for_test((x >> 8) as u16);
            entity.position.set_ry_for_test((y >> 8) as u16);
            entity
                .position
                .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(x & 255));
            entity
                .position
                .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(y & 255));
            entity
                .position
                .set_exact_z_leptons_for_test(Some(input["z"].as_i64().unwrap() as i32));
            let mut cell = test_flat_cell(entity.position.rx(), entity.position.ry());
            cell.level = input["level"].as_u64().unwrap() as u8;
            cell.slope_type = input["slope"].as_u64().unwrap() as u8;
            sim.map.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(8, 8, vec![cell]));
        }
        sim.substrate.entities.insert(entity);
        sim.substrate
            .entities
            .health_mut_for_test(1)
            .unwrap()
            .set_for_test(input["current"].as_i64().unwrap() as i32);
        if input["on_bridge"].is_boolean() {
            sim.substrate
                .entities
                .status_mut_for_test(1)
                .unwrap()
                .set_on_bridge_for_test(input["on_bridge"].as_bool().unwrap());
        }
        sim.session.set_binary_frame_for_test(900);
        let smoke_id = sim
            .spawn_particle_system(
                ParticleSystemTypeId(0),
                glam::IVec3::ZERO,
                Some(crate::sim::combat::TargetKind::Entity(1)),
                Some(1),
                glam::IVec3::ZERO,
                None,
                &rules,
            )
            .unwrap();
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .damage_smoke_system_id
            .set_for_test(Some(smoke_id));
        let before_rng = sim.scenario_rng.logical_state();
        self_heal_step(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &sim.map.resolved_terrain,
            1,
            &rules,
        );
        let (entity, core) = sim.substrate.entities.get_with_core(1).unwrap();
        assert_eq!(
            core.health().current(),
            row["output"]["actual"].as_i64().unwrap() as i32,
            "{row}"
        );
        assert_eq!(
            entity.building_art.damage_state_active(),
            row["output"]["retained_flag"] == 1,
            "{row}"
        );
        assert_eq!(
            entity.seldom.damage_smoke_system_id.system(),
            Some(smoke_id)
        );
        assert_eq!(
            sim.particle_systems()
                .get(smoke_id)
                .unwrap()
                .done_spawning(),
            row["output"]["smoke_done"] == 1,
            "{row}"
        );
        assert_eq!(sim.particle_systems().len(), 1);
        assert_eq!(sim.scenario_rng.logical_state(), before_rng);
        checked += 1;
    }
    assert_eq!(checked, 228);
}

fn fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    let input = &row["input"];
    let category = if input["kind"] == "building" {
        "BuildingTypes"
    } else {
        "VehicleTypes"
    };
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[{category}]\n0=SIGNED\n[SIGNED]\nStrength={}\nSelfHealing={}\n",
        input["strength"],
        if input["self_healing"] == true {
            "yes"
        } else {
            "no"
        }
    )))
    .unwrap();
    rules.general.repair_rate_minutes = f64::from_bits(
        u64::from_str_radix(input["repair_rate_bits"].as_str().unwrap(), 16).unwrap(),
    );
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "SIGNED", "Americans", 2, 2);
    entity.set_type_ref_for_test(sim.interner.intern("SIGNED"));
    entity.set_owner_for_test(sim.interner.intern("Americans"));
    entity.set_category_for_test(if input["kind"] == "building" {
        EntityCategory::Structure
    } else {
        EntityCategory::Unit
    });
    let id = entity.stable_id();
    sim.substrate.entities.insert(entity);
    sim.substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(input["current"].as_i64().unwrap() as i32);
    sim.substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    *sim.substrate
        .entities
        .estimated_health_mut_for_test(id)
        .unwrap() = crate::sim::estimated_health::EstimatedHealth::from_raw(-987654321);
    sim.session
        .set_binary_frame_for_test(input["frame"].as_u64().unwrap() as u32);
    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        vec![1],
    );
    (sim, rules)
}

// The stock pulse these executions record; Ares 3.0 hooks 0x70BE80
// (1004B2F0) and 0x6FA743 (1004B820) replace it with GetSelfHealAmount
// (10044E80), which caps at Strength and never faults
// (`ares_self_heal_tests`).
#[test]
fn production_self_heal_matches_original_signed_cadence_and_increment() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/object_health.json",
    ))
    .unwrap();
    let rows = corpus["self_heal"].as_array().unwrap();
    assert_eq!(rows.len(), 131);
    for row in rows {
        let (mut sim, rules) = fixture(row);
        if let Some(period) = row["output"]["period"].as_i64() {
            assert_eq!(
                crate::sim::combat::veterancy::self_heal_interval_frames(
                    rules.general.repair_rate_minutes
                ),
                period as i32,
                "{row}"
            );
        }
        self_heal_step(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &sim.map.resolved_terrain,
            1,
            &rules,
        );
        let (entity, core) = sim.substrate.entities.get_with_core(1).unwrap();
        assert_eq!(
            core.health().current(),
            row["output"]["actual"].as_i64().unwrap() as i32,
            "{row}"
        );
        assert_eq!(
            sim.substrate
                .entities
                .estimated_health(entity.stable_id())
                .unwrap()
                .get(),
            -987654321,
            "self-heal must not reset reservations"
        );
    }
    let faults = corpus["self_heal_traps"].as_array().unwrap();
    assert_eq!(faults.len(), 5);
    for row in faults {
        let (mut sim, rules) = fixture(row);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self_heal_step(
                &sim.interner,
                &sim.session,
                &mut sim.substrate,
                &sim.map.resolved_terrain,
                1,
                &rules,
            )
        }));
        assert!(result.is_ok(), "a native IDIV fault is no heal: {row}");
        assert_eq!(
            sim.substrate.entities.health(1).unwrap().current(),
            row["input"]["current"].as_i64().unwrap() as i32
        );
    }
}

// The stock pulse these executions record; Ares 3.0 hooks 0x70BE80
// (1004B2F0) and 0x6FA743 (1004B820) replace it with GetSelfHealAmount
// (10044E80), which caps at Strength and never faults
// (`ares_self_heal_tests`).
#[test]
fn whole_object_ai_keeps_wrapping_self_heal_and_signed_frame_period() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/object_health.json",
    ))
    .unwrap();
    for row in corpus["self_heal"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            row["input"]["kind"] == "unit"
                && row["output"]["entered_increment"] == true
                && (row["input"]["current"] == i32::MAX || row["input"]["frame"] == 4294966396_u64)
        })
    {
        let (mut sim, rules) = fixture(row);
        sim.object_ai_stage(Some(&rules));
        assert_eq!(
            sim.substrate.entities.health(1).unwrap().current(),
            row["output"]["actual"].as_i64().unwrap() as i32,
            "{row}"
        );
    }
}

#[test]
fn building_damage_fire_runs_before_yellow_crossing_selfheal() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=B\n[B]\nStrength=100\nSelfHealing=yes\n[General]\nRepairRate=1\n[AudioVisual]\nConditionYellow=50%\n"
    )).unwrap();
    rules.general.repair_rate_minutes = 1.0;
    let mut sim = Simulation::new();
    let id = sim.substrate.allocate_stable_id();
    let mut building = GameEntity::test_default_of_category(
        id,
        "B",
        "A",
        2,
        2,
        crate::map::entities::EntityCategory::Structure,
    );
    building.set_type_ref_for_test(sim.interner.intern("B"));
    building.set_owner_for_test(sim.interner.intern("A"));
    sim.substrate.entities.insert(building);
    sim.substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(50);
    sim.reveal(id);
    sim.session.set_binary_frame_for_test(900);
    sim.object_ai_stage(Some(&rules));
    let (building, core) = sim.entities().get_with_core(id).unwrap();
    assert_eq!(core.health().current(), 51);
    assert!(
        building.damage_fires().is_active(),
        "43FC39 precedes6FA756 INC"
    );
    sim.session.set_binary_frame_for_test(901);
    sim.object_ai_stage(Some(&rules));
    assert!(!sim.entities().get(id).unwrap().damage_fires().is_active());
}
