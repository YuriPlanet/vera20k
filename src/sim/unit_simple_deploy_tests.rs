//! Original 739AC0/739CD0 and 73DE6E/6FABC4 observations, plus production
//! command/lifecycle regression tests. The native animation constructor is
//! observed, not executed, in the updater corpus. A separate constructor pair
//! executes it with retail SCHPDEPL and pins its timer/direction/Scenario RNG.

use super::*;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::command::Command;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::stage::StageClass;
use crate::sim::timer::CdTimer;
use crate::sim::world::rng_state;
use serde_json::{Value, json};
use std::sync::OnceLock;

const ART: &str = "[SCHPDEPL]\nShadow=yes\nRate=100\n";

fn corpus() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/unit_simple_deploy.json",
        ))
        .expect("saved original-executable observations")
    })
}

/// Controlled Unit/Jumpjet arena, parsed by the production rules and ART owners.
/// Animation bounds come from the corpus's physical retail SHP, not a Rust timer.
fn fixture(input: &Value) -> (Simulation, RuleSet, u64) {
    let animation = if input["has_anim_type"].as_bool().unwrap_or(true) {
        "DeployingAnim=SCHPDEPL\n"
    } else {
        ""
    };
    let deploy_ammo = if input["add_on_deploy"].is_i64() {
        format!(
            "Ammo=5\nInitialAmmo={}\nAmmo.AddOnDeploy={}\nReload=100\n",
            input["initial_ammo"].as_i64().unwrap_or(0),
            input["add_on_deploy"].as_i64().unwrap()
        )
    } else {
        String::new()
    };
    let ini = IniFile::from_str(&format!(
        "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=SCHP\n[Animations]\n0=SCHPDEPL\n\
         [SCHP]\nStrength=300\nSpeed=12\nROT=5\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
         SpeedType=Hover\nMovementZone=Fly\nJumpjetSpeed=30\n\
         JumpjetClimb=10\nJumpjetHeight=500\nJumpjetNoWobbles=yes\n\
         IsSimpleDeployer={}\nDeployToLand={}\n{animation}{deploy_ammo}\
         [AudioVisual]\nDeployDir=2\n\
         [Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n",
        input["simple"].as_bool().unwrap_or(true),
        input["deploy_to_land"].as_bool().unwrap_or(true),
    ));
    let art_ini = IniFile::from_str(ART);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    let physical_frames = corpus()["retail_art"]["result"]["raw_shp_frame_count"]
        .as_i64()
        .unwrap() as i32;
    art.bind_anim_frame_count_for_test("SCHPDEPL", physical_frames);
    rules.install_art_data(art);
    let mut sim = Simulation::with_seed(0);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("SCHP", "Russians", 10, 10, 64, &rules)
        .unwrap();
    (sim, rules, id)
}

fn native_fixture(input: &Value, before: &Value) -> (Simulation, RuleSet, u64) {
    let (mut sim, mut rules, id) = fixture(input);
    sim.session.set_binary_frame_for_test(200);
    sim.session.set_tick_for_test(200);
    sim.substrate
        .mission_assign_exact(
            id,
            MissionId::from_raw(before["mission"].as_i64().unwrap() as i32),
            200,
        )
        .unwrap();
    if before["anim_present"].as_bool().unwrap() {
        // Construct the supplied existing attachment through the production
        // owner while its physical ART range is valid. These setup RNG draws
        // precede the updater being compared.
        start_unit_deploy_anim(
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
            id,
            "SCHPDEPL",
            false,
            &rules,
            Some(&sim.houses),
        )
        .unwrap();
    }
    let (entity, stage) = sim.substrate.entities.get_mut_with_stage(id).unwrap();
    let flags = before["flags"].as_array().unwrap();
    entity.set_unit_simple_deploy_for_test(
        flags[0].as_u64().unwrap() != 0,
        flags[1].as_u64().unwrap() != 0,
        flags[2].as_u64().unwrap() != 0,
    );
    entity.set_landing_for_deploy(before["landing"].as_u64().unwrap() != 0);
    *stage = native_stage(before);
    let height = input["height"].as_i64().unwrap_or(0) as i32;
    entity.position.set_exact_z_leptons_for_test(Some(height));
    let locomotor = entity.locomotor.as_mut().expect("production Jumpjet");
    if height > 0 {
        locomotor.set_layer_for_test(crate::sim::movement::locomotor::MovementLayer::Air);
    }
    if input.get("start").is_some() || input.get("count").is_some() {
        // The signed/overflow corpus supplies raw native AnimType fields, some
        // deliberately impossible for a physical SHP. Preserve those controls
        // after the ordinary retained Anim was constructed; never bypass the
        // physical binder for a production allocation.
        let raw_art = IniFile::from_str(&format!(
            "{ART}Start={}\nEnd={}\n",
            input["start"].as_i64().unwrap_or(0),
            input["count"].as_i64().unwrap_or(11),
        ));
        rules.replace_art_registry_for_test(ArtRegistry::from_ini(&raw_art));
    }
    assert_native_state(&sim, id, before, "supplied native state");
    (sim, rules, id)
}

fn native_stage(state: &Value) -> StageClass {
    StageClass::from_native_fixture(
        state["stage"].as_i64().unwrap() as i32,
        state["changed"].as_u64().unwrap() as u8,
        CdTimer::from_raw(
            state["timer_start"].as_i64().unwrap() as i32,
            state["duration"].as_i64().unwrap() as i32,
        ),
        state["rate"].as_i64().unwrap() as i32,
        state["increment"].as_i64().unwrap() as i32,
    )
}

fn assert_native_state(sim: &Simulation, id: u64, expected: &Value, context: &str) {
    let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
    let leaf = entity.mission_leaf.as_unit().unwrap();
    assert_eq!(
        json!([
            leaf.deployed(),
            leaf.deploy_begin_active(),
            leaf.deploy_reverse_active()
        ]),
        expected["flags"],
        "{context}: Unit flags",
    );
    assert_eq!(
        u8::from(entity.landing_for_deploy()),
        expected["landing"].as_u64().unwrap() as u8,
        "{context}: landing byte"
    );
    assert_eq!(
        entity.deploy_anim().is_some(),
        expected["anim_present"].as_bool().unwrap(),
        "{context}: retained Anim"
    );
    assert_eq!(
        hot.stage(),
        native_stage(expected),
        "{context}: shared StageClass"
    );
    assert_eq!(
        hot.mission().current().raw(),
        expected["mission"].as_i64().unwrap() as i32,
        "{context}: current mission"
    );
    assert_eq!(
        hot.mission().queued().raw(),
        expected["queued"].as_i64().unwrap() as i32,
        "{context}: queued mission"
    );
}

fn allocated(events: &Value) -> bool {
    events
        .as_array()
        .unwrap()
        .iter()
        .any(|event| event[0] == "allocate")
}

/// Ares UnitClass_SimpleDeploy_Height (1004C380, hook 0x739ADA) deploys an
/// airborne non-DeployToLand deployer, where the native row refuses;
/// `ares_airborne_deployer_without_deploy_to_land_deploys` holds it.
fn ares_deploys_in_the_air(rules: &RuleSet, row: &Value) -> bool {
    rules.ares() && row["input"]["name"] == "air_without_deploy_to_land"
}

/// The native refusal row under Ares: the deploy animation begins in the air.
#[test]
fn ares_airborne_deployer_without_deploy_to_land_deploys() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let row = corpus()["lifecycle"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "air_without_deploy_to_land")
        .unwrap();
    let (mut sim, rules, id) = native_fixture(&row["input"], &row["before"]);
    update_unit_simple_deploy(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &sim.houses,
        &mut sim.map,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        id,
        true,
        &rules,
    )
    .unwrap();
    sim.apply_call_follow_ups_for_test(&rules);
    let entity = sim.substrate.entities.get(id).unwrap();
    let leaf = entity.mission_leaf.as_unit().unwrap();
    assert_eq!((leaf.deployed(), leaf.deploy_begin_active()), (0, 1));
    assert!(!entity.landing_for_deploy(), "no DeployToLand, no landing");
}

