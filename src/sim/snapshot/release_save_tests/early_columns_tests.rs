//! Exercise both development and released saves with live mobile orders.
//! Cover the distinct stock and custom-session RNG policies.

use crate::assets::asset_manager::AssetManager;
use crate::map::entities::parse_map_entities;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::map::source::test_support::TestDirectory;
use crate::map::tile_variant_selector::TileVariantSelectorCache;
use crate::rules::asset_binding::{bind_rules_art_metadata, bind_rules_asset_closure};
use crate::rules::ini_parser::IniFile;
use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
use crate::rules::rule_policy::AllowWinTagsPolicy;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::drivers::SimDrivers;
use crate::sim::house_state::HouseState;
use crate::sim::rng::{MainRng, SimRng};
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::snapshot::player_restore::{
    PreparedPlayerSave, StagedPlayerSave, commit_restored_simulation,
};
use crate::sim::snapshot::repository::SaveRepository;
use crate::sim::snapshot::saved_local_view::{SavedLocalView, SavedPowerBar};
use crate::sim::snapshot::scenario_resources::{SavedMapMetadata, SavedScenarioResourcesRef};
use crate::sim::snapshot::{
    GameSnapshot, SNAPSHOT_ENVELOPE_VERSION, early_columns, retains_snapshot_continuation,
    snapshot_layout,
};
use crate::sim::world::Simulation;

/// Frozen current player save guarded against simultaneous
/// writer/reader layout drift.
const FROZEN_V3_FIXTURE: &str = "m2-epoch3-skirmish";

const EPOCH3_BASE_RULES_INI: &str = "\
[Clear]\n\
Buildable=yes\n\
Foot=100%\n\
Track=100%\n\
Wheel=100%\n\
[VehicleTypes]\n\
0=APC\n\
[APC]\n\
Strength=100\n\
Speed=8\n\
ROT=32\n\
Sight=4\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
MovementZone=Normal\n\
SpeedType=Track\n\
[BuildingTypes]\n\
0=POST\n\
[POST]\n\
Strength=200\n";

const EPOCH3_MAP_INI: &str = "\
[Map]\n\
Theater=TEMPERATE\n\
[Basic]\n\
Name=Milestone2\n\
[Structures]\n\
0=Americans,POST,256,9,12,0,None,0,0,0,0,0,None,None,None,0,0\n\
[Units]\n\
0=Americans,APC,192,9,9,128,Guard,None,0,-1,0,-1,1,1\n";

use super::{fixture, theater_assets};

fn fixture_owner() -> NativeRulesProcessOwner {
    NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str(EPOCH3_BASE_RULES_INI),
        None,
        IniFile::from_str(""),
        Default::default(),
        Default::default(),
    )
    .unwrap()
}

fn bind_temperate_assets(
    rules: &mut crate::rules::ruleset::RuleSet,
    art: &IniFile,
    assets: &AssetManager,
) {
    bind_rules_art_metadata(rules, art, assets, "tem", "TEMPERATE");
    bind_rules_asset_closure(
        rules,
        &[],
        &[],
        assets,
        "tem",
        "TEMPERATE",
        crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Saved,
    )
    .unwrap();
}

struct AuthoredWorld {
    bytes: Vec<u8>,
    map_hash: u64,
    apc_id: u64,
    runtime: SimRuntime,
}

