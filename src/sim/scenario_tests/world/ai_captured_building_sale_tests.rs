//! Stock Engineer capture followed by the computer's Building4492D7 sale.
//!
//! Physical rules, ART, map and launch houses feed ordinary command/frame owners.
//! The finished plant and Engineer are constructed at supplied clear sites; the
//! computer's unrelated base-building/strategy work is held inactive. The AI
//! Capture order supplies both Target and Destination, as the Engineer Hunt arm
//! (4D53BA..4D53F4/4D548F..4D54B9) does. Autonomous Team/Hunt generation and a
//! whole original-engine match are outside this Rust composition regression.

use crate::headless_scenario::{HeadlessScenario, battle_session, load_session};
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseAiActivationLatches;
use crate::sim::intern::InternedId;
use crate::sim::light_sources::rebuild_lighting_sources_after_load;
use crate::sim::mission::MissionType;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::timer::CdTimer;
use crate::sim::world::SnapshotProcessState;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::sim_state_access::install_fresh_process_main;
use crate::sim::world::sim_state_access::publish_scenario_started;
use crate::sim::world::sim_state_access::reconstruct_cellclass_dummy_for_map_resize;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition};

const MAP: &str = "XMP03T4.MAP";
const PLANT_CELL: (u16, u16) = (31, 89);
const ENGINEER_CELL: (u16, u16) = (27, 89);
const FRAME_LIMIT: usize = 1200;