/// UpdateSimpleDeployState asks GetHeight (`0x00739ADE`, `0x00739B22`),
/// which reads no layer: the airborne rows give their native result on the
/// Ground layer too.
#[test]
fn updater_reads_the_height_on_any_layer() {
    let rows = corpus()["lifecycle"].as_array().unwrap();
    let mut airborne = 0;
    for (index, row) in rows.iter().enumerate() {
        if row["input"]["height"].as_i64().unwrap_or(0) <= 0 {
            continue;
        }
        airborne += 1;
        let (mut sim, rules, id) = native_fixture(&row["input"], &row["before"]);
        if ares_deploys_in_the_air(&rules, row) {
            continue;
        }
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .set_layer_for_test(crate::sim::movement::locomotor::MovementLayer::Ground);
        let deploying = row["input"]["entry"].as_u64().unwrap_or(0x739ac0) != 0x739cd0;
        update_unit_simple_deploy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            id,
            deploying,
            &rules,
        )
        .unwrap();
        sim.apply_call_follow_ups_for_test(&rules);
        let context = format!("lifecycle[{index}] {} on the Ground layer", row["input"]);
        assert_native_state(&sim, id, &row["after"], &context);
    }
    assert_eq!(airborne, 2);
}

#[test]
fn mission_then_shared_stage_matches_original_frame_timelines() {
    let data = corpus();
    let rows = data["mission_timelines"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    for row in rows {
        if let Some(frames) = row["frames"].as_array() {
            let (mut sim, rules, id) = native_fixture(&json!({}), &frames[0]["before"]);
            for frame in frames {
                let now = frame["frame"].as_u64().unwrap() as u32;
                sim.session.set_binary_frame_for_test(now);
                let context = format!("{} frame {now}", row["name"]);
                assert_native_state(&sim, id, &frame["before"], &context);
                let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
                let result = sim
                    .unit_simple_mission_unload(
                        id,
                        &rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
                assert_eq!(
                    result,
                    frame["return_value"].as_i64().unwrap() as i32,
                    "{context}"
                );
                assert_native_state(&sim, id, &frame["after"], &context);
                sim.substrate.entities.tick_native_stage(id, now as i32);
                assert_native_state(&sim, id, &frame["after_stage_tick"], &context);
                if !allocated(&frame["events"]) {
                    assert_eq!(
                        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                        rng,
                        "{context}: no allocation draws"
                    );
                }
            }
        } else {
            let result = &row["result"];
            let (mut sim, rules, id) = native_fixture(&row["input"], &result["before"]);
            let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
            let actual = sim
                .unit_simple_mission_unload(
                    id,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            assert_eq!(
                actual,
                result["return_value"].as_i64().unwrap() as i32,
                "{}",
                row["name"]
            );
            assert_native_state(&sim, id, &result["after"], row["name"].as_str().unwrap());
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng
            );
        }
    }
}

#[test]
fn stock_animation_constructor_matches_native_forward_reverse_and_rng() {
    for row in corpus()["animation_constructor"].as_array().unwrap() {
        let (mut sim, rules, id) = fixture(&json!({}));
        let expected = &row["state"];
        let timer = &expected["runtime"]["frame_timer"];
        sim.session
            .set_binary_frame_for_test(timer[0].as_u64().unwrap() as u32);
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        let reverse = row["reverse"].as_bool().unwrap();
        let anim_id = start_unit_deploy_anim(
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
            id,
            "SCHPDEPL",
            reverse,
            &rules,
            Some(&sim.houses),
        )
        .unwrap();
        let anim = sim.anim(anim_id).unwrap();
        let runtime = &anim.runtime();
        let actual = json!({
            "constructor_reverse": u8::from(runtime.constructor_reverse),
            "current_frame": runtime.current_frame,
            "delay_remaining": runtime.delay_remaining,
            "first_ai_guard": u8::from(runtime.first_ai_guard),
            "frame_step": runtime.frame_step,
            "frame_timer": [runtime.frame_timer.start_frame(), runtime.frame_timer.duration()],
            "inactive": u8::from(runtime.inactive),
            "loop_remaining": runtime.loop_remaining,
            "paused": u8::from(runtime.paused),
            "rate_reload": runtime.rate_reload,
        });
        assert_eq!(actual, expected["runtime"], "reverse={reverse}");
        assert_eq!(
            u64::from(anim.draw_flags()),
            expected["draw_flags"].as_u64().unwrap()
        );
        assert_eq!(
            i64::from(anim.z_adjust()),
            expected["z_adjust"].as_i64().unwrap()
        );
        let coord = anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.map.resolved_terrain.as_ref(),
            anim_id,
        )
        .unwrap();
        assert_eq!(json!([coord.x, coord.y, coord.z]), expected["location"]);
        assert_eq!(anim.owner_entity(), Some(id));
        assert_eq!(
            anim.remap(),
            Some(crate::sim::anim_class::AnimRemap::House(
                sim.substrate.entities.get(id).unwrap().owner()
            )),
        );
        assert_eq!(row["raw_scenario_draw_count"], 0);
        assert_eq!(row["scenario_rng_unchanged"], true);
        assert_eq!(
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng,
            "stock SCHPDEPL takes no constructor RNG draws"
        );
    }
}

fn tick(sim: &mut Simulation, rules: &RuleSet) {
    let grid = sim.map.path_grid.clone();
    sim.advance_tick(&[], Some(rules), grid.as_deref(), None, 22);
}

fn advance_until(
    sim: &mut Simulation,
    rules: &RuleSet,
    budget: usize,
    description: &str,
    condition: impl Fn(&Simulation) -> bool,
) {
    for _ in 0..budget {
        tick(sim, rules);
        if condition(sim) {
            return;
        }
    }
    panic!("did not reach {description} within {budget} ordinary frames");
}

fn altitude(sim: &Simulation, id: u64) -> i32 {
    let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
    crate::sim::movement::air_movement::current_fly_height(
        entity,
        status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    )
}

fn begin_landing_cycle() -> (Simulation, RuleSet, u64) {
    begin_landing_cycle_with(&json!({}))
}

fn begin_landing_cycle_with(input: &Value) -> (Simulation, RuleSet, u64) {
    let (mut sim, rules, id) = fixture(input);
    assert!(sim.apply_command(
        "Russians",
        &Command::Move {
            entity_id: id,
            target_rx: 12,
            target_ry: 12,
        },
        Some(&rules)
    ));
    advance_until(
        &mut sim,
        &rules,
        400,
        "flight at the ordinary move destination",
        |sim| {
            let entity = sim.substrate.entities.get(id).unwrap();
            altitude(sim, id) == 500 && (entity.position.rx(), entity.position.ry()) == (12, 12)
        },
    );
    // Event9 itself clears the previous destination; no test-only Stop, height
    // mutation or state injection stands in for that prerequisite.
    assert!(sim.apply_command(
        "Russians",
        &Command::DeployMcv { entity_id: id },
        Some(&rules)
    ));
    advance_until(&mut sim, &rules, 40, "deployment landing request", |sim| {
        sim.substrate.entities.get(id).unwrap().landing_for_deploy()
    });
    assert!(altitude(&sim, id) > 0);
    (sim, rules, id)
}

#[test]
fn ordinary_commands_land_animate_deploy_reverse_and_resume_flight() {
    let (mut sim, rules, id) = begin_landing_cycle();
    advance_until(
        &mut sim,
        &rules,
        250,
        "forward deployment animation",
        |sim| {
            let entity = sim.substrate.entities.get(id).unwrap();
            entity.unit_deploying() && entity.deploy_anim().is_some()
        },
    );
    let forward = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .deploy_anim()
        .unwrap();
    assert_eq!(altitude(&sim, id), 0);
    assert!(!sim.anim(forward).unwrap().runtime().constructor_reverse);
    assert_eq!(sim.anim(forward).unwrap().owner_entity(), Some(id));
    advance_until(&mut sim, &rules, 200, "fully deployed Unit", |sim| {
        let entity = sim.substrate.entities.get(id).unwrap();
        entity.is_fully_deployed() && !entity.unit_deploying()
    });
    assert_eq!(altitude(&sim, id), 0);
    advance_until(
        &mut sim,
        &rules,
        100,
        "forward animation expiry and pointer cleanup",
        |sim| {
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .deploy_anim()
                .is_none()
        },
    );
    assert!(sim.anim(forward).is_none());
    assert!(sim.apply_command(
        "Russians",
        &Command::DeployMcv { entity_id: id },
        Some(&rules)
    ));
    advance_until(
        &mut sim,
        &rules,
        40,
        "reverse deployment animation",
        |sim| {
            let entity = sim.substrate.entities.get(id).unwrap();
            entity.unit_deploying() && entity.deploy_anim().is_some()
        },
    );
    let reverse = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .deploy_anim()
        .unwrap();
    assert_ne!(reverse, forward);
    assert!(sim.anim(reverse).unwrap().runtime().constructor_reverse);
    assert_eq!(sim.anim(reverse).unwrap().owner_entity(), Some(id));
    advance_until(&mut sim, &rules, 200, "completed undeployment", |sim| {
        let entity = sim.substrate.entities.get(id).unwrap();
        !entity.is_fully_deployed() && !entity.unit_deploying()
    });
    // 739D31's NearbyLocation -> Unit Assign_Destination must reach the
    // existing Jumpjet Move_To owner. A NavCom-only fallback leaves the
    // chopper grounded even though the deployed/reverse flags are clear.
    let jumpjet = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert!(
        jumpjet.moving(),
        "reverse completion must start Jumpjet movement: {jumpjet:?}"
    );
    assert_ne!(
        jumpjet.destination(),
        crate::sim::movement::jumpjet_movement::JumpjetRuntime::NULL
    );
    advance_until(
        &mut sim,
        &rules,
        250,
        "flight after the ordinary undeploy destination",
        |sim| altitude(sim, id) == 500,
    );
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .deploy_anim()
            .is_none()
    );
    assert!(sim.anim(reverse).is_none());
}

