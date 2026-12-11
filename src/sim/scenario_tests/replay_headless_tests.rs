use crate::sim::command::{CommandEnvelope, CommandRecord};
use crate::sim::replay::*;
use std::path::Path;

#[test]
#[ignore = "slow; authored retail Battle load and standalone replay reconstruction"]
fn authored_ai_match_reconstructs_and_checks_actual_command_hashes() {
    authored_match_reconstructs(
        crate::skirmish_launch::AiDifficulty::Normal,
        false,
        false,
        crate::rules::vera_ai::AiProfile::Vera,
    );
}

#[test]
#[ignore = "slow; authored retail Battle load and standalone replay reconstruction"]
fn authored_original_fixed_match_reconstructs_and_checks_actual_command_hashes() {
    authored_match_reconstructs(
        crate::skirmish_launch::AiDifficulty::Hard,
        false,
        false,
        crate::rules::vera_ai::AiProfile::OriginalFixed,
    );
}

fn authored_match_reconstructs(
    difficulty: crate::skirmish_launch::AiDifficulty,
    previous: bool,
    legacy_rules: bool,
    ai: crate::rules::vera_ai::AiProfile,
) {
    use crate::sim::world::{FrameEffects, TickLane};
    let root = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("retail RA2_DIR"));
    let mut launch = crate::headless_scenario::battle_session(
        "XMP03T4.MAP",
        &[(crate::skirmish_launch::LaunchCountry::Russia, difficulty)],
    );
    launch.set_computer_ai(launch.opponents[0].raw_slot_index, ai);
    launch.humans[0].name = "ReplayGuest".to_owned();
    if previous {
        launch
            .previous_vera_slots
            .push(launch.opponents[0].raw_slot_index);
    }
    launch.mode = crate::skirmish_launch::SkirmishLaunchMode::stock(
        crate::skirmish_launch::BATTLE_MODE_ID,
    )
    .unwrap();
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
    let mode = crate::sim::scenario_session::ScenarioGameMode::Wol;
    let mut descriptor =
        crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(launch.clone())
            .unwrap();
    if legacy_rules {
        descriptor = descriptor.with_rule_policy(
            mode.stock_rule_policy(Some(launch.mode.class))
                .with_vera_commander_player_rules(false),
        );
    }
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
        crate::sim::native_identity::install_accepted_native_id_prefix(
            &scene.runtime.simulation.substrate.entities,
            &mut scene.runtime.simulation.native_unique_ids,
            &scene.runtime.simulation.houses,
            scene.runtime.simulation.session.binary_frame(),
            scene.runtime.simulation.session.tick(),
            cold_prefix
        )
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
    crate::sim::movement::path_batch::batch_path_searches(&mut sim.path_batch);
    crate::sim::world::batch_target_scans(&mut sim.scan_batch);
    crate::sim::anim_class::present_effect_anims(&mut sim.effect_anims);
    sim.separate_turn_streams(true);
    assert_eq!(
        sim.houses()[&sim.session().current_house().unwrap()].native_scenario_name(),
        Some("ReplayGuest")
    );
    sim.session.install_network_timing(40);
    sim.session
        .install_network_command_timing(0, std::num::NonZeroU8::new(1).unwrap(), [0]);
    sim.session.configure_sequenced_clock(45);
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
    let commander =
        difficulty == crate::skirmish_launch::AiDifficulty::Hard && !previous && ai.plays_vera();
    let expected = commander.then(|| serde_json::json!([launch.opponents[0].raw_slot_index]));
    assert_eq!(marker.get("vera_commander_slots"), expected.as_ref());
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
    let beside = std::env::temp_dir().join(format!(
        "vera20k-replay-{}-{}-{previous}",
        std::process::id(),
        difficulty.as_i32()

    ));
    std::fs::create_dir_all(&beside).unwrap();
    let map = beside.join("XMP03T4.MAP");
    std::fs::write(&map, assets.get("XMP03T4.MAP").unwrap()).unwrap();
    let verified = crate::headless_scenario::verify_replay(&root, &decoded, map.to_str());
    // Remove the map this test wrote, then its now-empty directory.
    std::fs::remove_file(&map).unwrap();
    std::fs::remove_dir(&beside).unwrap();
    assert_eq!(verified.unwrap().final_state_hash, scene.sim().state_hash());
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
