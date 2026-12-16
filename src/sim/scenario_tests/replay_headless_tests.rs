use crate::sim::command::{CommandEnvelope, CommandRecord};
use crate::sim::replay::*;
use std::path::Path;

#[test]
#[ignore = "slow; authored retail Battle load and standalone replay reconstruction"]
fn authored_ai_match_reconstructs_and_checks_actual_command_hashes() {
    authored_match_reconstructs(crate::skirmish_launch::BATTLE_MODE_ID);
}

#[test]
#[ignore = "slow, authored retail Free for All and standalone replay reconstruction"]
fn authored_free_for_all_match_reconstructs() {
    const FREE_FOR_ALL: i32 = 2;
    authored_match_reconstructs(FREE_FOR_ALL);
}

fn authored_match_reconstructs(mode_id: i32) {
    let difficulty = crate::skirmish_launch::AiDifficulty::Normal;
    use crate::sim::world::{FrameEffects, TickLane};
    let root = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("retail RA2_DIR"));
    let mut launch = crate::headless_scenario::battle_session(
        "XMP03T4.MAP",
        &[(crate::skirmish_launch::LaunchCountry::Russia, difficulty)],
    );
    launch.humans[0].name = "ReplayGuest".to_owned();
    launch.mode = crate::skirmish_launch::SkirmishLaunchMode::stock(mode_id).unwrap();
    let assets = crate::assets::asset_manager::AssetManager::new(
        &root,
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let audio = crate::rules::audio_sources::AudioDefinitions::select(&assets);
    let mut process_rules = crate::rules::retail_sources::load_startup_rules(
        &assets,
        std::sync::Arc::clone(audio.sounds()),
        std::sync::Arc::clone(audio.eva()),
    )
    .unwrap();
    let descriptor =
        crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(launch.clone())
            .unwrap();
    let cold = crate::headless_scenario::load_with_launch_and_ini(
        &root,
        "XMP03T4.MAP",
        0x5eed_015,
        descriptor.clone(),
        &Default::default(),
        crate::sim::scenario_session::ScenarioGameMode::Wol,
        None,
        Some(&mut process_rules),
    )
    .unwrap();
    let cold_prefix = cold.sim().native_identity_prefix_checkpoint().unwrap();
    drop(cold);
    // Network matches now reset their Rules registry on every load. Supply
    // the accepted network prefix so reconstruction still has to replay a
    // different identity history from the cold loader's default.
    let accepted_prefix = 0;
    assert_ne!(cold_prefix, accepted_prefix);
    let mut scene = crate::headless_scenario::load_with_launch_and_ini(
        &root,
        "XMP03T4.MAP",
        0x5eed_015,
        descriptor,
        &Default::default(),
        crate::sim::scenario_session::ScenarioGameMode::Wol,
        Some(accepted_prefix),
        Some(&mut process_rules),
    )
    .unwrap();
    assert_eq!(
        scene.sim().native_identity_prefix_checkpoint(),
        Some(accepted_prefix)
    );
    let allocated_cursor = scene.sim().native_identity_cursor();
    assert!(
        { let __tp = scene.runtime.simulation.test_parts_mut(); crate::sim::native_identity::install_accepted_native_id_prefix(
            &*__tp.substrate.entities,
            __tp.native_unique_ids,
            &*__tp.houses,
            __tp.session.binary_frame(),
            __tp.session.tick(),
            cold_prefix
        ) }
        .is_err(),
        "a loaded world cannot remap its existing native identities"
    );
    assert_eq!(scene.sim().native_identity_cursor(), allocated_cursor);
    assert!(
        ReplayStartup::capture(
            &scene.runtime,
            ReplayLaunchInput::Slots(&launch),
            &scene.source,
            scene.map.ini.content_hash(),
            22,
            ReplayStartOptions {
                every_frame_network: true,
                ..Default::default()
            },
        )
        .is_err(),
        "serial headless paths do not satisfy the normal App replay contract"
    );
    let sim = &mut scene.runtime.simulation;
    // Model the ordinary App handoff, including its authoritative path
    // and scan policy; the headless reconstruction must install the same.
    crate::sim::movement::path_batch::batch_path_searches(&mut sim.test_parts_mut().path_batch);
    crate::sim::world::batch_target_scans(&mut sim.test_parts_mut().scan_batch);
    crate::sim::anim_class::present_effect_anims(&mut sim.test_parts_mut().effect_anims);
    sim.separate_turn_streams(true);
    assert_eq!(
        sim.houses()[&sim.session().current_house().unwrap()].native_scenario_name(),
        Some("ReplayGuest")
    );
    sim.test_parts_mut().session.install_network_timing(40);
    sim.test_parts_mut().session
        .install_network_command_timing(0, std::num::NonZeroU8::new(1).unwrap(), [0]);
    sim.test_parts_mut().session.configure_sequenced_clock(45);
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    let actor = sim
        .entities()
        .values_sorted()
        .find(|entity| {
            entity.owner() == sim.session().current_house().unwrap()
                && entity.locomotor.is_some()
        })
        .unwrap()
        .stable_id();
    let startup = ReplayStartup::capture(
        &scene.runtime,
        ReplayLaunchInput::Slots(&launch),
        &scene.source,
        scene.map.ini.content_hash(),
        22,
        ReplayStartOptions {
            every_frame_network: true,
            ..Default::default()
        },
    )
    .unwrap();
    let marker = serde_json::to_value(&startup).unwrap();
    assert!(marker.get("vera_commander_slots").is_none());
    let mut log = ReplayLog::new(ReplayHeader {
        version: REPLAY_VERSION,
        tick_hz: 45,
        seed: 0x5eed_015,
        map_name: "XMP03T4.MAP".into(),
        rules_hash: scene.runtime.resources.rules.simulation_config_hash(),
        pixel_conversion_bounds: scene.sim().session().pixel_conversion_bounds(),
    });
    log.startup = Some(Box::new(startup));
    let mut wrong_header = log.header.clone();
    wrong_header.version += 1;
    assert!(
        log.startup
            .as_ref()
            .unwrap()
            .validate_header(&wrong_header)
            .is_err()
    );
    wrong_header = log.header.clone();
    wrong_header.seed += 1;
    assert!(
        log.startup
            .as_ref()
            .unwrap()
            .validate_header(&wrong_header)
            .is_err()
    );
    let mut network = ReplayNetworkBoundary {
        every_frame_network: true,
        checksum: Default::default(),
    };
    for frame in 0..=32 {
        let mut commands = Vec::new();
        if frame == 10 {
            let mut record = CommandRecord::encode(0, 0, frame, &[]).unwrap();
            crate::sim::command::StopRecord {
                house_id: 0,
                frame,
                entity_id: i32::try_from(actor).unwrap(),
            }
            .write_into(&mut record);
            commands.push(CommandEnvelope::synchronized(
                record,
                scene.sim().session().tick(),
            ));
        }
        if frame == 32 {
            commands.push(CommandEnvelope::synchronized(
                crate::sim::command::ExitRecord {
                    house_id: 0,
                    frame: frame as u32,
                }
                .encode()
                .unwrap(),
                scene.sim().session().tick(),
            ));
        }
        let mut output = scene
            .runtime
            .advance_frame(
                &commands,
                22,
                TickLane::Ordinary,
                &mut FrameEffects::empty().with_network_commands(&mut network),
            )
            .unwrap();
        let admitted = output.take_admitted_commands();
        log.record_tick(output.tick.tick, admitted, output.tick.state_hash);
    }
    assert_eq!(log.ticks[31].tick, 32);
    assert_eq!(
        log.ticks[32].tick, 32,
        "EXIT skips the terminal frame commit"
    );
    assert!(scene.sim().quit_requested());
    assert!(log.ticks[32].commands.iter().any(|command| matches!(
        &command.payload,
        crate::sim::command::Command::SynchronizedRecord { record }
            if record.opcode() == crate::sim::command::EXIT_OPCODE
    )));
    assert!(scene.sim().session().started());
    log.finish(scene.sim());
    let decoded: ReplayLog =
        serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap();
    // Started is process lifecycle, deliberately absent from serialized
    // ScenarioSession. Reconstruction must retain the loader publication.
    assert!(!decoded.startup.as_ref().unwrap().session().started());
    let mut incomplete = decoded.clone();
    incomplete.startup.as_mut().unwrap().set_native_id_prefix_for_test(None);
    assert!(
        incomplete
            .standalone_startup()
            .unwrap_err()
            .to_string()
            .contains("native-ID startup prefix")
    );
    let verified = crate::headless_scenario::verify_replay(&root, &decoded, None).unwrap();
    assert_eq!(verified.checked_hashes, 33);
    assert_eq!(verified.final_tick, 32);
    assert_eq!(verified.final_state_hash, scene.sim().state_hash());
    // A -SPAWN replay's map exists only beside the replay file.
    let beside = tempfile::tempdir().unwrap();
    let map = beside.path().join("XMP03T4.MAP");
    std::fs::write(&map, assets.get("XMP03T4.MAP").unwrap()).unwrap();
    let verified =
        crate::headless_scenario::verify_replay(&root, &decoded, Some(map.to_str().unwrap()))
            .unwrap();
    assert_eq!(verified.checked_hashes, 33);
    assert_eq!(verified.final_state_hash, scene.sim().state_hash());
    // A different byte stream must be rejected even if the changed
    // line has no gameplay effect and the installed map still matches.
    let mut changed = std::fs::read(&map).unwrap();
    changed.extend_from_slice(b"\r\n; replay identity control\r\n");
    std::fs::write(&map, changed).unwrap();
    assert!(
        crate::headless_scenario::verify_replay(&root, &decoded, Some(map.to_str().unwrap()))
            .unwrap_err()
            .to_string()
            .contains("replay map bytes differ")
    );
    let mut corrupted = decoded;
    corrupted.ticks[10].state_hash = Some(1);
    assert!(
        crate::headless_scenario::verify_replay(&root, &corrupted, None)
            .unwrap_err()
            .to_string()
            .contains("state hash mismatch")
    );
}