fn compare_snapshot_continuation(mut sim: Simulation, rules: &RuleSet, id: u64, description: &str) {
    let attachment = sim.substrate.entities.get(id).unwrap().deploy_anim();
    assert!(rules.object("SCHP").unwrap().move_sound.is_empty());
    let sound = sim.substrate.entities.move_sound(id).unwrap();
    assert!(!sound.is_active());
    assert_eq!(sound.countdown(), 3);
    let bytes = GameSnapshot::save_validated(&sim, 1, 2, description, 0);
    let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
    loaded.restore_after_snapshot_load().unwrap();
    // Map geometry is an external save input, and native load deliberately
    // reseeds Scenario RNG. FootLoad4DB60D..4DB624 also clears the inactive
    // +540 countdown refreshed while airborne, even with no MoveSound list.
    // Align these load transitions without changing the control's Jumpjet,
    // deployment or attached Anim state; full hashes still compare all of them.
    crate::sim::arena_fixture::flat_ground(&mut loaded, rules);
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let loaded_sound = loaded.substrate.entities.move_sound(id).unwrap();
    assert!(!loaded_sound.is_active());
    assert_eq!(loaded_sound.countdown(), 0);
    sim.substrate.restore_move_sound_state_after_load(id);
    assert_eq!(
        loaded.substrate.entities.get(id).unwrap().deploy_anim(),
        attachment
    );
    if let Some(anim) = attachment {
        assert_eq!(loaded.anim(anim).unwrap().owner_entity(), Some(id));
    }
    assert_eq!(
        sim.state_hash(),
        loaded.state_hash(),
        "{description}: restored state"
    );
    for frame in 0..220 {
        tick(&mut sim, rules);
        tick(&mut loaded, rules);
        assert_eq!(
            sim.state_hash(),
            loaded.state_hash(),
            "{description}: continuation frame {frame}"
        );
    }
    assert!(
        loaded
            .substrate
            .entities
            .get(id)
            .unwrap()
            .is_fully_deployed()
    );
    assert!(
        !loaded
            .substrate
            .entities
            .get(id)
            .unwrap()
            .landing_for_deploy()
    );
    assert!(
        loaded
            .substrate
            .entities
            .get(id)
            .unwrap()
            .deploy_anim()
            .is_none()
    );
}