/// Author a self-contained current player save with a live moving
/// APC, a live POST structure, non-zero RNG cursors, bound scenario resources,
/// local view, and a queued speed command due on tick 92.
fn author_world(
    mode: ScenarioGameMode,
    custom_policy: bool,
    assets: &mut AssetManager,
    owner: &mut NativeRulesProcessOwner,
) -> AuthoredWorld {
    let map_ini = IniFile::from_str(EPOCH3_MAP_INI);
    let prefix = if mode == ScenarioGameMode::Campaign {
        NativeScenarioRulesPrefix::Campaign(None)
    } else {
        NativeScenarioRulesPrefix::NonCampaign(None)
    };
    let (mut rules, _, _, _) = owner.load_scenario(prefix, &map_ini).unwrap().into_parts();
    bind_temperate_assets(&mut rules, owner.fixed_art(), assets);
    let theater =
        crate::map::theater::load_theater_with_bundled_ice(assets, "TEMPERATE", false, false)
            .unwrap()
            .expect("temperate theater");
    let mut resources = SimResources::new(rules);

    let mut sim = Simulation::with_seed(17);
    let mut template: ResolvedTerrainGrid = crate::map::resolved_terrain::test_flat_ground_grid(16);
    let saved_template = template.capture_saved_template().unwrap();
    let name = "compat.map";
    if custom_policy {
        let policy = mode
            .stock_rule_policy(None)
            .with_allow_win_tags(AllowWinTagsPolicy::RequireClear);
        sim.install_session_admission(mode, None, policy);
        assert!(retains_snapshot_continuation(sim.session()));
    } else {
        sim.install_session_mode(mode);
        assert!(!retains_snapshot_continuation(sim.session()));
    }
    let house = sim.intern("Americans");
    let mut state = HouseState::new(house, 0, None, true, 1000, 10);
    state.set_player_control_for_test(true);
    sim.register_house(state);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(house));
    let (width, height) = (template.width(), template.height());
    sim.session_mut_for_test()
        .set_map_name_for_test(name.to_owned());
    sim.session_mut_for_test()
        .set_theater_for_test("TEMPERATE".to_owned());
    sim.session_mut_for_test().set_map_width_for_test(width);
    sim.session_mut_for_test().set_map_height_for_test(height);
    sim.session_mut_for_test().set_tick_for_test(81);
    sim.session_mut_for_test().set_binary_frame_for_test(82);
    *sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    let mut tile_cache = TileVariantSelectorCache::default();
    let mut live_terrain = template.clone();
    {
        let mut main_rng = SimRng::new(1);
        let mut draw = || main_rng.next_u32();
        let mut selector = tile_cache.begin_load(&mut draw);
        live_terrain
            .finish_loaded_assets(
                &theater,
                assets,
                &resources.rules.terrain_rules,
                resources.rules.overlay_registry(),
                true,
                resources.rules.general.cliff_back_impassability,
                i32::from(width),
                &mut selector,
            )
            .unwrap();
    }
    template
        .bind_saved_template_assets(
            &theater,
            assets,
            &resources.rules.terrain_rules,
            resources.rules.overlay_registry(),
            true,
            resources.rules.general.cliff_back_impassability,
            tile_cache.selector(),
        )
        .unwrap();
    sim.install_resolved_terrain_for_new_map(live_terrain);
    sim.bind_tile_variant_selector(tile_cache.selector());
    sim.intern_rule_type_ids(&resources.rules);
    sim.resolve_type_handles(&resources.rules);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.publish_scenario_started();
    sim.separate_turn_streams(true);
    sim.run_commanders_idle_for_test();

    let map_entities = parse_map_entities(&map_ini, 4);
    assert_eq!(sim.spawn_from_map(&map_entities, Some(&resources.rules)), 2);
    assert!(sim.rebuild_dynamic_navigation(&resources.rules));
    let apc_id = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner().resolve(entity.type_ref()) == "APC")
        .map(|(id, _)| id)
        .expect("spawned APC");
    assert_eq!(sim.entities().health(apc_id).unwrap().current(), 75);
    let spawn_xy = apc_world_xy(&sim, apc_id);

    // Advance scenario and mapgen RNGs away from seed 0 so stock reset vs
    // custom retention is observable on the untouched restored simulation.
    for _ in 0..5 {
        sim.scenario_rng_mut_for_test().next_u32();
    }
    for _ in 0..3 {
        sim.mapgen_rng_mut_for_test().next_u32();
    }

    sim.queue_command(CommandEnvelope::new(
        house,
        82,
        Command::Move {
            entity_id: apc_id,
            target_rx: 14,
            target_ry: 14,
        },
    ));
    resources.terrain_template = Some(template);
    let mut runtime = SimRuntime {
        simulation: sim,
        resources: resources.into(),
    };
    for _ in 0..10 {
        let due = runtime.simulation.take_due_commands();
        runtime
            .advance_frame_for_tooling(&due, 67)
            .expect("advance pre-save ticks");
    }
    assert_eq!(runtime.simulation.session().tick(), 91);
    assert_ne!(
        apc_world_xy(&runtime.simulation, apc_id),
        spawn_xy,
        "pre-save APC must already be moving in-transit"
    );
    runtime.simulation.queue_command(CommandEnvelope::new(
        house,
        92,
        Command::SetGameSpeed { speed: 4 },
    ));

    let map_hash = map_ini.content_hash();
    let map = SavedMapMetadata::capture(
        map_hash,
        &crate::map::source::LoadedMapSource::LegacyFallback { label: name.into() },
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &[],
        &Default::default(),
        &Default::default(),
        &Default::default(),
        0,
        None,
        [-1, -1],
        false,
    );
    let mut saved = SavedScenarioResourcesRef::capture(
        &runtime.resources,
        owner.saved_scenario_rules().unwrap(),
        owner.fixed_art().content_hash(),
        saved_template,
        map.clone(),
    );
    let live = runtime.simulation.resolved_terrain().unwrap();
    saved.capture_live_cell_land(live).unwrap();

    let mut view =
        SavedLocalView::new([[0, 0]; 4], Vec::new(), false, None, Default::default()).unwrap();
    view.set_power_bar(SavedPowerBar {
        counts_surplus_output_drain: [0; 3],
        cached_output: 0,
        cached_drain: 0,
        flashes_remaining: 0,
        flash_timer: [-1, 0],
        animating: false,
    });
    view.set_radar_events(Default::default());
    view.set_lighting(crate::map::lighting::SavedCellLighting {
        cells: live.iter().map(|c| ((c.rx, c.ry), 1000, 0, 1000)).collect(),
    });

    let bytes = GameSnapshot::save_validated_with_presentation(
        &runtime.simulation,
        map_hash,
        runtime.resources.rules.simulation_config_hash(),
        "current player save",
        123,
        &[],
        &[],
        None,
        None,
        Some(&view),
        Some(&saved),
    )
    .unwrap();
    AuthoredWorld {
        bytes,
        map_hash,
        apc_id,
        runtime,
    }
}

