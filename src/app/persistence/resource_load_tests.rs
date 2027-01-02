//! Connected, GPU-free resource preparation through the production saved-load
//! owner. The small authored worlds use retail Rules/ART/Battle/theater assets;
//! their setup is a persistence fixture, not a second fresh-scenario loader or
//! a native whole-world startup comparison.

use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::map::source::{LoadedMap, test_support::TestDirectory};
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{retail_assets, retail_rules_owner};
use crate::sim::rng::SimRng;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::snapshot::saved_local_view::{SavedLocalView, SavedLocalViewError, SavedPowerBar};
use crate::sim::snapshot::scenario_resources::SavedScenarioResourcesRef;
use crate::util::save_codec;

const LOAD_CLOCK_MS: u64 = 16_000;
const SAVED_ELAPSED_BUCKETS: u32 = 180;
const MISSING_FOLLOW_ID: u64 = 0xBAD_F011;

/// Optional local replay of a player's save with their installed retail assets.
#[cfg(not(feature = "phobos"))]
#[test]
#[ignore = "requires VERA20K_VERIFY_PLAYER_SAVE and its matching RA2_DIR"]
fn external_player_save_resumes_and_saves_again() {
    crate::test_fixture::on_game_stack(|| {
        let source =
            std::env::var_os("VERA20K_VERIFY_PLAYER_SAVE").expect("set the input save path");
        let bytes = std::fs::read(&source).expect("read player save");
        let header = GameSnapshot::read_metadata(&bytes).expect("read player save header");
        let directory = TestDirectory::new("external-player-save");
        let repository = SaveRepository::at(directory.path().to_owned());
        let copy = repository.write_named("input.sav", &bytes).unwrap();
        drop(bytes);
        let (_, mut assets) = retail_assets().expect("set RA2_DIR to the matching assets");
        let mut owner = retail_rules_owner(&assets);
        let player = std::cell::Cell::new(None);
        resume_client_player_file(
            &repository,
            &copy,
            &mut assets,
            &mut owner,
            &MainRng::new(1),
            |runtime| {
                let session = runtime.simulation.session();
                assert_eq!(session.map_name(), header.map_name);
                assert_eq!(session.tick(), header.tick);
                player.set(Some(session.current_house().expect("saved player House")));
                let due = runtime.simulation.take_due_commands();
                runtime
                    .advance_frame_for_tooling(&due, 67)
                    .expect("advance resumed game");
                assert_eq!(runtime.simulation.session().tick(), header.tick + 1);
            },
            |sim| {
                assert_eq!(sim.session().map_name(), header.map_name);
                assert_eq!(sim.session().tick(), header.tick + 1);
                assert_eq!(sim.session().current_house(), player.get());
            },
        );
    });
}

#[cfg(not(feature = "phobos"))]
fn resume_client_player_file(
    repository: &SaveRepository,
    source: &std::path::Path,
    assets: &mut AssetManager,
    owner: &mut NativeRulesProcessOwner,
    main: &MainRng,
    advance: impl FnOnce(&mut SimRuntime),
    verify: impl Fn(&Simulation),
) {
    let original = repository.read(source).unwrap();
    let header = GameSnapshot::read_metadata(&original).unwrap();
    let path = if header.is_compatible() {
        source.to_owned()
    } else {
        repository
            .migrate_to_slot(source, " 战役 / 续玩? ", None)
            .unwrap()
    };
    let prepare_one =
        |path: &std::path::Path, assets: &mut AssetManager, owner: &NativeRulesProcessOwner| {
            let bytes = repository.read(path).unwrap();
            let view = SavedGamePreparationView {
                repository,
                current_simulation: None,
                frontend_main: main,
                rules_owner: owner,
                tile_cache: &TileVariantSelectorCache::default(),
                lighting: &crate::app::presentation::lighting::MatchLighting::default(),
                load_clock: &|| 1000,
            };
            assets
                .prepare_saved_load(|assets| {
                    PreparedSavedGame::prepare_resources(&bytes, &view, assets)
                })
                .unwrap_or_else(|error| panic!("restoring {}: {error}", path.display()))
        };
    let mut loaded = prepare_one(&path, assets, owner);
    let dummy = SharedCellDummy::fresh();
    let selector = loaded.tile_cache.selector();
    let (mut simulation, presented) = loaded.world.into_committed(dummy.clone(), main);
    simulation.bind_tile_variant_selector(selector.clone());
    let template = loaded.resources.terrain_template.as_mut().unwrap();
    template.bind_shared_cell_dummy(dummy);
    template.bind_tile_variant_selector(selector);
    let mut runtime = SimRuntime {
        simulation,
        resources: loaded.resources.into(),
    };
    let mut input = crate::app::input::state::MatchInputState::new(Default::default());
    let mut gadgets = Default::default();
    loaded.local_view.commit_into(&mut input, &mut gadgets);
    let tab = crate::app::sidebar_projection::loaded_active_tab(presented.sidebar_order.as_ref());
    let mut sidebar = crate::app::sidebar_projection::SidebarProjectionState::default();
    sidebar.model.restore_order(presented.sidebar_order);
    let terrain = runtime.simulation.resolved_terrain().unwrap();
    let mut grid = crate::app::presentation::lighting::rebuild_lighting_grid_from_sim(
        terrain,
        loaded.map.lighting(),
        Some(&runtime.simulation),
        2,
    );
    grid.stage_saved_local_lighting(&loaded.lighting, loaded.scheme_normal_rgb);
    let mut lighting = crate::app::presentation::lighting::MatchLighting::default();
    lighting.install(
        grid,
        loaded.map.lighting().clone(),
        2,
        Some((terrain, &runtime.simulation)),
        None,
    );
    lighting.restore_anim_intensities(presented.anim_intensities);
    advance(&mut runtime);
    let sim = &runtime.simulation;
    let mut view = input
        .capture_saved_local_view(sim, &runtime.resources.rules, &gadgets)
        .unwrap();
    view.set_power_bar(loaded.power_bar_anim.saved());
    view.set_credits_counter(loaded.credits_counter);
    view.set_radar_housing(loaded.radar_housing);
    view.set_radar_events(loaded.radar_events.saved());
    let (cell_lighting, anim_intensities) = lighting.saved_at(sim);
    view.set_lighting(cell_lighting);
    let terrain = runtime
        .resources
        .terrain_template
        .as_ref()
        .unwrap()
        .capture_user_saved_template(sim.resolved_terrain().unwrap())
        .unwrap();
    let resources = SavedScenarioResourcesRef::capture(
        &runtime.resources,
        &loaded.processed_rules,
        owner.fixed_art().content_hash(),
        terrain,
        loaded.map,
    );
    let order = sidebar
        .model
        .saved_order()
        .map(|saved| saved.with_active_tab(tab.tab_index() as u8));
    let bytes = GameSnapshot::save_validated_with_presentation(
        sim,
        header.map_hash,
        runtime.resources.rules.simulation_config_hash(),
        "resumed",
        123,
        &presented.sinking_waterlines,
        &anim_intensities,
        order.as_ref(),
        presented.tactical_view.as_ref(),
        Some(&view),
        Some(&resources),
    )
    .unwrap();
    assert!(GameSnapshot::read_header(&bytes).unwrap().is_compatible());
    let path = repository.write_named("resumed.sav", &bytes).unwrap();
    owner.install_saved_scenario_rules(loaded.processed_rules);
    verify(&prepare_one(&path, assets, owner).world.simulation);
}

/// Retail-free smoke test exercising `PreparedSavedGame::prepare_resources`
/// and client local-view/sidebar/lighting/power-bar/radar-events round-trip
/// through the shared engine restore owner on the frozen Milestone 2 epoch-3
/// player save.
#[cfg(not(feature = "phobos"))]
#[test]
fn client_prepare_resources_resumes_epoch3_player_save() {
    crate::test_fixture::on_game_stack(|| {
        let fixture_path = crate::test_fixture::checkout_root()
            .join("tools/save_compatibility/fixtures/m2-epoch3-skirmish.sav");
        let bytes = std::fs::read(&fixture_path)
            .unwrap_or_else(|error| panic!("{}: {error}", fixture_path.display()));
        let directory = TestDirectory::new("client-restore-epoch3");
        directory.write(
            "COMPATGLOW.SHP",
            crate::test_fixture::bytes("tools/save_compatibility/writer/COMPATGLOW.SHP"),
        );
        directory.write(
            "temperatmd.ini",
            b"[TileSet0000]\nFileName=clear\nTilesInSet=1\n",
        );
        for palette in ["isotem.pal", "unittem.pal", "temperat.pal"] {
            directory.write(palette, &[0; 768]);
        }
        let mut tile = Vec::new();
        for word in [1u32, 1, 8, 4, 20] {
            tile.extend_from_slice(&word.to_le_bytes());
        }
        tile.resize(20 + 52 + 16, 0);
        directory.write("clear01.tem", &tile);
        let mut assets = AssetManager::from_loose_root_for_test(directory.path());
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            IniFile::from_str(
                "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n\
                 [VehicleTypes]\n0=APC\n[APC]\nStrength=100\nSpeed=8\nROT=32\nSight=4\n\
                 Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
                 MovementZone=Normal\nSpeedType=Track\n\
                 [BuildingTypes]\n0=POST\n[POST]\nStrength=200\n",
            ),
            None,
            IniFile::from_str(""),
            Default::default(),
            Default::default(),
        )
        .unwrap();
        let repository = SaveRepository::at(directory.path().join("saves"));
        let source = repository.write_named("epoch3.sav", &bytes).unwrap();
        let initial_tick = GameSnapshot::read_metadata(&bytes).unwrap().tick;
        resume_client_player_file(
            &repository,
            &source,
            &mut assets,
            &mut owner,
            &MainRng::new(1),
            |runtime| {
                let due = runtime.simulation.take_due_commands();
                runtime
                    .advance_frame_for_tooling(&due, 67)
                    .expect("advance client-resumed epoch3 save");
                assert_eq!(runtime.simulation.session().tick(), initial_tick + 1);
                assert_eq!(runtime.simulation.session().game_options().game_speed, 4);
            },
            |sim| {
                assert_eq!(sim.session().tick(), initial_tick + 1);
                assert_eq!(sim.session().game_options().game_speed, 4);
            },
        );
    });
}