fn stock_scene() -> (HeadlessScenario, InternedId, InternedId) {
    let (root, _) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("run with RA2_DIR and VERA20K_REQUIRE_RETAIL_ASSETS=1");
    let mut launch = battle_session(MAP, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
    launch.local_slot_mut().start_position = LaunchStartPosition::Position(0);
    launch.opponents[0].start_position = LaunchStartPosition::Position(1);
    launch.options.unit_count = 0;
    launch.options.bases = true;
    launch.options.crates = false;
    launch.options.short_game = false;
    launch.options.multi_engineer = false;
    let mut scene = load_session(&root, MAP, 0x4492_D7, launch).expect("retail Battle loads");
    let sim = &mut scene.runtime.simulation;
    sim.hash_state_every(std::num::NonZeroU64::new(10_000).unwrap(),
    );
    let human = sim.test_parts().session.current_house().unwrap();
    assert!(sim.test_parts().houses[&human].is_human());
    let computers: Vec<_> = sim
        .test_parts().houses
        .iter()
        .filter_map(|(&id, house)| {
            (!house.is_human() && !house.player_control() && !house.multiplay_passive())
                .then_some(id)
        })
        .collect();
    assert_eq!(computers.len(), 1, "one genuine launch computer House");
    let computer = computers[0];
    let country = sim.test_parts().houses[&computer].country().unwrap();
    assert_eq!(sim.test_parts().interner.resolve(country), "Russians");
    assert!(!sim.test_parts().houses[&computer].is_human());
    // This explicit AI prior prevents an unrelated base rollout or no-factory
    // fire sale. It changes none of the human/player/passive capture-sale gates.
    // Both actual starting MCVs remain alive, so neither House is eliminated.
    assert!(scene.runtime.resources.rules.general.iq_production > 0);
    let frame = sim.test_parts_mut().session.binary_frame() as i32;
    let house = sim.test_parts_mut().houses.get_mut(&computer).unwrap();
    house.set_current_iq_for_test(0);
    house.set_ai_activation_for_test(HouseAiActivationLatches::default());
    house.set_strategy_timer_for_test(CdTimer::started(frame, 20_000));
    for owner in [human, computer] {
        let starters: Vec<_> = sim
            .entities()
            .iter_sorted()
            .filter(|(_, entity)| entity.owner() == owner)
            .collect();
        assert_eq!(starters.len(), 1, "only the lobby's MCV is supplied");
        assert!(matches!(
            sim.test_parts().interner.resolve(starters[0].1.type_ref()),
            "AMCV" | "SMCV"
        ));
    }
    let rules = &scene.runtime.resources.rules;
    let plant = rules.object("GAPOWR").unwrap();
    assert_eq!((plant.strength, plant.cost, plant.soylent), (750, 800, 0));
    assert!(plant.capturable && rules.has_buildup("GAPOWR"));
    assert!(rules.object("SENGINEER").unwrap().engineer);
    (scene, human, computer)
}

fn place_plant(scene: &mut HeadlessScenario, owner: InternedId) -> u64 {
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    assert!(crate::sim::build_site::can_place_building_at(
        runtime.simulation.playfield_bounds(),
        runtime.simulation.object_placement_scope_depth(),
        &runtime.simulation.test_parts().substrate.occupancy,
        &runtime.simulation.test_parts().substrate.raw_cell_occupation,
        &runtime.simulation.test_parts().substrate.entities,
        &runtime.simulation.test_parts().interner,
        &runtime.simulation.test_parts().terrain_objects,
        &runtime.simulation.test_parts().session,
        &runtime.simulation.test_parts().debug_tools,
        &runtime.simulation.test_parts().houses,
        runtime.simulation.test_parts().map.resolved_terrain.as_ref(),
        runtime.simulation.test_parts().map.overlay_grid.as_ref(),
        rules,
        Some(runtime.resources.rules.overlay_registry()),
        rules.object("GAPOWR").unwrap(),
        (PLANT_CELL.0 as i16, PLANT_CELL.1 as i16),
        Some(owner),
        None,
        None,
    ));
    let name = runtime.simulation.test_parts().interner.resolve(owner).to_owned();
    let plant = runtime
        .simulation
        .spawn_object_with_overlay_registry(
            "GAPOWR",
            &name,
            PLANT_CELL.0,
            PLANT_CELL.1,
            0,
            rules,
            runtime.resources.rules.overlay_registry(),
        )
        .expect("ordinary constructor/Unlimbo at a clear stock map site");
    let (entity, hot) = runtime.simulation.entities().get_with_hot(plant).unwrap();
    assert_eq!(entity.initial_owner(), owner);
    assert_eq!(hot.health().current(), 750);
    plant
}

fn advance(scene: &mut HeadlessScenario) {
    let due = scene.runtime.simulation.take_due_commands();
    scene.runtime.advance_frame_for_tooling(&due, 22).unwrap();
}

fn capture_by_walking(scene: &mut HeadlessScenario, owner: InternedId, plant: u64) {
    let runtime = &mut scene.runtime;
    let human = runtime.simulation.test_parts().houses[&owner].is_human();
    let name = runtime.simulation.test_parts().interner.resolve(owner).to_owned();
    let engineer = runtime
        .simulation
        .spawn_object_with_overlay_registry(
            if human { "ENGINEER" } else { "SENGINEER" },
            &name,
            ENGINEER_CELL.0,
            ENGINEER_CELL.1,
            0,
            &runtime.resources.rules,
            runtime.resources.rules.overlay_registry(),
        )
        .expect("stock Engineer constructor and Walk Unlimbo");
    let command = if human {
        Command::CaptureBuilding {
            engineer_id: engineer,
            target_building_id: plant,
        }
    } else {
        // The human click wrapper supplies Target=NULL. AI Mission_Capture
        // interprets that as no target and queues Hunt (4D4C14..4D4C6B), so use
        // the actual two-token AI order boundary, without writing mission/NavCom.
        Command::MegaMission {
            entity_id: engineer,
            mission: MissionType::Capture,
            target: Some(TargetKind::Entity(plant)),
            destination: Some(TargetKind::Entity(plant)),
        }
    };
    if human {
        runtime.simulation.queue_command(CommandEnvelope::new(
            owner,
            runtime.simulation.test_parts().session.tick(),
            command,
        ));
    } else {
        // This fixture supplies an AI class order, not a player EventClass.
        // Execute_DoList skips an AI House without PlayerControl; drive the
        // existing class/mission receiver at this setup boundary instead.
        assert!(
            (runtime.simulation.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                &name,
                &command,
                &runtime.resources.rules,
                Some(runtime.resources.rules.overlay_registry()),
                &mut crate::sim::world::FrameEffects::default(),
            ))
            .is_ok()
        );
    }
    let mut walked = false;
    for _ in 0..FRAME_LIMIT {
        advance(scene);
        let sim = scene.sim();
        if let Some(entity) = sim.entities().get(engineer) {
            walked |= (entity.position.rx(), entity.position.ry()) != ENGINEER_CELL;
        }
        if sim
            .entities()
            .get(plant)
            .is_some_and(|entity| entity.owner() == owner)
        {
            assert!(walked, "capture must follow observed Walk displacement");
            assert!(
                !sim.entities().contains(engineer),
                "spent Engineer retires in the frame"
            );
            return;
        }
    }
    let engineer_state = scene.sim().entities().get_with_hot(engineer).map(|(entity, hot)| {
        (
            (entity.position.rx(), entity.position.ry()),
            hot.mission().current(),
            hot.mission().queued(),
            entity.navigation.nav_com(),
            hot.attack_target().target(),
        )
    });
    panic!("stock Engineer did not capture after {FRAME_LIMIT} frames: {engineer_state:?}");
}