#[test]
fn landing_and_attached_animation_survive_snapshot_and_continue_identically() {
    let (sim, rules, id) = begin_landing_cycle();
    // Save a landing request while the locomotor still has real airborne state.
    compare_snapshot_continuation(sim, &rules, id, "simple deploy landing");

    let (mut sim, rules, id) = begin_landing_cycle();
    advance_until(&mut sim, &rules, 250, "attached forward animation", |sim| {
        sim.substrate.entities.get(id).unwrap().unit_deploying()
    });
    for _ in 0..17 {
        tick(&mut sim, &rules);
    }
    let entity = sim.substrate.entities.get(id).unwrap();
    assert!(entity.unit_deploying());
    assert!(entity.deploy_anim().is_some());
    compare_snapshot_continuation(sim, &rules, id, "simple deploy animation");
}

/// Ares 3.0 UnitClass_Mi_Unload_SimpleDeployer (1004C070, hook 0x73DE90):
/// a simple deployer without a DeployingAnim deploys at once on its Unload
/// visit, then converts in place to its `Convert.Deploy` type and is no
/// longer deployed; the Unload queues Guard as usual.
#[test]
fn ares_simple_deployer_converts_to_its_convert_deploy_type() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=SDEP\n1=SDEP2\n\
         [SDEP]\nStrength=300\nSpeed=6\nIsSimpleDeployer=yes\nConvert.Deploy=SDEP2\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [SDEP2]\nStrength=300\nSpeed=6\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str("")).unwrap();
    let mut sim = Simulation::with_seed(0);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("SDEP", "Russians", 10, 10, 64, &rules)
        .unwrap();
    assert_eq!(
        sim.unit_simple_mission_unload(id, &rules, &mut FrameEffects::default()),
        Ok(450)
    );
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(sim.interner.resolve(entity.type_ref()), "SDEP2");
    assert_eq!(entity.mission_leaf.as_unit().unwrap().deployed(), 0);
}