fn prepare(
    repository: &SaveRepository,
    path: &std::path::Path,
    current_simulation: Option<&Simulation>,
    assets: &mut AssetManager,
    owner: &NativeRulesProcessOwner,
    main: &MainRng,
) -> PreparedPlayerSave {
    let bytes = repository.read(path).unwrap();
    let mut prepared = assets
        .prepare_saved_load(|assets| {
            StagedPlayerSave::load(&bytes, SimDrivers::NONE)?.prepare_world(
                current_simulation,
                main,
                owner,
                &TileVariantSelectorCache::default(),
                assets,
            )
        })
        .unwrap_or_else(|error| panic!("restoring {}: {error}", path.display()));
    prepared.simulation.run_commanders_idle_for_test();
    prepared
}

fn commit_runtime(
    mut loaded: PreparedPlayerSave,
    main: &MainRng,
) -> (SimRuntime, PreparedPlayerSaveMeta) {
    let dummy = SharedCellDummy::fresh();
    let selector = loaded.tile_cache.selector();
    let mut simulation = commit_restored_simulation(loaded.simulation, dummy.clone(), main);
    simulation.bind_tile_variant_selector(selector.clone());
    let template = loaded.resources.terrain_template.as_mut().unwrap();
    template.bind_shared_cell_dummy(dummy);
    template.bind_tile_variant_selector(selector);
    let runtime = SimRuntime {
        simulation,
        resources: loaded.resources.into(),
    };
    let meta = PreparedPlayerSaveMeta {
        processed_rules: loaded.processed_rules,
        map: loaded.map,
        sinking_waterlines: loaded.sinking_waterlines,
        anim_intensities: loaded.anim_intensities,
        saved_sidebar_order: loaded.saved_sidebar_order,
        tactical_view: loaded.tactical_view,
        local_view: loaded.local_view,
    };
    (runtime, meta)
}

struct PreparedPlayerSaveMeta {
    processed_rules: crate::rules::native_processing::ProcessedRulesLayers,
    map: SavedMapMetadata,
    sinking_waterlines: Vec<(u64, i16)>,
    anim_intensities: Vec<(u64, i32)>,
    saved_sidebar_order: Option<crate::sim::snapshot::SavedSidebarOrder>,
    tactical_view: Option<crate::sim::snapshot::SavedTacticalView>,
    local_view: SavedLocalView,
}