#[test]
#[ignore = "physical retail Battle, stock Engineer Walk capture and complete building sale"]
fn stock_computer_capture_walks_then_sells_and_refunds_the_new_owner() {
    let (mut scene, human, computer) = stock_scene();
    let plant = place_plant(&mut scene, human);
    let credits_before =
        [human, computer].map(|owner| scene.sim().test_parts().houses[&owner].economy().credits());
    capture_by_walking(&mut scene, computer, plant);
    let (captured, captured_hot) = scene.sim().entities().get_with_hot(plant).unwrap();
    assert_eq!(captured.initial_owner(), human);
    assert_eq!(
        captured_hot.mission().effective().known(),
        Some(MissionType::Selling)
    );
    let mut visited_selling = captured_hot.mission().current().known() == Some(MissionType::Selling);
    for _ in 0..FRAME_LIMIT {
        advance(&mut scene);
        let Some(mission) = scene.sim().entities().mission(plant) else {
            break;
        };
        visited_selling |= mission.current().known() == Some(MissionType::Selling);
    }
    assert!(
        visited_selling,
        "the ordinary Building Selling handler must run"
    );
    assert!(
        !scene.sim().entities().contains(plant),
        "build-down must finish and remove the plant"
    );
    assert_eq!(
        scene.sim().test_parts().houses[&human].economy().credits(),
        credits_before[0]
    );
    // Computer GetRefund does not apply the human RefundPercent. GAPOWR has
    // Cost=800, Soylent=0, and this Russia House has no Industrial Plant.
    assert_eq!(
        scene.sim().test_parts().houses[&computer].economy().credits(),
        credits_before[1] + 800
    );
    for _ in 0..30 {
        advance(&mut scene);
    }
    assert_eq!(
        scene.sim().test_parts().houses[&computer].economy().credits(),
        credits_before[1] + 800,
        "sale settlement is not repeated after retirement"
    );
}