/// Retail-free smoke test exercising `PreparedSavedGame::prepare_resources`
/// and client local-view/sidebar/lighting/power-bar/radar-events round-trip
/// through the shared engine restore owner on both a migrated historical save
/// and a current-layout frozen save.
#[cfg(not(feature = "phobos"))]
#[test]
fn client_prepare_resources_resumes_latest_and_migrated_frozen_saves() {
    crate::test_fixture::on_game_stack(|| {
        for release in ["v0.3.8", "main-5c39b4800"] {
            let file_name = format!("{release}.sav");
            let fixture_path = crate::test_fixture::checkout_root()
                .join("tools/save_compatibility/fixtures")
                .join(&file_name);
            let bytes = std::fs::read(&fixture_path)
                .unwrap_or_else(|error| panic!("{}: {error}", fixture_path.display()));
            let directory = TestDirectory::new(&format!("client-restore-{release}"));
            directory.write(
                "COMPATGLOW.SHP",
                crate::test_fixture::bytes("tools/save_compatibility/writer/COMPATGLOW.SHP"),
            );
            directory.write(
                "temperatmd.ini",
                b"[TileSet0000]\nFileName=clear\nTilesInSet=1\n",
            );
            for palette in ["isotem.pal", "unittem.pal", "temperat.pal"] {
                directory.write(palette, &[0; 768]);
            }
            let mut tile = Vec::new();
            for word in [1u32, 1, 8, 4, 20] {
                tile.extend_from_slice(&word.to_le_bytes());
            }
            tile.resize(20 + 52 + 16, 0);
            directory.write("clear01.tem", &tile);
            let mut assets = AssetManager::from_loose_root_for_test(directory.path());
            let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
                IniFile::from_str("[VehicleTypes]\n0=APC\n[APC]\nStrength=100\nSpeed=4\n"),
                None,
                IniFile::from_str(""),
                Default::default(),
                Default::default(),
            )
            .unwrap();
            let repository = SaveRepository::at(directory.path().join("saves"));
            let source = repository.write_named("old.sav", &bytes).unwrap();
            let initial_tick = GameSnapshot::read_metadata(&bytes).unwrap().tick;
            resume_client_player_file(
                &repository,
                &source,
                &mut assets,
                &mut owner,
                &MainRng::new(1),
                |runtime| {
                    let due = runtime.simulation.take_due_commands();
                    runtime
                        .advance_frame_for_tooling(&due, 67)
                        .expect("advance client-resumed frozen save");
                    assert_eq!(runtime.simulation.session().tick(), initial_tick + 1);
                },
                |sim| {
                    assert_eq!(sim.session().tick(), initial_tick + 1);
                },
            );
        }
    });
}

#[cfg(not(feature = "phobos"))]
fn match_presentation_for_laser_restore_test()
-> crate::app::presentation::state::MatchPresentationState {
    use crate::app::presentation::state::{MatchPresentationInit, MatchPresentationState};
    MatchPresentationState::new(MatchPresentationInit {
        high_terrain_lift: crate::render::locomotor_visual::HighTerrainLift::Native,
        sidebar_layout_spec: Default::default(),
        tooltips: Default::default(),
        in_game_options: Default::default(),
        target_lines: Default::default(),
        digital_display_enabled: false,
        show_placement_preview: false,
        #[cfg(feature = "phobos")]
        show_flash_on_selecting: false,
        show_power_plant_enhancer_range: false,
        show_weeds_counter: false,
        type_select_use_ifv_mode: false,
        hide_laser_trail_effects: false,
        priority_deploy_filtering: false,
        superweapon_sidebar_required_significance: 0,
        software_cursor: None,
        ra2_shell_cursor: None,
    })
}

/// The app save path (`PreparedSave::write`), repository file, saved-game
/// preparation/commit, and the exact `restore.rs` LaserTrail install must
/// preserve history across a save/load and stay empty for an old save.
#[cfg(not(feature = "phobos"))]
#[test]
fn saved_laser_trails_round_trip_through_prepared_save_file_commit_and_restore() {
    crate::test_fixture::on_game_stack(|| {
        let Some((root, mut assets)) = retail_assets() else {
            return;
        };
        let mut sources =
            crate::rules::retail_sources::RetailRulesSources::select(&assets).unwrap();
        sources
            .rulesmd
            .ini
            .merge(&IniFile::from_str("[General]\nPhobos=true\n"));
        sources.artmd.ini.merge(&IniFile::from_str(
            "[LaserTrailTypes]\n0=TrailRed\n[TrailRed]\nColor=255,0,0\n",
        ));
        let mut owner = sources
            .into_owner(Default::default(), Default::default())
            .unwrap();
        assets
            .register_neutral_archives()
            .expect("retail shell archives");
        let directory = TestDirectory::new("prepared-save-laser-trails");
        directory.write("trail.map", map_text("TEMPERATE", 321, 8).as_bytes());
        let source_path = directory.path().join("trail.map");
        let source_name = source_path.to_str().unwrap();
        let loaded =
            crate::map::source::load_map_by_name_or_path_with_assets(&root, source_name, &assets)
                .unwrap();
        let mut cache = TileVariantSelectorCache::default();
        let mode = IniFile::from_str("");
        let (mut runtime, map, _) = bound_saved_world(
            loaded,
            source_name,
            &mut assets,
            &mut owner,
            &mode,
            &mut cache,
        );
        assert!(
            runtime
                .simulation
                .rebuild_dynamic_navigation(&runtime.resources.rules)
        );
        assert!(runtime.resources.rules.phobos());
        assert!(!runtime.resources.rules.art().laser_trails().is_empty());
        let repository = SaveRepository::at(directory.path().join("saves"));
        let rules_hash = runtime.resources.rules.simulation_config_hash();

        // An old save without `saved_laser_trails` restores no trail state.
        let old_bytes = snapshot_bytes(&runtime, &owner, &map, None, rules_hash);
        let old_view = SavedGamePreparationView {
            repository: &repository,
            current_simulation: None,
            frontend_main: &MainRng::new(1),
            rules_owner: &owner,
            tile_cache: &cache,
            lighting: &crate::app::presentation::lighting::MatchLighting::default(),
            load_clock: &|| LOAD_CLOCK_MS,
        };
        let old_loaded = assets
            .prepare_saved_load(|assets| {
                PreparedSavedGame::prepare_resources(&old_bytes, &old_view, assets)
            })
            .unwrap();
        assert_eq!(old_loaded.saved_laser_trails, None);
        let mut old_effects = match_presentation_for_laser_restore_test();
        crate::app::match_runtime::restore::restore_saved_laser_trail_effects(
            old_effects.effects_mut(),
            old_loaded.saved_laser_trails.as_ref(),
            &old_loaded.world.simulation,
            &old_loaded.resources.rules,
        );
        assert_eq!(old_effects.effects().saved_laser_trails(), None);

        let trail =
            |flh, last_location| crate::sim::snapshot::saved_laser_trails::SavedLaserTrail {
                type_index: 0,
                origin: crate::sim::snapshot::saved_laser_trails::SavedLaserTrailOrigin::Intrinsic,
                flh,
                on_turret: false,
                last_location,
                visible: true,
                cloaked: false,
                current_color: [7, 8, 9],
            };
        let saved = crate::sim::snapshot::SavedLaserTrails {
            owners: vec![
                crate::sim::snapshot::saved_laser_trails::SavedLaserTrailOwner {
                    key: crate::sim::snapshot::saved_laser_trails::SavedLaserTrailOwnerKey {
                        kind: crate::sim::snapshot::saved_laser_trails::SavedLaserTrailOwnerKind::Techno,
                        id: 7,
                    },
                    object_type: None,
                    projectile_type: None,
                    owner_house: None,
                    in_tunnel: false,
                    on_drop_pod: false,
                    droppod_intrinsics_removed: false,
                    suppressed_attach_droppod: Vec::new(),
                    trails: vec![
                        trail([12, -7, 3], Some([100, 200, 0])),
                        trail([i32::MAX, i32::MIN, 0], Some([i32::MIN, 0, 0])),
                    ],
                },
            ],
        };
        let mut local_view = SavedLocalView::new(
            [[4, 5], [5, 4], [0, 0], [u16::MAX, 0]],
            Vec::new(),
            false,
            None,
            Default::default(),
        )
        .unwrap();
        local_view.set_power_bar(native_saved_power());
        local_view.set_credits_counter(Some(-7));
        local_view.set_radar_events(saved_radar_for_fixture());
        let mut lighting = crate::app::presentation::lighting::MatchLighting::default();
        lighting.install(
            crate::map::lighting::CellLightGrid::new(),
            map.lighting().clone(),
            2,
            Some((
                runtime.simulation.resolved_terrain().unwrap(),
                &runtime.simulation,
            )),
            None,
        );
        let path = crate::app::persistence::commands::write_prepared_save_for_test(
            &runtime,
            &owner,
            &map,
            "prepared laser trails",
            lighting,
            local_view,
            Some(saved),
            &repository,
        )
        .unwrap();
        let bytes = repository.read(&path).unwrap();
        let loaded = assets
            .prepare_saved_load(|assets| {
                PreparedSavedGame::prepare_resources(&bytes, &old_view, assets)
            })
            .unwrap();
        assert!(
            loaded.saved_laser_trails.is_some(),
            "PreparedSave writes the trail payload into the repository file"
        );
        let PreparedSavedResources {
            world,
            resources,
            saved_laser_trails,
            tile_cache,
            ..
        } = loaded;
        let selector = tile_cache.selector();
        let dummy = SharedCellDummy::fresh();
        let (mut simulation, _presented) = world.into_committed(dummy, &MainRng::new(1));
        simulation.bind_tile_variant_selector(selector);
        let mut effects = match_presentation_for_laser_restore_test();
        crate::app::match_runtime::restore::restore_saved_laser_trail_effects(
            effects.effects_mut(),
            saved_laser_trails.as_ref(),
            &simulation,
            &resources.rules,
        );
        let restored = effects.effects().saved_laser_trails().unwrap();
        assert_eq!(restored.owners.len(), 1);
        assert_eq!(restored.owners[0].key.id, 7);
        assert_eq!(restored.owners[0].trails.len(), 2);
        assert_eq!(
            restored.owners[0].trails[0].last_location,
            Some([100, 200, 0])
        );
        assert_eq!(restored.owners[0].trails[0].flh, [12, -7, 3]);
        let limit = 1 << 26;
        assert_eq!(restored.owners[0].trails[1].last_location, None);
        assert_eq!(restored.owners[0].trails[1].flh, [limit, -limit, 0]);
    });
}

#[test]
#[ignore = "slow; CI runs it"]
fn packed_ice_bytes_survive_materialization_and_saved_resource_loading() {
    crate::test_fixture::on_game_stack(
        packed_ice_bytes_survive_materialization_and_saved_resource_loading_body,
    );
}