fn assert_state_hash_eq(actual: &Simulation, expected: &Simulation, label: &str) {
    let actual_hash = actual.state_hash();
    let expected_hash = expected.state_hash();
    if actual_hash != expected_hash {
        let diffs: Vec<(&'static str, u64, u64)> = actual
            .state_hash_owners()
            .into_iter()
            .zip(expected.state_hash_owners())
            .filter_map(|((name, a), (_, b))| (a != b).then_some((name, a, b)))
            .collect();
        panic!(
            "{label}: state_hash mismatch (actual={actual_hash:#x}, expected={expected_hash:#x}); differing owners: {diffs:?}"
        );
    }
}

fn apc_world_xy(sim: &Simulation, apc_id: u64) -> [i32; 2] {
    let entity = sim.entities().get(apc_id).expect("live APC");
    crate::sim::movement::ground_pose::position_world_xy(&entity.position)
}

fn assert_apc_matches(actual: &Simulation, expected: &Simulation, apc_id: u64) {
    let (got, got_hot) = actual
        .entities()
        .get_with_hot(apc_id)
        .expect("reloaded APC");
    let (want, want_hot) = expected
        .entities()
        .get_with_hot(apc_id)
        .expect("reference APC");
    assert!(got_hot.status().is_object_alive() && !got_hot.status().in_limbo());
    assert_eq!(apc_world_xy(actual, apc_id), apc_world_xy(expected, apc_id));
    assert_eq!(got_hot.health().current(), want_hot.health().current());
    assert_eq!(
        actual
            .entities()
            .body_facing_current(apc_id, actual.session().binary_frame()),
        expected
            .entities()
            .body_facing_current(apc_id, expected.session().binary_frame())
    );
    assert_eq!(got_hot.mission().current(), want_hot.mission().current());
    assert_eq!(got.owner(), want.owner());
    assert_eq!(got.type_ref(), want.type_ref());
    assert_eq!(got.locomotor, want.locomotor);
}

fn save_runtime(
    runtime: &SimRuntime,
    map_hash: u64,
    owner: &NativeRulesProcessOwner,
    processed_rules: &crate::rules::native_processing::ProcessedRulesLayers,
    map: &SavedMapMetadata,
    local_view: &SavedLocalView,
    sinking_waterlines: &[(u64, i16)],
    anim_intensities: &[(u64, i32)],
    saved_sidebar_order: Option<&crate::sim::snapshot::SavedSidebarOrder>,
    tactical_view: Option<&crate::sim::snapshot::SavedTacticalView>,
) -> Vec<u8> {
    let terrain = runtime
        .resources
        .terrain_template
        .as_ref()
        .unwrap()
        .capture_user_saved_template(runtime.simulation.resolved_terrain().unwrap())
        .unwrap();
    let resources = SavedScenarioResourcesRef::capture(
        &runtime.resources,
        processed_rules,
        owner.fixed_art().content_hash(),
        terrain,
        map.clone(),
    );
    GameSnapshot::save_validated_with_presentation(
        &runtime.simulation,
        map_hash,
        runtime.resources.rules.simulation_config_hash(),
        "resumed",
        124,
        sinking_waterlines,
        anim_intensities,
        saved_sidebar_order,
        tactical_view,
        Some(local_view),
        Some(&resources),
    )
    .unwrap()
}

#[test]
fn frozen_v3_player_save_loads_resumes_and_matches_stock_writer() {
    crate::test_fixture::on_game_stack(|| {
        for (name, layout) in [
            (FROZEN_V3_FIXTURE, early_columns::INITIAL_EPOCH_3),
            ("m2-epoch3-corridor", early_columns::BEFORE_PACING),
            ("m2-epoch3-corridor", early_columns::BEFORE_ADAPTIVE),
        ] {
            check_frozen_resume(name, layout);
        }
    });
}

fn check_frozen_resume(fixture_name: &str, layout: u32) {
    let mut frozen_bytes = fixture(fixture_name);
    if layout == early_columns::BEFORE_ADAPTIVE {
        // With no coordinated move pending the two captured bodies are
        // identical. Pin the entire second file by its writer's digest.
        frozen_bytes[12..16].copy_from_slice(&layout.to_le_bytes());
        assert_eq!(
            crate::util::sha256::sha256_hex(&frozen_bytes),
            "3ba84f4b45f4077870af30325f2b07af8755a449e9d98eae900f2b8eb4a5a491"
        );
    }
    let header = GameSnapshot::read_header(&frozen_bytes)
        .expect("the current epoch-3 writer must admit its frozen player save");
    assert_eq!(header.envelope_version, 3);
    assert!(header.is_compatible());
    assert_eq!(header.map_name, "compat.map");
    assert_eq!(header.tick, 91);
    assert_eq!(header.layout, layout);

    let directory = TestDirectory::new("frozen-v3-resume");
    let mut assets = theater_assets(&directory);
    let mut owner = fixture_owner();
    let repository = SaveRepository::at(directory.path().join("saves"));
    let source = repository
        .write_named("frozen-v3.sav", &frozen_bytes)
        .unwrap();
    let main = MainRng::new(1);

    let loaded = prepare(&repository, &source, None, &mut assets, &owner, &main);
    let (mut runtime, meta) = commit_runtime(loaded, &main);

    // Stock player load resets Scenario RNG to Seed(0) on the untouched loaded world.
    assert_eq!(
        runtime.simulation.rng_state().scenario,
        SimRng::new(0).logical_state(),
        "stock frozen load must reset Scenario RNG to Seed(0)"
    );
    assert_eq!(runtime.simulation.session().tick(), 91);
    assert_eq!(runtime.simulation.session().game_options().game_speed, 1);

    let apc_id = runtime
        .simulation
        .entities()
        .iter_sorted()
        .find(|(_, entity)| runtime.simulation.interner().resolve(entity.type_ref()) == "APC")
        .map(|(id, _)| id)
        .expect("frozen v3 save contains a live APC");
    let start_xy = apc_world_xy(&runtime.simulation, apc_id);
    assert_eq!(
        runtime
            .simulation
            .entities()
            .health(apc_id)
            .unwrap()
            .current(),
        75
    );

    let due = runtime.simulation.take_due_commands();
    runtime.advance_frame_for_tooling(&due, 67).unwrap();
    assert_eq!(runtime.simulation.session().tick(), 92);
    assert_eq!(runtime.simulation.session().game_options().game_speed, 4);

    // Advance several ticks so the live APC moves and advances scenario RNG.
    for _ in 0..8 {
        runtime.advance_frame_for_tooling(&[], 67).unwrap();
    }
    let moved_xy = apc_world_xy(&runtime.simulation, apc_id);
    assert_ne!(moved_xy, start_xy, "resumed APC must progress across ticks");
    runtime.simulation.scenario_rng_mut_for_test().next_u32();
    assert_ne!(
        runtime.simulation.rng_state().scenario,
        SimRng::new(0).logical_state()
    );

    // Re-save, live-reload, assert stock reset on the untouched reload, and
    // align only the reference world before checking continued parity.
    let resumed_bytes = save_runtime(
        &runtime,
        header.map_hash,
        &owner,
        &meta.processed_rules,
        &meta.map,
        &meta.local_view,
        &meta.sinking_waterlines,
        &meta.anim_intensities,
        meta.saved_sidebar_order.as_ref(),
        meta.tactical_view.as_ref(),
    );
    let resumed_header = GameSnapshot::read_header(&resumed_bytes).unwrap();
    assert!(resumed_header.is_compatible());
    assert_eq!(resumed_header.layout, snapshot_layout());
    if let Ok(stock) = std::env::var("VERA20K_STOCK_WRITER_LAYOUT") {
        assert_eq!(
            resumed_header.layout,
            stock.parse::<u32>().unwrap(),
            "stock writer layout"
        );
    }
    let resumed_path = repository
        .write_named("resumed.sav", &resumed_bytes)
        .unwrap();
    owner.install_saved_scenario_rules(meta.processed_rules);
    let reloaded = prepare(
        &repository,
        &resumed_path,
        Some(&runtime.simulation),
        &mut assets,
        &owner,
        &main,
    );
    let (mut reloaded_runtime, _) = commit_runtime(reloaded, &main);

    assert_eq!(
        reloaded_runtime.simulation.rng_state().scenario,
        SimRng::new(0).logical_state(),
        "untouched stock reload must reset Scenario RNG to Seed(0)"
    );
    runtime
        .simulation
        .align_reference_for_stock_player_load_for_test(&runtime.resources.rules);
    assert_state_hash_eq(
        &reloaded_runtime.simulation,
        &runtime.simulation,
        "frozen v3 re-save reload",
    );
    assert_apc_matches(&reloaded_runtime.simulation, &runtime.simulation, apc_id);

    for _ in 0..6 {
        runtime.advance_frame_for_tooling(&[], 67).unwrap();
        reloaded_runtime.advance_frame_for_tooling(&[], 67).unwrap();
    }
    assert_ne!(apc_world_xy(&reloaded_runtime.simulation, apc_id), moved_xy);
    assert_state_hash_eq(
        &reloaded_runtime.simulation,
        &runtime.simulation,
        "frozen v3 re-save continuation",
    );
    assert_apc_matches(&reloaded_runtime.simulation, &runtime.simulation, apc_id);
}

#[test]
fn milestone2_stock_player_save_resets_rng_and_continues_live_entity() {
    crate::test_fixture::on_game_stack(|| {
        for mode in [ScenarioGameMode::Skirmish, ScenarioGameMode::Campaign] {
            let directory = TestDirectory::new(&format!("m2-stock-{mode:?}"));
            let mut assets = theater_assets(&directory);
            let mut owner = fixture_owner();
            let mut authored = author_world(mode, false, &mut assets, &mut owner);
            let header = GameSnapshot::read_header(&authored.bytes)
                .expect("Stock save header must be admitted");
            assert_eq!(header.envelope_version, SNAPSHOT_ENVELOPE_VERSION);
            assert!(header.is_compatible());
            assert_ne!(
                authored.runtime.simulation.rng_state().scenario,
                SimRng::new(0).logical_state(),
                "pre-save stock world must start with a non-zero Scenario RNG cursor"
            );

            let repository = SaveRepository::at(directory.path().join("saves"));
            let path = repository
                .write_named("stock-reload.sav", &authored.bytes)
                .unwrap();
            let main = MainRng::new(1);
            let loaded = prepare(
                &repository,
                &path,
                Some(&authored.runtime.simulation),
                &mut assets,
                &owner,
                &main,
            );
            let (mut reloaded_runtime, _) = commit_runtime(loaded, &main);

            // Assert stock reset directly on the untouched loaded simulation;
            // align ONLY the reference world before comparing continuation hashes.
            assert_eq!(
                reloaded_runtime.simulation.rng_state().scenario,
                SimRng::new(0).logical_state(),
                "{mode:?}: stock player load must reset Scenario RNG to Seed(0)"
            );
            assert_eq!(reloaded_runtime.simulation.session().game_mode(), mode);
            assert_eq!(reloaded_runtime.simulation.session().tick(), 91);
            assert_apc_matches(
                &reloaded_runtime.simulation,
                &authored.runtime.simulation,
                authored.apc_id,
            );

            authored
                .runtime
                .simulation
                .align_reference_for_stock_player_load_for_test(&authored.runtime.resources.rules);
            assert_state_hash_eq(
                &reloaded_runtime.simulation,
                &authored.runtime.simulation,
                "stock immediate reload",
            );

            let saved_xy = apc_world_xy(&reloaded_runtime.simulation, authored.apc_id);
            for _ in 0..10 {
                let ref_due = authored.runtime.simulation.take_due_commands();
                let loaded_due = reloaded_runtime.simulation.take_due_commands();
                authored
                    .runtime
                    .advance_frame_for_tooling(&ref_due, 67)
                    .unwrap();
                reloaded_runtime
                    .advance_frame_for_tooling(&loaded_due, 67)
                    .unwrap();
            }
            assert_eq!(
                reloaded_runtime
                    .simulation
                    .session()
                    .game_options()
                    .game_speed,
                4
            );
            assert_ne!(
                apc_world_xy(&reloaded_runtime.simulation, authored.apc_id),
                saved_xy,
                "{mode:?}: live APC must keep moving after reload"
            );
            assert_state_hash_eq(
                &reloaded_runtime.simulation,
                &authored.runtime.simulation,
                "stock post-reload continuation",
            );
            assert_apc_matches(
                &reloaded_runtime.simulation,
                &authored.runtime.simulation,
                authored.apc_id,
            );
        }
    });
}

#[test]
fn milestone2_custom_player_save_retains_rng_and_continues_live_entity() {
    crate::test_fixture::on_game_stack(|| {
        let directory = TestDirectory::new("m2-custom-continuation");
        let mut assets = theater_assets(&directory);
        let mut owner = fixture_owner();
        let mut authored = author_world(ScenarioGameMode::Skirmish, true, &mut assets, &mut owner);
        let expected_rng = authored.runtime.simulation.rng_state();
        assert_ne!(expected_rng.scenario, SimRng::new(0).logical_state());
        assert_ne!(expected_rng.mapgen, SimRng::new(0).logical_state());

        let repository = SaveRepository::at(directory.path().join("saves"));
        let path = repository
            .write_named("custom-reload.sav", &authored.bytes)
            .unwrap();
        let main = MainRng::new(1);

        // Reload over a distinct outgoing simulation with different seed/RNGs
        // to prove custom load restores the saved Scenario and MapGen cursors.
        let mut outgoing = Simulation::with_seed(999);
        outgoing.scenario_rng_mut_for_test().next_u32();
        outgoing.mapgen_rng_mut_for_test().next_u32();
        let loaded = prepare(
            &repository,
            &path,
            Some(&outgoing),
            &mut assets,
            &owner,
            &main,
        );
        let (mut reloaded_runtime, meta) = commit_runtime(loaded, &main);

        // Neither world's RNG is overwritten: custom load must retain both cursors verbatim.
        let restored_rng = reloaded_runtime.simulation.rng_state();
        assert_eq!(restored_rng.scenario, expected_rng.scenario);
        assert_eq!(restored_rng.mapgen, expected_rng.mapgen);
        assert_eq!(
            reloaded_runtime.simulation.session().seed(),
            authored.runtime.simulation.session().seed()
        );
        assert_state_hash_eq(
            &reloaded_runtime.simulation,
            &authored.runtime.simulation,
            "custom immediate reload",
        );
        assert_apc_matches(
            &reloaded_runtime.simulation,
            &authored.runtime.simulation,
            authored.apc_id,
        );

        let saved_xy = apc_world_xy(&reloaded_runtime.simulation, authored.apc_id);
        for _ in 0..10 {
            let ref_due = authored.runtime.simulation.take_due_commands();
            let loaded_due = reloaded_runtime.simulation.take_due_commands();
            authored
                .runtime
                .advance_frame_for_tooling(&ref_due, 67)
                .unwrap();
            reloaded_runtime
                .advance_frame_for_tooling(&loaded_due, 67)
                .unwrap();
        }
        assert_eq!(
            reloaded_runtime
                .simulation
                .session()
                .game_options()
                .game_speed,
            4
        );
        assert_ne!(
            apc_world_xy(&reloaded_runtime.simulation, authored.apc_id),
            saved_xy,
            "custom match live APC must keep moving after reload"
        );
        assert_eq!(
            reloaded_runtime.simulation.rng_state().scenario,
            authored.runtime.simulation.rng_state().scenario
        );
        assert_eq!(
            reloaded_runtime.simulation.rng_state().mapgen,
            authored.runtime.simulation.rng_state().mapgen
        );
        assert_state_hash_eq(
            &reloaded_runtime.simulation,
            &authored.runtime.simulation,
            "custom post-reload continuation",
        );
        assert_apc_matches(
            &reloaded_runtime.simulation,
            &authored.runtime.simulation,
            authored.apc_id,
        );

        // Also confirm a second round-trip of the advanced custom match stays exact.
        let second_bytes = save_runtime(
            &reloaded_runtime,
            authored.map_hash,
            &owner,
            &meta.processed_rules,
            &meta.map,
            &meta.local_view,
            &meta.sinking_waterlines,
            &meta.anim_intensities,
            meta.saved_sidebar_order.as_ref(),
            meta.tactical_view.as_ref(),
        );
        let second_path = repository
            .write_named("custom-reload-2.sav", &second_bytes)
            .unwrap();
        let second_loaded = prepare(
            &repository,
            &second_path,
            Some(&outgoing),
            &mut assets,
            &owner,
            &main,
        );
        let (mut second_runtime, _) = commit_runtime(second_loaded, &main);
        assert_state_hash_eq(
            &second_runtime.simulation,
            &authored.runtime.simulation,
            "custom second reload",
        );
        for _ in 0..5 {
            authored.runtime.advance_frame_for_tooling(&[], 67).unwrap();
            second_runtime.advance_frame_for_tooling(&[], 67).unwrap();
        }
        assert_state_hash_eq(
            &second_runtime.simulation,
            &authored.runtime.simulation,
            "custom second continuation",
        );
    });
}