/// Phobos `Ammo.AddOnDeploy` reads a VehicleType's signed delta on both
/// completed transitions. This fixture has no DeployingAnim, so the first
/// Unload deploy completes immediately and the next visit undeploys.
fn deploy_ammo_rules(
    ammo: i32,
    initial: i32,
    add: i32,
    convert: Option<(&str, i32)>,
    phobos: bool,
) -> RuleSet {
    let mut ini = String::from("[General]\n");
    if !phobos {
        ini.push_str("Phobos=no\n");
    }
    ini.push_str("[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n[VehicleTypes]\n0=ADEP\n");
    if convert.is_some() {
        ini.push_str("1=ADEP2\n");
    }
    ini.push_str(&format!(
        "[ADEP]\nStrength=300\nSpeed=6\nAmmo={ammo}\nInitialAmmo={initial}\n\
         Reload=100\nAmmo.AddOnDeploy={add}\nIsSimpleDeployer=yes\n{}\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n",
        convert
            .map(|_| "Convert.Deploy=ADEP2\n")
            .unwrap_or_default()
    ));
    if let Some((_, target_ammo)) = convert {
        ini.push_str(&format!(
            "[ADEP2]\nStrength=300\nSpeed=6\nAmmo={target_ammo}\n\
             Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n"
        ));
    }
    ini.push_str("[Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n");
    RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&ini), &IniFile::from_str(""))
        .unwrap()
}