fn packed_ice_bytes_survive_materialization_and_saved_resource_loading_body() {
    use crate::map::map_file::MapFile;
    use crate::util::{base64::base64_decode, ini_writer, lzo};
    use ::base64::Engine;

    let Some((root, mut assets)) = retail_assets() else {
        return;
    };
    let original = assets.get_ref("XMP03T4.MAP").unwrap().to_vec();
    let stock = MapFile::from_bytes(&original).unwrap();
    let section = stock.ini.section("IsoMapPack5").unwrap();
    let packed = base64_decode(&section.read_packed_text()).unwrap();
    let mut records = lzo::decompress_chunks(&packed, 512 * 512 * 11 + 4).unwrap();
    // Actual retail record744 crosses the 8192-byte decompression boundary.
    assert_eq!(&records[8184..8195], &[68, 0, 28, 0, 140, 0, 0, 0, 0, 4, 0]);
    let next: [u8; 11] = records[8195..8206].try_into().unwrap();
    let next_cell = (
        u16::from_le_bytes([next[0], next[1]]),
        u16::from_le_bytes([next[2], next[3]]),
    );
    let end = records
        .chunks(11)
        .position(|record| record.len() >= 4 && record[..4] == [0; 4])
        .map_or(records.len(), |index| index * 11);
    records.truncate(end);
    records[8194] = 0x80; // Authored derivative, not a stock/native numeric golden.
    let mut duplicate = next;
    let alias_x =
        i16::try_from(i32::from(next_cell.0) + 512 * (i32::from(next_cell.1) + 1)).unwrap();
    duplicate[..2].copy_from_slice(&alias_x.to_le_bytes());
    duplicate[2..4].copy_from_slice(&(-1i16).to_le_bytes());
    duplicate[10] = 1;
    records.extend_from_slice(&duplicate);
    let mut missed = next;
    missed[..2].copy_from_slice(&i16::MAX.to_le_bytes());
    missed[2..4].copy_from_slice(&i16::MAX.to_le_bytes());
    missed[10] = 0xff;
    records.extend_from_slice(&missed);
    records.extend_from_slice(&[0; 4]);
    let encoded =
        ::base64::engine::general_purpose::STANDARD.encode(lzo::compress_chunks(&records, 0x2000));
    let values: Vec<_> = encoded
        .as_bytes()
        .chunks(70)
        .enumerate()
        .map(|(index, bytes)| {
            (
                index.to_string(),
                std::str::from_utf8(bytes).unwrap().to_owned(),
            )
        })
        .collect();
    let refs: Vec<_> = values
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let keys: Vec<_> = section.keys().collect();
    let cleared = ini_writer::remove_ini_keys(&original, "IsoMapPack5", &keys);
    let derivative = ini_writer::set_ini_values(&cleared, "IsoMapPack5", &refs);
    let directory = TestDirectory::new("packed-ice-resource-load");
    directory.write("authored.map", &derivative);
    let path = directory.path().join("authored.map");
    let name = path.to_str().unwrap();
    let loaded =
        crate::map::source::load_map_by_name_or_path_with_assets(&root, name, &assets).unwrap();
    let mut owner = retail_rules_owner(&assets);
    let mode = crate::rules::retail_sources::select_ini(&assets, "MPBattleMD.ini")
        .unwrap()
        .ini;
    let mut cache = TileVariantSelectorCache::default();
    let (mut runtime, metadata, _) =
        bound_saved_world(loaded, name, &mut assets, &mut owner, &mode, &mut cache);
    let ice = |grid: &ResolvedTerrainGrid, (x, y)| grid.cell(x, y).unwrap().legacy_ice_byte;
    assert_eq!(
        ice(runtime.simulation.resolved_terrain().unwrap(), (68, 28)),
        0x80
    );
    assert_eq!(
        ice(runtime.simulation.resolved_terrain().unwrap(), next_cell),
        1
    );
    assert_eq!(
        runtime
            .simulation
            .resolved_terrain()
            .unwrap()
            .iter()
            .filter(|cell| cell.legacy_ice_byte != 0)
            .count(),
        2,
        "the out-of-range record cannot alter an allocated cell"
    );
    assert!(
        runtime
            .simulation
            .rebuild_dynamic_navigation(&runtime.resources.rules)
    );
    let hash = runtime.resources.rules.simulation_config_hash();
    let bytes = snapshot_bytes(&runtime, &owner, &metadata, None, hash);
    std::fs::remove_file(&path).unwrap();
    let repository = SaveRepository::at(directory.path().join("saves"));
    let restored = restore_map_save(&bytes, &repository, &mut assets, &owner, &cache);
    assert_eq!(
        ice(
            restored.world.simulation.resolved_terrain().unwrap(),
            (68, 28)
        ),
        0x80
    );
    assert_eq!(
        ice(
            restored.world.simulation.resolved_terrain().unwrap(),
            next_cell
        ),
        1
    );
    let stock =
        crate::map::source::load_map_by_name_or_path_with_assets(&root, "XMP03T4.MAP", &assets)
            .unwrap();
    let (fresh, _, _) = bound_saved_world(
        stock,
        "XMP03T4.MAP",
        &mut assets,
        &mut owner,
        &mode,
        &mut cache,
    );
    assert_eq!(
        ice(fresh.simulation.resolved_terrain().unwrap(), (68, 28)),
        0
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn bundled_ice_map_restores_its_tiles_without_the_source_file() {
    crate::test_fixture::on_game_stack(|| {
        let Some((root, mut assets)) = retail_assets() else {
            return;
        };
        let directory = TestDirectory::new("ice-lake-save");
        // Give a mapmaker's copy a different name and delete it before restore.
        let data = crate::map::source::bundled_map_bytes("vera-ice-lake.map").unwrap();
        directory.write("crossing.map", data);
        let path = directory.path().join("crossing.map");
        let name = path.to_str().unwrap();
        let loaded =
            crate::map::source::load_map_by_name_or_path_with_assets(&root, name, &assets).unwrap();
        let mut owner = retail_rules_owner(&assets);
        let mode = crate::rules::retail_sources::select_ini(&assets, "MPBattleMD.ini")
            .unwrap()
            .ini;
        let mut cache = TileVariantSelectorCache::default();
        let (mut runtime, map, _) =
            bound_saved_world(loaded, name, &mut assets, &mut owner, &mode, &mut cache);
        assert!(
            runtime
                .simulation
                .rebuild_dynamic_navigation(&runtime.resources.rules)
        );
        let bytes = snapshot_bytes(
            &runtime,
            &owner,
            &map,
            None,
            runtime.resources.rules.simulation_config_hash(),
        );
        std::fs::remove_file(path).unwrap();

        let repository = SaveRepository::at(directory.path().join("saves"));
        let restored = restore_map_save(&bytes, &repository, &mut assets, &owner, &cache);
        assert!(restored.map.uses_bundled_ice());
        assert!(restored.theater.uses_bundled_ice());
        assert!(
            restored
                .world
                .simulation
                .resolved_terrain()
                .unwrap()
                .ice_atlas_tiles()
                .contains(&4112)
        );
    });
}

/// A save of a match that runs a simulation module loads through the real
/// Load Saved Game route: `StagedPlayerSave::load` takes the drivers, so the
/// restore re-creates the module instead of refusing the save.
#[test]
#[ignore = "slow; CI runs it"]
fn a_saved_simulation_module_restores_through_the_load_route() {
    crate::test_fixture::on_game_stack(|| {
        use crate::sim::ext_state::ModuleSource;
        use vera20k_core::sim_ext::SimExtModulesExt;
        // `(module (memory (export "memory") 1))`: a module with no handlers.
        const MODULE: &[u8] = b"\0asm\x01\0\0\0\x05\x03\x01\x00\x01\x07\x0a\x01\x06memory\x02\x00";
        let Some((root, mut assets)) = retail_assets() else {
            return;
        };
        let directory = TestDirectory::new("module-save");
        let stock =
            crate::map::source::load_map_by_name_or_path_with_assets(&root, "XMP03T4.MAP", &assets)
                .unwrap();
        let mut owner = retail_rules_owner(&assets);
        let mode = crate::rules::retail_sources::select_ini(&assets, "MPBattleMD.ini")
            .unwrap()
            .ini;
        let mut cache = TileVariantSelectorCache::default();
        let (mut runtime, map, _) = bound_saved_world(
            stock,
            "XMP03T4.MAP",
            &mut assets,
            &mut owner,
            &mode,
            &mut cache,
        );
        assert!(
            runtime
                .simulation
                .rebuild_dynamic_navigation(&runtime.resources.rules)
        );
        runtime
            .simulation
            .install_ext_module(&runtime.resources.rules, ModuleSource::Map, MODULE)
            .unwrap();
        assert!(!runtime.simulation.ext_modules().is_empty());
        let hash = runtime.resources.rules.simulation_config_hash();
        let bytes = snapshot_bytes(&runtime, &owner, &map, None, hash);

        let repository = SaveRepository::at(directory.path().join("saves"));
        let restored = restore_map_save(&bytes, &repository, &mut assets, &owner, &cache);
        assert!(!restored.world.simulation.ext_modules().is_empty());
    });
}

fn restore_map_save(
    bytes: &[u8],
    repository: &SaveRepository,
    assets: &mut AssetManager,
    owner: &NativeRulesProcessOwner,
    cache: &TileVariantSelectorCache,
) -> PreparedSavedResources {
    let view = SavedGamePreparationView {
        repository,
        current_simulation: None,
        frontend_main: &frontend_main(),
        rules_owner: owner,
        tile_cache: cache,
        lighting: &crate::app::presentation::lighting::MatchLighting::default(),
        load_clock: &|| LOAD_CLOCK_MS,
    };
    assets
        .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(bytes, &view, assets))
        .unwrap()
}

fn map_text(theater: &str, strength: i32, size: u32) -> String {
    // This Pack5 record is the existing map/source.rs one-cell fixture. The
    // map owner supplies the remaining native Size diamond from retail Clear.
    format!(
        "[Map]\nTheater={theater}\nSize=0,0,{size},{size}\n\
         LocalSize=0,0,{size},{size}\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
         [Basic]\nName=Saved {theater} resource fixture\nNewINIFormat=4\n\
         [MTNK]\nStrength={strength}\n\
         [Waypoints]\n7=5005\n\
         [Houses]\n0=Americans\n[Americans]\nColor=Gold\nCountry=Americans\n\
         [Lighting]\nAmbient=0.7\nRed=0.6\nGreen=0.8\nBlue=0.9\nGround=0.125\n"
    )
}

fn bound_saved_world(
    loaded: LoadedMap,
    name: &str,
    assets: &mut AssetManager,
    owner: &mut NativeRulesProcessOwner,
    mode: &IniFile,
    cache: &mut TileVariantSelectorCache,
) -> (SimRuntime, SavedMapMetadata, String) {
    let map = loaded.map;
    let theater = theater::load_scenario_theater(assets, &map.header.theater, &map.ini, false)
        .unwrap()
        .expect("retail saved-world theater");
    let (mut rules, _, fixed_art, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(mode)),
            &map.ini,
        )
        .expect("retail Rules/Battle plus authored map")
        .into_parts();
    init_helpers::bind_rules_art_metadata(
        &mut rules,
        &fixed_art,
        assets,
        theater.extension,
        &map.header.theater,
    );
    let overlay_registry = rules.overlay_registry();
    let mut simulation = super::super::tests::load_fixture_simulation(false);
    let terrain = {
        let (mut fill_rng, main_rng) = simulation.terrain_load_draws();
        let mut main_draw = || main_rng.next_u32();
        let mut selector = cache.begin_load(&mut main_draw);
        let mut fill_draw = |min, max| fill_rng.next_range_u32_inclusive(min, max);
        ResolvedTerrainGrid::build_with_variant_selector(
            &map,
            Some(&theater),
            Some(assets),
            Some(&rules.terrain_rules),
            Some(overlay_registry),
            Some(&rules.terrain_object_types),
            true,
            rules.general.cliff_back_impassability,
            &mut fill_draw,
            &mut selector,
        )
    };
    let roots =
        crate::map::resolved_terrain::scheduler_anim_roots(&rules, terrain.tile_animations());
    init_helpers::bind_rules_asset_closure(
        &mut rules,
        &roots,
        &[],
        assets,
        theater.extension,
        &map.header.theater,
        crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Saved,
    )
    .expect("retail simulation asset closure");
    let roster =
        crate::map::houses::parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let lighting = crate::map::lighting::parse_lighting(&map.ini);
    // A nonempty retained title makes both warm and cold resource restoration
    // prove that saved names survive without consulting the current CSF.
    let mut campaign_names = crate::rules::campaign_loading::CampaignScenarioNames::default();
    campaign_names.apply_ini(
        &IniFile::from_str("[saved.map]\nUIName=NAME:SAVED\n"),
        "saved.map",
        &crate::assets::csf_file::test_csf(&[
            ("NAME:SAVED", "Retained mission name"),
            ("NAME:SAVEDSav", "Retained save title"),
        ]),
    );
    let metadata = SavedMapMetadata::capture(
        map.ini.content_hash(),
        &loaded.source,
        &map.basic,
        &map.ranking,
        &campaign_names,
        &map.terrain_objects,
        &roster,
        &roster.color_map(),
        &lighting,
        SAVED_ELAPSED_BUCKETS,
        Some("Saved player"),
        [6, -2],
        true,
    );
    // One video-owned and one ordinary trigger-owned untimed hold.
    simulation.pause_scenario_for_test(0);
    simulation.pause_scenario_for_test(0);
    simulation
        .session_mut_for_test()
        .set_map_name_for_test(name.into());
    simulation
        .session_mut_for_test()
        .install_waypoints(&map.waypoints);
    simulation
        .session_mut_for_test()
        .set_theater_for_test(map.header.theater.clone());
    simulation
        .session_mut_for_test()
        .set_map_width_for_test(terrain.width());
    simulation
        .session_mut_for_test()
        .set_map_height_for_test(terrain.height());
    simulation.session_mut_for_test().set_tick_for_test(91);
    simulation
        .session_mut_for_test()
        .set_binary_frame_for_test(92);
    simulation.session_mut_for_test().set_lighting_for_test(
        crate::sim::scenario_session::ScenarioLightingState::from_map(
            &crate::map::lighting::parse_lighting_profiles(&map.ini),
        ),
    );
    simulation.install_playfield_from_map_header(&map.header);
    *simulation.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(
        terrain.width(),
        terrain.height(),
    ));
    simulation.install_resolved_terrain_for_new_map(terrain.clone());
    let clear = theater.rmg_tiles.clear_tile.expect("retail ClearTile");
    assert!(
        theater.lookup.variant_count(clear) > 0,
        "fixture reaches the native variant selector"
    );
    let clear_file = theater
        .lookup
        .filename(i32::from(clear))
        .unwrap()
        .to_owned();
    (
        SimRuntime {
            simulation,
            resources: SimResources {
                rules,
                terrain_template: Some(terrain),
            }
            .into(),
        },
        metadata,
        clear_file,
    )
}