#[test]
fn standalone_replay_rejects_missing_startup_before_opening_assets() {
    let replay = ReplayLog::new(ReplayHeader {
        version: 2,
        tick_hz: 45,
        seed: 7,
        map_name: "XMP03T4.MAP".into(),
        rules_hash: 0,
        pixel_conversion_bounds: Default::default(),
    });
    assert!(
        crate::headless_scenario::verify_replay(Path::new("absent-retail"), &replay, None)
            .unwrap_err()
            .to_string()
            .contains("no standalone startup")
    );
}

#[test]
#[ignore = "slow, loads two retail map payloads from independent loose directories"]
fn loose_map_copies_keep_scenario_identity_and_distinguish_other_content() {
    use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
    use crate::sim::snapshot::GameSnapshot;

    let root = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("retail RA2_DIR"));
    let assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let load = |dir: &Path, file: &str, name: &str| {
        let path = dir.join(file);
        std::fs::write(&path, assets.get(name).unwrap()).unwrap();
        let scene = crate::headless_scenario::load(&root, path.to_str().unwrap(), 901).unwrap();
        assert_eq!(scene.sim().session().map_name(), file);
        let (bytes, digest) = scene.source.physical_identity().unwrap();
        let map_hash = scene.map.ini.content_hash();
        let rules_hash = scene.runtime.resources.rules.simulation_config_hash();
        let state = scene.sim().state_hash();
        let save = GameSnapshot::save_validated(scene.sim(), map_hash, rules_hash, "loose map", 0);
        (
            (bytes, digest.to_owned()),
            map_hash,
            rules_hash,
            state,
            save,
        )
    };
    let name = "observation.map";
    let (source, map, rules, state, save) = load(first.path(), name, "XMP03T4.MAP");
    let (copy, copy_map, copy_rules, copy_state, _) = load(second.path(), name, "XMP03T4.MAP");
    assert_eq!(source, copy);
    assert_eq!(map, copy_map);
    assert_eq!(rules, copy_rules);
    assert_eq!(state, copy_state);
    let restored = GameSnapshot::load_validated(&save, copy_map, copy_rules, name).unwrap();
    assert_eq!(restored.sim.session().map_name(), name);

    let (same, _, _, renamed, _) = load(second.path(), "renamed.map", "XMP03T4.MAP");
    assert_eq!(same, source);
    assert_ne!(renamed, state);
    assert!(GameSnapshot::load_validated(&save, map, rules, "renamed.map").is_err());

    let (other, other_map, _, other_state, _) = load(second.path(), name, "XMP29U2.MAP");
    assert_ne!(other.1, source.1);
    assert_ne!(other_map, map);
    assert_ne!(other_state, state);
    assert!(GameSnapshot::load_validated(&save, other_map, rules, name).is_err());
}