fn deploy_ammo_fixture(rules: &RuleSet) -> (Simulation, u64) {
    let mut sim = Simulation::with_seed(0);
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    let id = sim
        .spawn_object("ADEP", "Russians", 10, 10, 64, rules)
        .unwrap();
    (sim, id)
}

fn deploy_ammo(sim: &mut Simulation, rules: &RuleSet, id: u64) -> i32 {
    sim.unit_simple_mission_unload(id, rules, &mut FrameEffects::default())
        .expect("Unload deploy");
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .ammo()
        .unwrap()
        .current()
}

#[test]
fn ammo_add_on_deploy_applies_on_deploy_and_undeploy_and_starts_reloading() {
    // Phobos adds the same signed value on both transitions: the undeploy
    // clause calls HandleOnDeployAmmoChange without inverting `add`.
    for (initial, add, after_deploy, after_undeploy) in [(4, -2, 2, 0), (2, 2, 4, 5)] {
        let rules = deploy_ammo_rules(5, initial, add, None, true);
        let (mut sim, id) = deploy_ammo_fixture(&rules);
        assert_eq!(deploy_ammo(&mut sim, &rules, id), after_deploy);
        assert!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .ammo_reload_timer()
                .remaining(0)
                > 0,
            "a changed count starts StartReloading"
        );
        assert!(sim.substrate.entities.get(id).unwrap().is_fully_deployed());

        assert_eq!(deploy_ammo(&mut sim, &rules, id), after_undeploy);
        assert!(!sim.substrate.entities.get(id).unwrap().is_fully_deployed());
    }
}

#[test]
fn ammo_add_on_deploy_clamps_at_both_ends() {
    for (initial, add, expected) in [(0, -3, 0), (4, 3, 5), (2, 10, 5)] {
        let rules = deploy_ammo_rules(5, initial, add, None, true);
        let (mut sim, id) = deploy_ammo_fixture(&rules);
        assert_eq!(
            deploy_ammo(&mut sim, &rules, id),
            expected,
            "initial {initial}, add {add}"
        );
        if expected == initial {
            assert_eq!(
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .ammo_reload_timer()
                    .remaining(0),
                0,
                "a clamped no-op does not start StartReloading"
            );
        }
    }
}