fn native_saved_power() -> SavedPowerBar {
    let packet = crate::test_fixture::json("tools/sidebar_oracle/power_state.json");
    let prior = &packet["loaded_histories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "retained-active")
        .unwrap()["prior"];
    SavedPowerBar {
        counts_surplus_output_drain: serde_json::from_value(prior["counts"].clone()).unwrap(),
        cached_output: prior["cached"][1].as_i64().unwrap() as i32,
        cached_drain: prior["cached"][0].as_i64().unwrap() as i32,
        flashes_remaining: prior["flash"].as_i64().unwrap() as i32,
        flash_timer: serde_json::from_value(prior["flash_timer"].clone()).unwrap(),
        animating: prior["animating"].as_bool().unwrap(),
    }
}

fn saved_radar_for_fixture() -> crate::sim::snapshot::saved_local_view::SavedRadarEvents {
    let mut saved = crate::render::radar::saved_radar_fixture();
    // Keep this resource fixture's distinct logical/native clocks (91/92).
    // Shift the live alert fixture's timeline with the restored world.
    let offset = saved.last_advanced_frame.unwrap() - 91;
    saved.last_advanced_frame = Some(91);
    for event in &mut saved.events {
        event.created_frame -= offset;
        event.phase_started_frame = event.phase_started_frame.map(|frame| frame - offset);
    }
    saved
}

fn snapshot_bytes(
    runtime: &SimRuntime,
    owner: &NativeRulesProcessOwner,
    map: &SavedMapMetadata,
    follow: Option<u64>,
    rules_hash: u64,
) -> Vec<u8> {
    snapshot_bytes_with_lighting(runtime, owner, map, follow, rules_hash, None)
}

fn snapshot_bytes_with_lighting(
    runtime: &SimRuntime,
    owner: &NativeRulesProcessOwner,
    map: &SavedMapMetadata,
    follow: Option<u64>,
    rules_hash: u64,
    saved_lighting: Option<(&crate::map::lighting::SavedCellLighting, &[(u64, i32)])>,
) -> Vec<u8> {
    let terrain = runtime
        .resources
        .terrain_template
        .as_ref()
        .unwrap()
        .capture_saved_template()
        .expect("fixture terrain authority");
    let mut resources = SavedScenarioResourcesRef::capture(
        &runtime.resources,
        owner.saved_scenario_rules().unwrap(),
        owner.fixed_art().content_hash(),
        terrain,
        map.clone(),
    );
    // The same late capture used by PreparedSave::write, after immutable
    // resource preparation and immediately before simulation serialization.
    resources
        .capture_live_cell_land(runtime.simulation.resolved_terrain().unwrap())
        .unwrap();
    let mut view = SavedLocalView::new(
        [[4, 5], [5, 4], [0, 0], [u16::MAX, 0]],
        Vec::new(),
        false,
        follow,
        Default::default(),
    )
    .unwrap();
    view.set_power_bar(native_saved_power());
    // Authored signed display input: raw save/load must not clamp or seed it.
    view.set_credits_counter(Some(-7));
    view.set_radar_events(saved_radar_for_fixture());
    let mut lighting = crate::app::presentation::lighting::MatchLighting::default();
    lighting.install(
        crate::map::lighting::CellLightGrid::new(),
        map.lighting().clone(),
        2,
        Some((
            runtime.simulation.resolved_terrain().unwrap(),
            &runtime.simulation,
        )),
        None,
    );
    let (cells, anim_intensities) = saved_lighting.map_or_else(
        || lighting.saved_at(&runtime.simulation),
        |(cells, anims)| (cells.clone(), anims.to_vec()),
    );
    view.set_lighting(cells);
    GameSnapshot::save_validated_with_presentation(
        &runtime.simulation,
        map.map_hash(),
        rules_hash,
        "retail resources",
        123,
        &[],
        &anim_intensities,
        None,
        None,
        Some(&view),
        Some(&resources),
    )
    .unwrap()
}

fn lookup(assets: &AssetManager, name: &str) -> Option<(String, i32, Vec<u8>)> {
    assets.resolve_ref(name).map(|source| {
        (
            source.source_archive.to_owned(),
            source.entry_id,
            source.bytes.to_vec(),
        )
    })
}

fn assert_incoming_resources(
    prepared: &PreparedSavedResources,
    incoming: &SimRuntime,
    map: &SavedMapMetadata,
) {
    assert_eq!(prepared.credits_counter, Some(-7));
    assert_eq!(
        prepared.power_bar_anim.saved(),
        native_saved_power(),
        "incoming retained Power wins on warm and cold preparation"
    );
    assert_eq!(
        prepared.radar_events.saved(),
        saved_radar_for_fixture(),
        "both warm and cold loads transport incoming live alerts"
    );
    let sim = &prepared.world.simulation;
    assert_eq!(
        sim.session().map_name(),
        incoming.simulation.session().map_name()
    );
    assert_eq!(sim.session().theater(), "TEMPERATE");
    assert_eq!(sim.session().tick(), incoming.simulation.session().tick());
    assert_eq!(
        sim.session().binary_frame(),
        incoming.simulation.session().binary_frame()
    );
    assert_eq!(
        sim.map_size_diamond(),
        incoming.simulation.map_size_diamond()
    );
    assert_eq!(
        prepared.resources.rules.object("MTNK").unwrap().strength,
        321
    );
    // TypeLoad can replace image-load attempts after the saved digest has
    // passed. Compare the retained fields/assets below, not a pre-load digest
    // with the post-load projection. The wrong-digest control still rejects.
    assert!(
        !prepared
            .resources
            .rules
            .art()
            .scheduler_anim_types()
            .is_empty()
    );
    assert_eq!(
        sim.session().waypoint_cell(7),
        incoming.simulation.session().waypoint_cell(7)
    );
    assert_ne!(sim.session().waypoint_cell(7), Some((0, 0)));
    assert_eq!(
        serde_json::to_value(&prepared.map).unwrap(),
        serde_json::to_value(map).unwrap()
    );
    assert_eq!(
        prepared.map.campaign_names().save_title(),
        "Retained save title"
    );
    assert_eq!(
        save_codec::serialize(
            &prepared
                .resources
                .terrain_template
                .as_ref()
                .unwrap()
                .capture_user_saved_template(prepared.resources.terrain_template.as_ref().unwrap())
                .unwrap()
        )
        .unwrap(),
        save_codec::serialize(
            &incoming
                .resources
                .terrain_template
                .as_ref()
                .unwrap()
                .capture_user_saved_template(incoming.simulation.resolved_terrain().unwrap())
                .unwrap()
        )
        .unwrap(),
        "asset rebinding preserves baseline metadata plus saved effective Land",
    );
    let live = sim.resolved_terrain().unwrap();
    // CellLoad4839F0 clears +4C, keeping saved Land and the separate Map+68
    // plane. Its literal crate clear (and Map no-init's slot reset) is a save
    // bug every VERA game skips, as Ares does: the crates and slots stay.
    // XMP25MW's WCRATE/Rough combination motivates this small materialized
    // fixture; no native/full retail map load is simulated.
    let cell = live.cell(8, 8).unwrap();
    assert_eq!(
        (cell.land_type, cell.base_land_type, cell.zone_type),
        (2, 7, 0)
    );
    assert_eq!(
        cell.speed_costs.track,
        Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO)
    );
    assert_eq!(
        cell.speed_costs.wheel,
        Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO)
    );
    assert_eq!(
        cell.speed_costs.float,
        Some(crate::util::native_x87::NativeF32Bits::ONE)
    );
    // The kept WCRATE blocks its cell as it did in the saved game.
    let saved = incoming
        .simulation
        .resolved_terrain()
        .unwrap()
        .cell(8, 8)
        .unwrap();
    assert!(saved.overlay_blocks);
    assert_eq!(cell.overlay_blocks, saved.overlay_blocks);
    assert_eq!(
        sim.path_grid().unwrap().is_walkable(8, 8),
        incoming.simulation.path_grid().unwrap().is_walkable(8, 8)
    );
    for (rx, ry, overlay, data) in [(8, 8, 242, 10), (7, 8, 179, 255)] {
        let cell = sim.overlay_grid().unwrap().cell(rx, ry);
        assert_eq!((cell.overlay_id, cell.overlay_data), (Some(overlay), data));
        assert!(
            prepared
                .world
                .map_restore
                .occupied_overlays
                .iter()
                .any(|cell| (cell.rx, cell.ry) == (rx, ry))
        );
    }
    assert_eq!(
        serde_json::to_value(sim.zone_grid()).unwrap(),
        serde_json::to_value(incoming.simulation.zone_grid()).unwrap()
    );
    assert_eq!(
        sim.crate_authority(),
        incoming.simulation.crate_authority(),
        "every crate slot, coordinate and timer, as saved"
    );
    assert!(
        live.native_tmp_file_count(i32::from(prepared.theater.rmg_tiles.clear_tile.unwrap()))
            .is_some(),
        "saved live terrain has actual retail TMP catalogs"
    );
    assert!(prepared.map.radar_pause_credit());
    let mut restored_session = Simulation::with_seed(0);
    *restored_session.session_mut_for_test() = sim.session().clone();
    let release = crate::app::radar_movie::release_saved_scenario_hold(
        &mut restored_session,
        prepared.map.radar_pause_credit(),
    );
    assert!(release.is_empty());
    assert!(
        restored_session.session().scenario_paused(),
        "unrelated trigger hold survives missing video retirement"
    );
    assert!(
        Vec::from(restored_session.resume_scenario())
            .contains(&crate::sim::trigger_runtime::TriggerEffect::ScenarioResume)
    );
    assert!(!restored_session.session().scenario_paused());
    assert_eq!(prepared.elapsed_clock.elapsed_seconds(LOAD_CLOCK_MS), 3);
    assert_eq!(
        prepared.elapsed_clock.elapsed_seconds(LOAD_CLOCK_MS + 960),
        4
    );
}