#[test]
fn replay_recorded_with_phobos_on_verifies_under_default_phobos_auto() {
    use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
    use crate::sim::world::{FrameEffects, TickLane};
    use crate::util::phobos_launch::PhobosSetting;

    let Some((root, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut launch = crate::headless_scenario::battle_session(
        "XMP03T4.MAP",
        &[(
            crate::skirmish_launch::LaunchCountry::Russia,
            crate::skirmish_launch::AiDifficulty::Normal,
        )],
    );
    launch.humans[0].name = "PhobosReplayPlayer".to_owned();
    let descriptor =
        crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(launch.clone())
            .unwrap();
    let mut assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL)
        .unwrap()
        .with_ini_roots(&Default::default())
        .unwrap();
    assets.set_phobos_setting(PhobosSetting::On);
    let mut scene = crate::headless_scenario::load_with_registered_scenario_assets(
        &root,
        "XMP03T4.MAP",
        0x5eed_025,
        descriptor,
        &mut assets,
    )
    .unwrap();
    assert!(
        scene.runtime.resources.rules.phobos(),
        "recording world must have Phobos enabled"
    );
    let sim = &mut scene.runtime.simulation;
    crate::sim::replay::prepare_authored_replay_world(sim);
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    let startup = ReplayStartup::capture(
        &scene.runtime,
        ReplayLaunchInput::Slots(&launch),
        &scene.source,
        scene.map.ini.content_hash(),
        22,
        ReplayStartOptions {
            every_frame_network: false,
            phobos_setting: Some(PhobosSetting::On),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(startup.phobos_setting(), Some(PhobosSetting::On));

    let mut log = ReplayLog::new(ReplayHeader {
        version: REPLAY_VERSION,
        tick_hz: 45,
        seed: 0x5eed_025,
        map_name: "XMP03T4.MAP".into(),
        rules_hash: scene.runtime.resources.rules.simulation_config_hash(),
        pixel_conversion_bounds: scene.sim().session().pixel_conversion_bounds(),
    });
    log.startup = Some(Box::new(startup));
    let mut network = ReplayNetworkBoundary {
        every_frame_network: false,
        checksum: Default::default(),
    };
    for _ in 0..3 {
        let mut output = scene
            .runtime
            .advance_frame(
                &[],
                22,
                TickLane::Ordinary,
                &mut FrameEffects::empty().with_network_commands(&mut network),
            )
            .unwrap();
        let admitted = output.take_admitted_commands();
        log.record_tick(output.tick.tick, admitted, output.tick.state_hash);
    }
    log.finish(scene.sim());

    // Roundtrip through JSON and verify under a fresh AssetManager (default Phobos=Auto).
    let mut wire = serde_json::to_value(&log).unwrap();
    assert_eq!(wire["startup"]["phobos_setting"], serde_json::json!("On"));
    let decoded: ReplayLog = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(
        decoded.standalone_startup().unwrap().phobos_setting(),
        Some(PhobosSetting::On)
    );
    let verified = crate::headless_scenario::verify_replay(&root, &decoded, None).unwrap();
    assert_eq!(verified.checked_hashes, 3);
    assert_eq!(verified.final_state_hash, scene.sim().state_hash());

    // Legacy replay JSON without `phobos_setting` still deserializes cleanly as `None`
    // and fails verification with a rules hash mismatch under default stock Auto.
    wire["startup"]
        .as_object_mut()
        .unwrap()
        .remove("phobos_setting");
    let legacy: ReplayLog = serde_json::from_value(wire).unwrap();
    assert_eq!(legacy.standalone_startup().unwrap().phobos_setting(), None);
    let err = crate::headless_scenario::verify_replay(&root, &legacy, None)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("replay rules/art differ") || err.contains("rules hash mismatch"),
        "expected rules mismatch without phobos_setting, got: {err}"
    );
}