#[test]
fn a_deploy_conversion_caps_the_added_ammo_at_the_target_type() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = deploy_ammo_rules(2, 1, 3, Some(("ADEP2", 5)), true);
    let (mut sim, id) = deploy_ammo_fixture(&rules);
    assert_eq!(deploy_ammo(&mut sim, &rules, id), 4);
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(sim.interner.resolve(entity.type_ref()), "ADEP2");
    assert_eq!(entity.ammo().unwrap().current(), 4);
    assert_eq!(entity.mission_leaf.as_unit().unwrap().deployed(), 0);
}

#[test]
fn the_ammo_add_key_is_ignored_with_the_phobos_switch_off() {
    let rules = deploy_ammo_rules(5, 2, 3, None, false);
    let (mut sim, id) = deploy_ammo_fixture(&rules);
    assert_eq!(deploy_ammo(&mut sim, &rules, id), 2);
}

#[test]
fn ammo_add_on_deploy_applies_when_the_animation_completes() {
    let (mut sim, rules, id) =
        begin_landing_cycle_with(&json!({"add_on_deploy": -2, "initial_ammo": 5}));
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .ammo()
            .unwrap()
            .current(),
        5
    );

    advance_until(
        &mut sim,
        &rules,
        400,
        "fully deployed Unit after the forward animation",
        |sim| {
            let entity = sim.substrate.entities.get(id).unwrap();
            entity.is_fully_deployed() && !entity.unit_deploying()
        },
    );
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(entity.ammo().unwrap().current(), 3);
    assert!(entity.ammo_reload_timer().remaining(0) > 0);

    assert!(sim.apply_command(
        "Russians",
        &Command::DeployMcv { entity_id: id },
        Some(&rules)
    ));
    advance_until(
        &mut sim,
        &rules,
        400,
        "completed undeployment after the reverse animation",
        |sim| {
            let entity = sim.substrate.entities.get(id).unwrap();
            !entity.is_fully_deployed() && !entity.unit_deploying()
        },
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .ammo()
            .unwrap()
            .current(),
        1
    );
}

/// Phobos `UnitClass_SimpleDeployer_Deploy` (hook 0x739AC0) turns a type that
/// has an explicit `DeployDir=` even when it has no deploying animation; the
/// transition stays open until the facing is reached, then deploys.
#[test]
fn explicit_deploy_dir_turns_a_simple_deployer_without_animation() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=SCHP\n\
         [SCHP]\nStrength=300\nSpeed=6\nIsSimpleDeployer=yes\nDeployDir=2\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         SpeedType=Wheel\nMovementZone=Normal\n\
         [Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str("")).unwrap();
    assert!(rules.phobos(), "a VehicleType DeployDir opens Phobos");
    let mut sim = Simulation::with_seed(0);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("SCHP", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let mut effects = FrameEffects::default();
    assert_eq!(
        sim.unit_simple_mission_unload(id, &rules, &mut effects)
            .unwrap(),
        1,
        "the turn keeps the Unload visit pending"
    );
    assert!(sim.substrate.entities.get(id).unwrap().unit_deploying());
    assert!(!sim.substrate.entities.get(id).unwrap().is_fully_deployed());
    for frame in 0..200 {
        let mut effects = FrameEffects::default();
        let result = sim
            .unit_simple_mission_unload(id, &rules, &mut effects)
            .unwrap();
        tick(&mut sim, &rules);
        if sim.substrate.entities.get(id).unwrap().is_fully_deployed() {
            assert_eq!(
                result, 450,
                "the finished Unload queues Guard on frame {frame}"
            );
            break;
        }
        assert_eq!(
            result, 1,
            "the turn keeps the Unload visit pending on frame {frame}"
        );
    }
    assert!(
        sim.substrate.entities.get(id).unwrap().is_fully_deployed(),
        "the explicit DeployDir turn did not finish"
    );
    let entity = sim.substrate.entities.get(id).unwrap();
    assert!(!entity.unit_deploying());
    assert!(entity.deploy_anim().is_none());
    let facing = sim
        .substrate
        .entities
        .body_facing_current(id, sim.session.binary_frame())
        .unwrap();
    assert_eq!((((facing >> 12) + 1) >> 1) & 7, 2);
}