/// A later authored map's pre-pack Fill reads no process history: natively
/// the save's theater registry would set its bases. Exercise the same
/// adoption and Fill owners with a zero range result.
fn assert_next_fill_reads_no_saved_theater(
    prepared: &PreparedSavedResources,
    process_cache: &TileVariantSelectorCache,
) {
    assert_ne!(prepared.theater.rmg_tiles.water_set, Some(0));
    let mut adopted = process_cache.detached();
    adopted
        .adopt_prepared(prepared.tile_cache.detached())
        .unwrap();
    let mut main = || panic!("Fill must not draw Main");
    let mut next_map = adopted.begin_load(&mut main);
    let mut first_variant = |_, _| 0;
    assert_eq!(next_map.draw_fill_tile_index(false, &mut first_variant), 0);
    assert_eq!(
        next_map.draw_fill_tile_index(true, &mut first_variant),
        0,
        "next map Water Fill must not read the loaded theater",
    );
}

/// The incoming saved world: the retail archives with the shell archives
/// registered, the warm rules owner and process tile cache that bound it, its
/// save three ways (valid, with a missing Follow, with a wrong rules digest),
/// and the map directory with the incoming map removed, so a load must use the
/// saved map owners.
struct IncomingSave {
    root: std::path::PathBuf,
    assets: AssetManager,
    owner: NativeRulesProcessOwner,
    mode: IniFile,
    directory: TestDirectory,
    source_path: std::path::PathBuf,
    warm_cache: TileVariantSelectorCache,
    incoming: SimRuntime,
    map: SavedMapMetadata,
    incoming_file: String,
    rules_hash: u64,
    bytes: Vec<u8>,
    bad_follow: Vec<u8>,
    incoming_lookup: (String, i32, Vec<u8>),
    repository: SaveRepository,
}

fn incoming_save(theater: &str, extra_rules: &str) -> Option<IncomingSave> {
    let (root, mut assets) = retail_assets()?;
    let mut owner = retail_rules_owner(&assets);
    assets
        .register_neutral_archives()
        .expect("retail shell archives");
    let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets).expect("retail modes");
    let mode = crate::skirmish_modes::mode_by_id(&modes, 1).expect("retail Battle mode");
    let mode = crate::rules::retail_sources::select_ini(&assets, &mode.override_file)
        .expect("retail Battle INI")
        .ini;
    let directory = TestDirectory::new("saved-retail-resources");
    directory.write(
        "incoming.map",
        format!("{}{extra_rules}", map_text(theater, 321, 8)).as_bytes(),
    );
    directory.write("outgoing.map", map_text("SNOW", 654, 6).as_bytes());
    let source_path = directory.path().join("incoming.map");
    let source_name = source_path.to_str().unwrap();
    let loaded =
        crate::map::source::load_map_by_name_or_path_with_assets(&root, source_name, &assets)
            .unwrap();
    let mut warm_cache = TileVariantSelectorCache::default();
    let (mut incoming, map, incoming_file) = bound_saved_world(
        loaded,
        source_name,
        &mut assets,
        &mut owner,
        &mode,
        &mut warm_cache,
    );
    let rough = *incoming
        .resources
        .rules
        .terrain_rules
        .row(crate::rules::terrain_rules::LandType::Rough);
    let template = std::sync::Arc::get_mut(&mut incoming.resources)
        .expect("unshared resources")
        .terrain_template
        .as_mut()
        .unwrap();
    let cell = template.cell_mut_for_test(8, 8).unwrap();
    cell.land_type = 7;
    cell.base_land_type = 7;
    cell.speed_costs = rough.speed_costs;
    cell.base_speed_costs = rough.speed_costs;
    incoming
        .simulation
        .install_resolved_terrain_for_new_map(template.clone());
    assert_eq!(
        incoming
            .resources
            .rules
            .overlay_registry()
            .id_for_name("CRATE"),
        Some(179)
    );
    assert_eq!(
        incoming
            .resources
            .rules
            .overlay_registry()
            .id_for_name("WCRATE"),
        Some(242)
    );
    let overlays = incoming
        .simulation
        .overlay_grid_mut_for_test()
        .as_mut()
        .unwrap();
    overlays.place_overlay(8, 8, 242, 10);
    overlays.place_overlay(7, 8, 179, 255);
    let terrain = incoming
        .simulation
        .resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap();
    // Split the test-only borrows through a short-lived owned grid.
    let mut terrain = terrain.clone();
    let overlays = incoming
        .simulation
        .overlay_grid_mut_for_test()
        .as_mut()
        .unwrap();
    crate::sim::overlay_grid::recalc_overlay_passability(
        overlays,
        &mut terrain,
        incoming.resources.rules.overlay_registry(),
        8,
        8,
    );
    *incoming.simulation.resolved_terrain_mut_for_test() = Some(terrain);
    *incoming
        .simulation
        .crate_authority_mut_for_test()
        .slot_mut_for_test(0) = crate::sim::crates::CrateSlot {
        start_frame: 73,
        aux: 0x1234,
        duration: 125,
        cell_x: 8,
        cell_y: 8,
    };
    *incoming
        .simulation
        .crate_authority_mut_for_test()
        .slot_mut_for_test(255) = crate::sim::crates::CrateSlot {
        start_frame: -1,
        aux: u32::MAX,
        duration: 321,
        cell_x: -13,
        cell_y: 0,
    };
    assert!(
        incoming
            .simulation
            .rebuild_dynamic_navigation(&incoming.resources.rules)
    );
    let rules_hash = incoming.resources.rules.simulation_config_hash();
    let bytes = snapshot_bytes(&incoming, &owner, &map, None, rules_hash);
    let bad_follow = snapshot_bytes(&incoming, &owner, &map, Some(MISSING_FOLLOW_ID), rules_hash);
    let incoming_lookup = lookup(&assets, &incoming_file).expect("incoming retail TMP is resolved");
    std::fs::remove_file(&source_path).unwrap();
    assert!(
        !source_path.exists(),
        "loading must use the saved map owners"
    );
    let repository = SaveRepository::at(directory.path().join("saves"));
    Some(IncomingSave {
        root,
        assets,
        owner,
        mode,
        directory,
        source_path,
        warm_cache,
        incoming,
        map,
        incoming_file,
        rules_hash,
        bytes,
        bad_follow,
        incoming_lookup,
        repository,
    })
}

/// Native546DA0 cold table initialization is the narrow RNG comparison:
/// real loaded Clear cells enter the same selector, without Fill or IDs.
fn cold_selector_case() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/bridge_recalc_presentation.json")
        ["load_selector_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["input"]["name"] == "cold_fixed_count2_seed0")
        .unwrap()
}

/// The frontend Main stream the native cold case starts from.
fn frontend_main() -> crate::sim::rng::MainRng {
    let native = cold_selector_case();
    SimRng::from_native_state_hex_for_test(native["before"]["main"].as_str().unwrap()).into()
}

#[test]
#[ignore = "slow; CI runs it"]
fn saved_local_lighting_projects_pending_history_and_rejects_invalid_cells() {
    crate::test_fixture::on_game_stack(
        saved_local_lighting_projects_pending_history_and_rejects_invalid_cells_body,
    );
}