#[test]
#[ignore = "physical retail capture history, validated save/load and computer recapture"]
fn stock_computer_recapture_after_load_keeps_its_original_building() {
    let (mut scene, human, computer) = stock_scene();
    let restore_terrain = scene.sim().test_parts().map.resolved_terrain.as_ref().unwrap().clone();
    let plant = place_plant(&mut scene, computer);
    let credits_before =
        [human, computer].map(|owner| scene.sim().test_parts().houses[&owner].economy().credits());
    capture_by_walking(&mut scene, human, plant);
    let (captured, captured_hot) = scene.sim().entities().get_with_hot(plant).unwrap();
    assert_eq!(
        (captured.owner(), captured.initial_owner()),
        (human, computer)
    );
    assert_ne!(
        captured_hot.mission().effective().known(),
        Some(MissionType::Selling)
    );

    // Retain the real live-process/map authorities and validate normal restore.
    // This checks retained ownership history, not native SAV bytes or equality
    // with uninterrupted Scenario RNG (native load deliberately reseeds it).
    let map_hash = scene.map.ini.content_hash();
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    let bytes = GameSnapshot::save_validated(
        &runtime.simulation,
        map_hash,
        rules.simulation_config_hash(),
        "captured plant",
        0,
    );
    let mut restored = GameSnapshot::load_validated(
        &bytes,
        map_hash,
        rules.simulation_config_hash(),
        runtime.simulation.test_parts().session.map_name(),
    )
    .unwrap()
    .sim;
    { let __tp = restored.test_parts_mut(); retain_process_state_for_load(
        __tp.substrate.raw_cell_occupation,
        __tp.session,
        __tp.main_rng,
        __tp.mapgen_rng,
        __tp.map.resolved_terrain,
        __tp.map.shared_cell_dummy,
        SnapshotProcessState::Live(&runtime.simulation),
    ) };
    restored.bind_shared_cell_dummy(crate::map::resolved_terrain::SharedCellDummy::fresh());
    { let __tp = restored.test_parts_mut(); reconstruct_cellclass_dummy_for_map_resize(
        __tp.substrate.raw_cell_occupation,
        __tp.substrate.base_reservations,
        __tp.map.resolved_terrain.as_ref(),
        &*__tp.map.shared_cell_dummy,
        __tp.trigger_runtime,
    ) };
    restored.restore_after_snapshot_load().unwrap();
    crate::sim::production::validate_restored_factory_state(
        &restored.test_parts().substrate.entities,
        &restored.test_parts().substrate.slave_managers,
        &restored.test_parts().substrate.spawn_managers,
        &restored.test_parts().interner,
        &restored.test_parts().production,
        rules,
    )
    .unwrap();
    restored.rebuild_caches_after_load(
        restore_terrain,
        runtime.simulation.terrain_speed_config().clone(),
        rules,
    );
    restored
        .restore_map_authority_after_snapshot_load(
            rules,
            runtime.resources.rules.overlay_registry(),
            None,
        )
        .unwrap();
    intern_rule_type_ids(&mut restored.test_parts_mut().interner, rules);
    restored.resolve_type_handles(rules);
    { let __tp = restored.test_parts_mut(); rebuild_lighting_sources_after_load(
        &*__tp.substrate.entities,
        &*__tp.interner,
        &*__tp.session,
        __tp.lighting_sources,
        rules,
    ) };
    // PreparedLoad commits the candidate's dummy fields onto the retained
    // identity, then resumes Main and publishes the scenario-started latch.
    let live_dummy = { let __tp = runtime.simulation.test_parts_mut(); effective_shared_cell_dummy(
        __tp.map.resolved_terrain.as_ref(),
        &*__tp.map.shared_cell_dummy,
    ) };
    { let __tp = restored.test_parts_mut(); live_dummy.adopt_prepared_load_state(&effective_shared_cell_dummy(
        __tp.map.resolved_terrain.as_ref(),
        &*__tp.map.shared_cell_dummy,
    )) };
    restored.bind_shared_cell_dummy(live_dummy);
    // No app process cell here: the install writes a stand-in nothing reads.
    install_fresh_process_main(&restored.test_parts_mut().main_rng, &crate::sim::rng::MainRng::new(0));
    publish_scenario_started(&mut restored.test_parts_mut().session);
    let plant_after_load = restored.entities().get(plant).unwrap();
    assert_eq!(
        (plant_after_load.owner(), plant_after_load.initial_owner()),
        (human, computer)
    );
    runtime.replace_simulation(restored);

    capture_by_walking(&mut scene, computer, plant);
    for _ in 0..120 {
        advance(&mut scene);
    }
    let (recaptured, recaptured_hot) = scene
        .sim()
        .entities()
        .get_with_hot(plant)
        .expect("constructor House keeps its recapture");
    assert_eq!(
        (recaptured.owner(), recaptured.initial_owner()),
        (computer, computer)
    );
    assert_ne!(
        recaptured_hot.mission().effective().known(),
        Some(MissionType::Selling)
    );
    assert_eq!(recaptured_hot.health().current(), 750);
    assert_eq!(
        [human, computer].map(|owner| scene.sim().test_parts().houses[&owner].economy().credits()),
        credits_before,
        "neither capture of the retained plant pays a sale refund"
    );
}