/// `IsSimpleDeployer.ConsiderPathfinding=yes` runs the same
/// `CellClass::IsClearToMove(speed, true, true, -1, zone, -1, bridge)` check
/// Phobos does, so a terrain cell the unit's speed type cannot enter refuses
/// deployment while the clear cell still allows it.
#[test]
fn consider_pathfinding_rejects_an_impassable_cell() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=SCHP\n\
         [SCHP]\nStrength=300\nSpeed=6\nIsSimpleDeployer=yes\n\
         IsSimpleDeployer.ConsiderPathfinding=yes\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         SpeedType=Wheel\nMovementZone=Normal\n\
         [Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str("")).unwrap();
    assert!(rules.phobos(), "a ConsiderPathfinding key opens Phobos");
    let mut sim = Simulation::with_seed(0);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("SCHP", "Russians", 10, 10, 0, &rules)
        .unwrap();
    assert!(sim.can_deploy_slash_unload(id, &rules));
    crate::sim::arena_fixture::flood(&mut sim, &rules, 32, [(10, 10)]);
    assert!(
        !sim.can_deploy_slash_unload(id, &rules),
        "the path check must reject water for a Wheel/Normal unit"
    );
}

/// Phobos `GeneralUtils::GetItemForDirection`: 20 and 40 animation types use
/// 16 and 32 direction slots; fewer than eight always use the first.
#[test]
fn deploying_anim_index_uses_floor_power_of_two_direction_slots() {
    assert_eq!(super::deploying_anim_index(3, 0x8000), 0);
    assert_eq!(super::deploying_anim_index(7, 0x8000), 0);
    assert_eq!(super::deploying_anim_index(20, 0x8000), 10);
    assert_eq!(super::deploying_anim_index(40, 0x8000), 20);
    assert!(super::deploying_anim_index(20, 0) < 16);
    assert!(super::deploying_anim_index(40, 0) < 32);
}

/// Phobos `0x7010C1` checks `BunkerLinkedItem` before
/// `UnitExt::HasAmmoToDeploy`, so an occupant may leave a tank bunker even
/// when its remaining ammo is outside `Ammo.DeployUnlockMinimumAmount=..
/// MaximumAmount=`.
#[test]
fn bunkered_unit_skips_the_ammo_deploy_lock() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nSpeed=6\nIsSimpleDeployer=yes\n\
         Ammo=5\nInitialAmmo=0\nAmmo.DeployUnlockMinimumAmount=1\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
         SpeedType=Hover\nMovementZone=Fly\n\
         [Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str("")).unwrap();
    assert!(rules.phobos());
    let mut sim = Simulation::with_seed(0);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("TANK", "Russians", 10, 10, 0, &rules)
        .unwrap();
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().ammo().unwrap().current(),
        0
    );
    assert!(
        !sim.can_deploy_slash_unload(id, &rules),
        "outside a bunker the ammo lock refuses deployment"
    );
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .bunker
        .set_bunker_link_for_test(
            crate::sim::docking::bunker_link::BunkerLink::Installed(999),
        );
    assert!(
        sim.can_deploy_slash_unload(id, &rules),
        "a tank-bunker occupant skips the ammo deploy lock"
    );
}

/// Phobos `Deploy.NoTiberium` only runs in the `Mission_Unload` harvester arm
/// (`Hooks.Unload.cpp`; `0x0073DEEB`), not `CanDeploySlashUnload @ 0x00700D50`.
/// A loaded miner with another deploy ability must still pass the command
/// admission and let the Mission_Unload branch decide.
#[test]
fn deploy_no_tiberium_does_not_refuse_can_deploy_slash_unload() {
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=LOADMINER\n\
         [LOADMINER]\nStrength=300\nSpeed=6\nHarvester=yes\nIsSimpleDeployer=yes\n\
         Deploy.NoTiberium=yes\nStorage=100\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str("")).unwrap();
    assert!(rules.phobos());
    let mut sim = Simulation::with_seed(0);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("LOADMINER", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let bale = crate::sim::miner::CargoBale {
        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
        resource_type: crate::sim::miner::ResourceType::Ore,
        value: 25,
    };
    assert!(
        sim.update_miner_for_test(id, |miner| miner.set_cargo_for_test(vec![bale]))
            .is_some(),
        "the Harvester type carries a Miner record"
    );
    assert!(
        sim.can_deploy_slash_unload(id, &rules),
        "Deploy.NoTiberium belongs to Mission_Unload, not CanDeploySlashUnload"
    );
}