fn saved_local_lighting_projects_pending_history_and_rejects_invalid_cells_body() {
    use crate::app::presentation::lighting::{MatchLighting, rebuild_lighting_grid_from_sim};
    use crate::map::lighting::CellLightGrid;
    use crate::sim::components::AnimClassSpawnDescriptor;
    use crate::sim::light_sources::{LightingEvent, PaletteUpdate};
    let Some(mut save) = incoming_save("TEMPERATE", "") else {
        return;
    };
    let sim = &mut save.incoming.simulation;
    let kind = sim.intern("SQDG");
    let anim = sim
        .spawn_anim_object(
            &save.incoming.resources.rules,
            AnimClassSpawnDescriptor::new(
                kind,
                8,
                8,
                crate::util::fixed_math::SimFixed::ZERO,
                crate::util::fixed_math::SimFixed::ZERO,
                0,
            ),
        )
        .expect("bound retail SQDG constructor");
    let house = sim.intern("Americans");
    sim.anims_mut_for_test().set_anim_house_remap(anim, house);
    let mut lights = MatchLighting::default();
    lights.install(
        CellLightGrid::new(),
        save.map.lighting().clone(),
        2,
        Some((sim.resolved_terrain().unwrap(), sim)),
        None,
    );
    // Exercise the projection shared with PreparedSave's writer: pre-Logic
    // publications must be replayed instead of reconstructing FC from final light.
    // Zero ambient is a supplied boundary input; this is not a stock map claim.
    let frame = sim.session().binary_frame() as i32;
    sim.session_mut_for_test()
        .lighting_mut()
        .set_nuke_flash_for_test(1, frame, 30);
    sim.session_mut_for_test()
        .lighting_mut()
        .select(crate::sim::scenario_session::ScenarioLightingProfile::Nuke);
    sim.session_mut_for_test()
        .lighting_mut()
        .set_current_ambient_for_test(0);
    sim.publish_global_lighting(PaletteUpdate::from_scenario(sim.session().lighting()));
    sim.lighting_sources_mut_for_test()
        .publish_for_test(LightingEvent::RetainAnimIntensity {
            anim,
            cell: Some((8, 8)),
        });
    sim.session_mut_for_test()
        .lighting_mut()
        .set_current_ambient_for_test(120);
    sim.publish_global_lighting(PaletteUpdate::Preserve);
    let before = (sim.state_hash(), sim.rng_state());
    let (mut saved, saved_anims) = lights.clone().saved_at(sim);
    assert_eq!(
        saved_anims,
        [(anim, 0)],
        "an explicit zero is retained, not absent/default"
    );
    assert_eq!(
        saved.cells.iter().find(|row| row.0 == (8, 8)).unwrap().3,
        1100
    );
    assert_eq!(
        lights.anim_intensities().get(&anim).copied(),
        None,
        "save projection is isolated"
    );
    assert_eq!((sim.state_hash(), sim.rng_state()), before);

    // A supplied retained104/108/top history distinguishes the post-load
    //484680 refresh from both exact top restoration and a fresh gather.
    let retained = saved.cells.iter_mut().find(|row| row.0 == (8, 8)).unwrap();
    *retained = ((8, 8), 32768, 25, 333);
    let terrain = sim.resolved_terrain().unwrap();
    let iterated: std::collections::BTreeSet<_> =
        crate::map::lighting::native_lighting_cells(terrain, sim.map_size_diamond().unwrap().0)
            .collect();
    assert_eq!(
        iterated.len(),
        saved.cells.len(),
        "this loaded-map fixture allocates exactly its native iterator domain"
    );
    assert_eq!(terrain.cell(8, 8).unwrap().level, 0);
    assert!(
        crate::map::lighting::native_lighting_cells(terrain, sim.map_size_diamond().unwrap().0)
            .any(|cell| cell == (8, 8))
    );
    let retint = LightingEvent::Global {
        state: *sim.session().lighting(),
        cell_profile: sim.lighting_cell_profile(),
        palette: PaletteUpdate::Normal([1200, 800, 600]),
        constructor_rgb: sim.palette_constructor_rgb(),
    };
    sim.lighting_sources_mut_for_test().publish_for_test(retint);
    // Loaded Scenario normal RGB differs from the surviving process cache.
    let normal = sim
        .session_mut_for_test()
        .lighting_mut()
        .normal_mut_for_test();
    normal.red_percent = 140;
    normal.green_percent = 130;
    normal.blue_percent = 120;
    // Post-load53C280 reselects from effects, not this supplied old selector.
    sim.session_mut_for_test()
        .lighting_mut()
        .set_selected_profile_for_test(
            crate::sim::scenario_session::ScenarioLightingProfile::Normal,
        );
    let before = (sim.state_hash(), sim.rng_state());

    let bytes = snapshot_bytes_with_lighting(
        &save.incoming,
        &save.owner,
        &save.map,
        None,
        save.rules_hash,
        Some((&saved, &saved_anims)),
    );
    let outgoing_lighting = *save.incoming.simulation.session().lighting();
    save.incoming
        .simulation
        .session_mut_for_test()
        .lighting_mut()
        .set_nuke_flash_for_test(0, -1, -1);
    let normal_bytes = snapshot_bytes_with_lighting(
        &save.incoming,
        &save.owner,
        &save.map,
        None,
        save.rules_hash,
        Some((&saved, &saved_anims)),
    );
    save.incoming
        .simulation
        .session_mut_for_test()
        .set_lighting_for_test(outgoing_lighting);
    let frontend = frontend_main();
    let cache = TileVariantSelectorCache::default();
    let clock = || LOAD_CLOCK_MS;
    let view = SavedGamePreparationView {
        repository: &save.repository,
        current_simulation: Some(&save.incoming.simulation),
        frontend_main: &frontend,
        rules_owner: &save.owner,
        tile_cache: &cache,
        lighting: &lights,
        load_clock: &clock,
    };
    let prepared = save
        .assets
        .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(&bytes, &view, assets))
        .unwrap();
    assert_eq!(prepared.lighting, saved);
    assert_eq!(prepared.scheme_normal_rgb, [1200, 800, 600]);
    let incoming = &prepared.world.simulation;
    assert_eq!(
        incoming.session().lighting().selected_profile(),
        crate::sim::scenario_session::ScenarioLightingProfile::Nuke
    );
    assert_eq!(incoming.session().lighting().target_ambient(), 200);
    let terrain = incoming.resolved_terrain().unwrap();
    let mut staged =
        rebuild_lighting_grid_from_sim(terrain, save.map.lighting(), Some(incoming), 2);
    staged.stage_saved_local_lighting(&prepared.lighting, prepared.scheme_normal_rgb);
    let mut restored = MatchLighting::default();
    restored.install(
        staged,
        save.map.lighting().clone(),
        2,
        Some((terrain, incoming)),
        None,
    );
    restored.restore_anim_intensities(prepared.world.anim_intensities.clone());
    assert_eq!(restored.anim_intensities().get(&anim).copied(), Some(0));
    assert_eq!(
        restored.grid().cell_light_at((8, 8)).unwrap().top_scalar,
        1125
    );
    assert_eq!(
        restored.grid().cell_light_at((8, 8)).unwrap().common_scalar,
        562
    );
    assert_eq!(restored.grid().color_scheme_rgb(), [1750, 1500, 1250]);
    assert_eq!(restored.grid().color_scheme_normal_rgb(), [1200, 800, 600]);

    // A separate Normal file-load continuation restores that cache, rather than
    // passing the saved Scenario RGB1400/1300/1200 to53AD00.
    let mut normal_prepared = save
        .assets
        .prepare_saved_load(|assets| {
            PreparedSavedGame::prepare_resources(&normal_bytes, &view, assets)
        })
        .unwrap();
    let normal_world = &mut normal_prepared.world.simulation;
    assert_eq!(
        normal_world.session().lighting().selected_profile(),
        crate::sim::scenario_session::ScenarioLightingProfile::Normal
    );
    assert_eq!(normal_world.session().lighting().target_ambient(), 70);
    let normal_terrain = normal_world.resolved_terrain().unwrap();
    let mut normal_grid =
        rebuild_lighting_grid_from_sim(normal_terrain, save.map.lighting(), Some(normal_world), 2);
    normal_grid.stage_saved_local_lighting(&saved, prepared.scheme_normal_rgb);
    let mut normal_lights = MatchLighting::default();
    normal_lights.install(
        normal_grid,
        save.map.lighting().clone(),
        2,
        Some((normal_terrain, normal_world)),
        None,
    );
    assert_eq!(normal_lights.grid().color_scheme_rgb(), [1200, 800, 600]);
    normal_lights.restore_anim_intensities(normal_prepared.world.anim_intensities.clone());
    assert_eq!(
        normal_lights.anim_intensities().get(&anim).copied(),
        Some(0)
    );
    assert_eq!(
        normal_lights
            .grid()
            .cell_light_at((8, 8))
            .unwrap()
            .top_scalar,
        1100
    );

    let archives = save.assets.registered_archive_names();
    let mut missing = saved.clone();
    missing.cells.pop();
    let mut wide = saved.clone();
    wide.cells[0].2 = 32768;
    let mut duplicate = saved.clone();
    duplicate.cells.push(duplicate.cells[0]);
    let mut extra = saved.clone();
    extra.cells[0].0 = (u16::MAX, u16::MAX);
    let mut bright = saved.clone();
    bright.cells[0].3 = 2001;
    let mut raw_scale = saved.clone();
    raw_scale.cells[0].1 = i32::MIN;
    assert!(
        crate::app::presentation::lighting::validate_saved_lighting(
            &raw_scale,
            &save.incoming.simulation,
        )
        .is_ok(),
        "Cell104 retains its raw dword width"
    );
    for (invalid, expected) in [
        (missing, "Cell allocation"),
        (wide, "Cell scalar"),
        (duplicate, "Cell scalar"),
        (extra, "Cell allocation"),
        (bright, "Cell scalar"),
    ] {
        let bad = snapshot_bytes_with_lighting(
            &save.incoming,
            &save.owner,
            &save.map,
            None,
            save.rules_hash,
            Some((&invalid, &saved_anims)),
        );
        let rejected = save
            .assets
            .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(&bad, &view, assets));
        assert!(matches!(rejected, Err(PreparedLoadError::LocalView(
            SavedLocalViewError::InvalidLighting { field }
        )) if field == expected));
    }
    assert_eq!(save.assets.registered_archive_names(), archives);
    assert!(
        !cache.is_initialized(),
        "candidate cannot publish process caches"
    );
    assert_eq!(
        (
            save.incoming.simulation.state_hash(),
            save.incoming.simulation.rng_state()
        ),
        before
    );
    assert_eq!(
        restored.anim_intensities().get(&anim).copied(),
        Some(0),
        "failed candidate leaves local owner intact"
    );
    restored.refresh(terrain, incoming, 2);
    assert_eq!(restored.anim_intensities().get(&anim).copied(), Some(0));
    assert_eq!(
        lights.grid().color_scheme_rgb(),
        [1000; 3],
        "pending retint is projected only on a clone during preparation"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_saved_resources_prepare_cold() {
    crate::test_fixture::on_game_stack(retail_saved_resources_prepare_cold_body);
}

fn retail_saved_resources_prepare_cold_body() {
    let Some(save) = incoming_save("TEMPERATE", "") else {
        return;
    };
    let IncomingSave {
        mut assets,
        incoming,
        map,
        bytes,
        repository,
        ..
    } = save;
    let clock = || LOAD_CLOCK_MS;
    let native = cold_selector_case();
    let frontend = frontend_main();
    let frontend_before = frontend.logical_state();
    let cold_owner = retail_rules_owner(&assets);
    assert!(cold_owner.saved_scenario_rules().is_none());
    let cold_cache = TileVariantSelectorCache::default();
    let view = SavedGamePreparationView {
        repository: &repository,
        current_simulation: None,
        frontend_main: &frontend,
        rules_owner: &cold_owner,
        tile_cache: &cold_cache,
        lighting: &crate::app::presentation::lighting::MatchLighting::default(),
        load_clock: &clock,
    };
    let cold = assets
        .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(&bytes, &view, assets))
        .unwrap();
    assert_eq!(cold.scheme_normal_rgb, [1000; 3]);
    assert_incoming_resources(&cold, &incoming, &map);
    assert_next_fill_reads_no_saved_theater(&cold, &cold_cache);
    assert_eq!(
        cold.world.simulation.main_rng().logical_state(),
        SimRng::from_native_state_hex_for_test(native["after"]["main"].as_str().unwrap())
            .logical_state()
    );
    let expected_table: Vec<u8> = native["table_after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| u8::try_from(value.as_u64().unwrap()).unwrap())
        .collect();
    assert_eq!(
        cold.tile_cache
            .selector()
            .initialized_table()
            .unwrap()
            .as_slice(),
        expected_table
    );
    assert_eq!(
        cold.world.simulation.rng_state().scenario,
        SimRng::new(0).logical_state()
    );
    assert_eq!(
        cold.world.simulation.rng_state().mapgen,
        SimRng::new(0).logical_state()
    );
    assert_eq!(frontend.logical_state(), frontend_before);
    assert!(
        !cold_cache.is_initialized(),
        "uncommitted candidate cannot warm the process cache"
    );
    assert!(cold_owner.saved_scenario_rules().is_none());
}

#[test]
#[ignore = "slow; CI runs it"]
fn cold_custom_player_load_keeps_the_saved_scenario_rng_at_menu_handoff() {
    crate::test_fixture::on_game_stack(
        cold_custom_player_load_keeps_the_saved_scenario_rng_at_menu_handoff_body,
    );
}

fn cold_custom_player_load_keeps_the_saved_scenario_rng_at_menu_handoff_body() {
    use crate::app::match_bootstrap::OrdinaryMatchSeedClock;
    use crate::app::persistence::commands::resume_menu_saved_game_rng;
    use crate::rules::rule_policy::AllowWinTagsPolicy;

    let Some(mut save) = incoming_save("TEMPERATE", "") else {
        return;
    };
    let sim = &mut save.incoming.simulation;
    let mode = sim.session().game_mode();
    let policy = mode
        .stock_rule_policy(None)
        .with_allow_win_tags(AllowWinTagsPolicy::Ignore);
    sim.install_session_admission(mode, None, policy);
    sim.scenario_rng_mut_for_test().next_u32();
    let saved_seed = sim.session().seed();
    let saved_rng = sim.rng_state();
    let bytes = snapshot_bytes(
        &save.incoming,
        &save.owner,
        &save.map,
        None,
        save.rules_hash,
    );

    let frontend = frontend_main();
    let owner = retail_rules_owner(&save.assets);
    let view = SavedGamePreparationView {
        repository: &save.repository,
        current_simulation: None,
        frontend_main: &frontend,
        rules_owner: &owner,
        tile_cache: &TileVariantSelectorCache::default(),
        lighting: &crate::app::presentation::lighting::MatchLighting::default(),
        load_clock: &|| LOAD_CLOCK_MS,
    };
    let loaded = save
        .assets
        .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(&bytes, &view, assets))
        .unwrap();
    let (mut sim, _) = loaded
        .world
        .into_committed(SharedCellDummy::fresh(), &frontend);
    assert_eq!(sim.session().rule_policy(), policy);
    assert_eq!(sim.rng_state().scenario, saved_rng.scenario);
    let committed_rng = sim.rng_state();

    resume_menu_saved_game_rng(&mut sim, &mut OrdinaryMatchSeedClock);

    assert_eq!(sim.session().seed(), saved_seed);
    assert_eq!(sim.rng_state(), committed_rng);
}

#[test]
#[ignore = "slow; CI runs it"]
fn saved_infantry_sequence_bank_survives_image_without_sequence() {
    crate::test_fixture::on_game_stack(
        saved_infantry_sequence_bank_survives_image_without_sequence_body,
    );
}

fn saved_infantry_sequence_bank_survives_image_without_sequence_body() {
    let Some(mut save) = incoming_save("TEMPERATE", "[SLAV]\nImage=MONEY\n") else {
        return;
    };
    let clock = || LOAD_CLOCK_MS;
    let frontend = frontend_main();
    let cache = TileVariantSelectorCache::default();
    let view = SavedGamePreparationView {
        repository: &save.repository,
        current_simulation: None,
        frontend_main: &frontend,
        rules_owner: &save.owner,
        tile_cache: &cache,
        lighting: &crate::app::presentation::lighting::MatchLighting::default(),
        load_clock: &clock,
    };
    let prepared = save
        .assets
        .prepare_saved_load(|assets| {
            PreparedSavedGame::prepare_resources(&save.bytes, &view, assets)
        })
        .expect("saved InfantryType bank survives resource preparation");
    let rules = &prepared.resources.rules;
    assert_eq!(rules.object("SLAV").unwrap().image, "MONEY");
    assert!(rules.art().get("MONEY").unwrap().sequence.is_none());
    // ReadSequenceData523D2D preserves the bank when this map image has no
    // Sequence. InfantryTypeLoad524B10 restores that bank; the two resource
    // binding passes above must not replace it with the final image's defaults.
    // These are the retail [SlaveSequence] FireUp and FireUpSounds inputs.
    let fire_up = rules
        .animation_sequence("SLAV")
        .unwrap()
        .infantry_action(4)
        .unwrap();
    assert_eq!(
        (
            fire_up.start_frame,
            fire_up.frames_per_facing,
            fire_up.facings
        ),
        (164, 8, 8)
    );
    let sounds: Vec<_> = rules
        .object("SLAV")
        .unwrap()
        .sequence_sounds(4)
        .map(|sound| (sound.frame, sound.sound_id.as_str()))
        .collect();
    assert_eq!(sounds, [(2, "SlaveAttack")]);
}

#[test]
#[ignore = "slow; CI runs it"]
fn unknown_terrain_type_load_validates_then_commits_and_resaves_its_same_owner() {
    crate::test_fixture::on_game_stack(
        unknown_terrain_type_load_validates_then_commits_and_resaves_its_same_owner_body,
    );
}

fn unknown_terrain_type_load_validates_then_commits_and_resaves_its_same_owner_body() {
    use crate::sim::terrain_spawn::{
        TerrainConstructionMode, TerrainConstructionRules, construct_terrain_objects_with_rules,
    };

    let Some(mut save) = incoming_save(
        "TEMPERATE",
        "[Terrain]\n5005=SMOKEY\n05005=TREE01\n[SMOKEY]\nStrength=9000\n",
    ) else {
        return;
    };
    // This existing persistence fixture has a declared synthetic prefix; the
    // headless retail regression covers the complete fresh Scenario prefix.
    *save.incoming.simulation.native_unique_ids_mut_for_test() =
        Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
    let overlays = save.incoming.resources.rules.retain_overlay_registry();
    let rng = save.incoming.simulation.rng_state();
    construct_terrain_objects_with_rules(
        &mut save.incoming.simulation,
        save.map.terrain_objects(),
        &mut TerrainConstructionRules::Authored {
            rules: &mut std::sync::Arc::get_mut(&mut save.incoming.resources)
                .expect("unshared resources")
                .rules,
            owner: &mut save.owner,
        },
        false,
        TerrainConstructionMode::Authored(&overlays),
    )
    .unwrap();
    assert_eq!(save.incoming.simulation.rng_state(), rng);
    let unknown = save
        .incoming
        .simulation
        .terrain_objects()
        .objects()
        .values()
        .find(|object| {
            save.incoming
                .simulation
                .interner()
                .resolve(object.type_ref())
                == "SMOKEY"
        })
        .unwrap();
    let unknown_id = unknown.stable_id();
    let native_id = unknown.native_unique_id();
    let known_id = save
        .incoming
        .simulation
        .terrain_objects()
        .id_at((5, 5))
        .unwrap();
    assert_ne!(known_id, unknown_id);
    assert!(
        !save
            .incoming
            .resources
            .rules
            .terrain_object_type_case_insensitive("SMOKEY")
            .unwrap()
            .has_occupy_list()
    );
    let cursor = save.incoming.simulation.native_identity_cursor();
    let hash = save.incoming.resources.rules.simulation_config_hash();
    let bytes = snapshot_bytes(&save.incoming, &save.owner, &save.map, None, hash);
    let before = save_codec::serialize(save.owner.saved_scenario_rules().unwrap()).unwrap();
    let clock = || LOAD_CLOCK_MS;
    let frontend = frontend_main();
    let cache = TileVariantSelectorCache::default();
    let view = SavedGamePreparationView {
        repository: &save.repository,
        current_simulation: None,
        frontend_main: &frontend,
        rules_owner: &save.owner,
        tile_cache: &cache,
        lighting: &crate::app::presentation::lighting::MatchLighting::default(),
        load_clock: &clock,
    };
    let prepared = save
        .assets
        .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(&bytes, &view, assets))
        .unwrap();
    // TerrainTypeLoad71E22D binds index0 while CellLoad483B9F restores only
    // the saved known member. The terrain rebuild may change the live digest,
    // but the player save carries its own retained processed rules.
    assert_ne!(prepared.resources.rules.simulation_config_hash(), hash);
    assert!(
        prepared
            .resources
            .rules
            .terrain_object_type_case_insensitive("SMOKEY")
            .unwrap()
            .has_occupy_list()
    );
    assert_eq!(
        prepared.resources.rules.terrain_shape_filename("SMOKEY"),
        None
    );
    assert_eq!(
        prepared
            .world
            .simulation
            .terrain_objects()
            .members_at((5, 5))
            .collect::<Vec<_>>(),
        [known_id]
    );
    assert_eq!(
        prepared
            .world
            .simulation
            .terrain_objects()
            .get(unknown_id)
            .unwrap()
            .native_unique_id(),
        native_id
    );
    assert_eq!(prepared.world.simulation.native_identity_cursor(), cursor);
    assert_eq!(
        save_codec::serialize(save.owner.saved_scenario_rules().unwrap()).unwrap(),
        before
    );

    let PreparedSavedResources {
        world,
        resources,
        processed_rules,
        map,
        ..
    } = prepared;
    let (simulation, _) = world.into_committed(SharedCellDummy::fresh(), &frontend);
    save.owner.install_saved_scenario_rules(processed_rules);
    let runtime = SimRuntime {
        simulation,
        resources: resources.into(),
    };
    let loaded_hash = runtime.resources.rules.simulation_config_hash();
    let bytes = snapshot_bytes(&runtime, &save.owner, &map, None, loaded_hash);
    let view = SavedGamePreparationView {
        repository: &save.repository,
        current_simulation: None,
        frontend_main: &frontend,
        rules_owner: &save.owner,
        tile_cache: &cache,
        lighting: &crate::app::presentation::lighting::MatchLighting::default(),
        load_clock: &clock,
    };
    let again = save
        .assets
        .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(&bytes, &view, assets))
        .unwrap();
    assert_eq!(again.resources.rules.simulation_config_hash(), loaded_hash);
    assert_eq!(again.world.simulation.native_identity_cursor(), cursor);
    assert_eq!(
        again
            .world
            .simulation
            .terrain_objects()
            .members_at((5, 5))
            .collect::<Vec<_>>(),
        [known_id]
    );
    assert_eq!(
        again
            .world
            .simulation
            .terrain_objects()
            .get(unknown_id)
            .unwrap()
            .native_unique_id(),
        native_id
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn arctic_type_load_validates_before_mutation_and_resaves_the_same_owner() {
    crate::test_fixture::on_game_stack(
        arctic_type_load_validates_before_mutation_and_resaves_the_same_owner_body,
    );
}

fn arctic_type_load_validates_before_mutation_and_resaves_the_same_owner_body() {
    let Some(mut save) = incoming_save(
        "SNOW",
        "[BlimpBombP]\nImage=ZBOMB\nInviso=yes\nAlternateArcticArt=yes\n\
         [GAWALL]\nImage=SEAL\nAlternateArcticArt=yes\n",
    ) else {
        return;
    };
    let before = save_codec::serialize(save.owner.saved_scenario_rules().unwrap()).unwrap();
    let bullet = save
        .incoming
        .resources
        .rules
        .projectile("BlimpBombP")
        .unwrap();
    assert!(bullet.voxel && bullet.inviso);
    assert_eq!(bullet.image.as_deref(), Some("ZBOMB"));
    let wall = save
        .incoming
        .resources
        .rules
        .overlay_registry()
        .id_for_name("GAWALL")
        .unwrap();
    assert_eq!(
        save.incoming
            .resources
            .rules
            .overlay_registry()
            .flags(wall)
            .unwrap()
            .damage_levels,
        3
    );
    let clock = || LOAD_CLOCK_MS;
    let frontend = frontend_main();
    let cache = TileVariantSelectorCache::default();
    let view = SavedGamePreparationView {
        repository: &save.repository,
        current_simulation: None,
        frontend_main: &frontend,
        rules_owner: &save.owner,
        tile_cache: &cache,
        lighting: &crate::app::presentation::lighting::MatchLighting::default(),
        load_clock: &clock,
    };
    let rejected = save.assets.prepare_saved_load(|assets| {
        PreparedSavedGame::prepare_resources(&save.bad_follow, &view, assets)
    });
    assert!(matches!(
        rejected,
        Err(PreparedLoadError::LocalView(
            SavedLocalViewError::MissingEntityReference {
                field: "Follow",
                ..
            }
        ))
    ));
    assert_eq!(
        save_codec::serialize(save.owner.saved_scenario_rules().unwrap()).unwrap(),
        before
    );

    let prepared = save
        .assets
        .prepare_saved_load(|assets| {
            PreparedSavedGame::prepare_resources(&save.bytes, &view, assets)
        })
        .unwrap();
    // BulletLoad46C6E1/E8 always requests entry VXL before Arctic SHP,
    // even for saved Voxel/Inviso. Missing ZBOMBA.SHP cannot undo the latch.
    let bullet = prepared.resources.rules.projectile("BlimpBombP").unwrap();
    assert_eq!(bullet.image.as_deref(), Some("ZBOMBA"));
    assert_eq!(bullet.voxel_image_load(), Some("ZBOMB"));
    assert_eq!(bullet.image_loads[0].image, "ZBOMBA");
    assert_eq!(
        prepared.resources.rules.object("GHOST").unwrap().image,
        "SEALA"
    );
    // OverlayLoad5FEB45 followed by InitTheater5BE668 must project the
    // updated image owner into both gameplay flags and physical binding.
    assert_eq!(
        prepared
            .resources
            .rules
            .overlay_registry()
            .flags(wall)
            .unwrap()
            .damage_levels,
        3
    );
    let (filename, _) = crate::rules::effect_asset_catalog::load_overlay_shape(
        &save.assets,
        prepared.resources.rules.overlay_registry(),
        "GAWALL",
        "SNO",
        "SNOW",
    )
    .unwrap();
    assert_eq!(filename, "SEALA.SHP");
    assert_eq!(
        save_codec::serialize(save.owner.saved_scenario_rules().unwrap()).unwrap(),
        before
    );

    let PreparedSavedResources {
        world,
        resources,
        processed_rules,
        map,
        ..
    } = prepared;
    let (simulation, _) = world.into_committed(SharedCellDummy::fresh(), &frontend);
    save.owner.install_saved_scenario_rules(processed_rules);
    let runtime = SimRuntime {
        simulation,
        resources: resources.into(),
    };
    let bytes = snapshot_bytes(
        &runtime,
        &save.owner,
        &map,
        None,
        runtime.resources.rules.simulation_config_hash(),
    );
    let view = SavedGamePreparationView {
        rules_owner: &save.owner,
        repository: &save.repository,
        current_simulation: None,
        frontend_main: &frontend,
        tile_cache: &cache,
        lighting: &crate::app::presentation::lighting::MatchLighting::default(),
        load_clock: &clock,
    };
    let again = save
        .assets
        .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(&bytes, &view, assets))
        .unwrap();
    let bullet = again.resources.rules.projectile("BlimpBombP").unwrap();
    assert_eq!(
        bullet.image.as_deref(),
        Some("ZBOMBA"),
        "saved latch prevents AA"
    );
    assert_eq!(
        bullet.voxel_image_load(),
        Some("ZBOMBA"),
        "next Load uses its new entry image"
    );
    let (filename, _) = crate::rules::effect_asset_catalog::load_overlay_shape(
        &save.assets,
        again.resources.rules.overlay_registry(),
        "GAWALL",
        "SNO",
        "SNOW",
    )
    .unwrap();
    assert_eq!(filename, "SEALA.SHP", "Overlay's saved latch prevents AA");
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_saved_resources_prepare_cross_map_and_roll_back_late_failure() {
    crate::test_fixture::on_game_stack(
        retail_saved_resources_prepare_cross_map_and_roll_back_late_failure_body,
    );
}

fn retail_saved_resources_prepare_cross_map_and_roll_back_late_failure_body() {
    let Some(save) = incoming_save("TEMPERATE", "") else {
        return;
    };
    let IncomingSave {
        root,
        mut assets,
        mut owner,
        mode,
        directory,
        source_path,
        mut warm_cache,
        incoming,
        map,
        incoming_file,
        rules_hash,
        bytes,
        bad_follow,
        incoming_lookup,
        repository,
    } = save;
    let clock = || LOAD_CLOCK_MS;
    let frontend = frontend_main();
    let cold_cache = TileVariantSelectorCache::default();

    let outgoing_path = directory.path().join("outgoing.map");
    let outgoing_name = outgoing_path.to_str().unwrap();
    let loaded =
        crate::map::source::load_map_by_name_or_path_with_assets(&root, outgoing_name, &assets)
            .unwrap();
    let (mut outgoing, _, outgoing_file) = bound_saved_world(
        loaded,
        outgoing_name,
        &mut assets,
        &mut owner,
        &mode,
        &mut warm_cache,
    );
    outgoing
        .simulation
        .initialize_random_number_system(0xA123_4567);
    for _ in 0..7 {
        outgoing.simulation.main_rng_mut_for_test().next_u32();
    }
    for _ in 0..11 {
        outgoing.simulation.mapgen_rng_mut_for_test().next_u32();
    }
    for _ in 0..13 {
        outgoing.simulation.scenario_rng_mut_for_test().next_u32();
    }
    assert_eq!(
        outgoing.resources.rules.object("MTNK").unwrap().strength,
        654
    );
    assert_ne!(
        outgoing.resources.rules.simulation_config_hash(),
        rules_hash
    );
    let outgoing_hash = outgoing.simulation.state_hash();
    let outgoing_rng = outgoing.simulation.rng_state();
    let outgoing_dummy = outgoing.simulation.effective_shared_cell_dummy().snapshot();
    let outgoing_rules = owner.saved_scenario_rules().unwrap().ini().content_hash();
    let outgoing_archives = assets.registered_archive_names();
    let outgoing_lookup = lookup(&assets, &outgoing_file).expect("outgoing retail TMP is resolved");
    let before_incoming_lookup = lookup(&assets, &incoming_file);
    let retained_table = warm_cache
        .selector()
        .initialized_table()
        .expect("fixture warmed process selector");
    let mut outgoing_lights = crate::app::presentation::lighting::MatchLighting::default();
    outgoing_lights.install(
        crate::map::lighting::CellLightGrid::new(),
        map.lighting().clone(),
        2,
        Some((
            outgoing.simulation.resolved_terrain().unwrap(),
            &outgoing.simulation,
        )),
        None,
    );
    outgoing_lights.apply_events(
        outgoing.simulation.resolved_terrain().unwrap(),
        &[crate::sim::light_sources::LightingEvent::Global {
            state: *outgoing.simulation.session().lighting(),
            cell_profile: outgoing.simulation.lighting_cell_profile(),
            palette: crate::sim::light_sources::PaletteUpdate::Normal([1200, 800, 600]),
            constructor_rgb: None,
        }],
    );
    let view = SavedGamePreparationView {
        repository: &repository,
        current_simulation: Some(&outgoing.simulation),
        frontend_main: &frontend,
        rules_owner: &owner,
        tile_cache: &warm_cache,
        lighting: &outgoing_lights,
        load_clock: &clock,
    };

    // Missing Follow is admitted structurally, then rejected only after the
    // world and live terrain have been prepared. Inspect lookup inside the
    // guard to prove the theater switch happened before rollback. A detached
    // cold selector exercises candidate-only initialization on this failure.
    let failed_view = SavedGamePreparationView {
        tile_cache: &cold_cache,
        ..view
    };
    let rejected = assets.prepare_saved_load(|assets| {
        let result = PreparedSavedGame::prepare_resources(&bad_follow, &failed_view, assets);
        assert_eq!(
            lookup(assets, &incoming_file),
            Some(incoming_lookup.clone())
        );
        assert_ne!(assets.registered_archive_names(), outgoing_archives);
        result
    });
    assert!(matches!(
        rejected,
        Err(PreparedLoadError::LocalView(
            SavedLocalViewError::MissingEntityReference {
                field: "Follow",
                object_id: MISSING_FOLLOW_ID
            }
        ))
    ));
    assert_eq!(assets.registered_archive_names(), outgoing_archives);
    assert_eq!(lookup(&assets, &outgoing_file), Some(outgoing_lookup));
    assert_eq!(lookup(&assets, &incoming_file), before_incoming_lookup);
    assert!(
        !cold_cache.is_initialized(),
        "failed candidate cannot publish its table"
    );
    assert_eq!(
        warm_cache.selector().initialized_table(),
        Some(retained_table)
    );
    assert_eq!(outgoing.simulation.state_hash(), outgoing_hash);
    assert_eq!(outgoing.simulation.rng_state(), outgoing_rng);
    assert_eq!(
        outgoing.simulation.effective_shared_cell_dummy().snapshot(),
        outgoing_dummy
    );
    assert_eq!(
        owner.saved_scenario_rules().unwrap().ini().content_hash(),
        outgoing_rules
    );

    let prepared = assets
        .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(&bytes, &view, assets))
        .unwrap();
    assert_eq!(
        prepared.scheme_normal_rgb, [1000; 3],
        "a different theater recreates the outgoing nonneutral schemes"
    );
    assert_incoming_resources(&prepared, &incoming, &map);
    assert_next_fill_reads_no_saved_theater(&prepared, &warm_cache);
    assert_eq!(
        prepared.world.simulation.rng_state().main,
        outgoing_rng.main
    );
    assert_eq!(
        prepared.world.simulation.rng_state().mapgen,
        outgoing_rng.mapgen
    );
    assert_eq!(
        prepared.world.simulation.rng_state().scenario,
        SimRng::new(0).logical_state()
    );
    assert_eq!(
        prepared.world.simulation.session().seed(),
        outgoing.simulation.session().seed()
    );
    assert_eq!(
        prepared.tile_cache.selector().initialized_table(),
        Some(retained_table)
    );
    assert_eq!(outgoing.simulation.state_hash(), outgoing_hash);
    assert_eq!(outgoing.simulation.rng_state(), outgoing_rng);
    assert_eq!(
        outgoing.simulation.effective_shared_cell_dummy().snapshot(),
        outgoing_dummy
    );
    assert_eq!(
        owner.saved_scenario_rules().unwrap().ini().content_hash(),
        outgoing_rules
    );
    assert!(!source_path.exists());
}
