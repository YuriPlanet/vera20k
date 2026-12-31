//! Replay files and playback. File access and decompression belong to the
//! snapshot crate. Simulation fixtures use the same in-memory player.

use std::io::Read;
use std::path::Path;

const MAX_REPLAY_BYTES: u64 = 512 << 20;

use anyhow::{Context, Result};
use serde::Deserialize;

mod player;
pub use player::*;
mod archive;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use archive::LiveMinutes;

impl ReplayLog {
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_bound(path).map(|(replay, _)| replay)
    }

    /// Decode and bind the exact immutable bytes used by a rendered capture.
    pub fn load_bound(path: &Path) -> Result<(Self, String)> {
        if archive::matches(path) {
            return archive::open(path);
        }
        let mut bytes = Vec::new();
        replay_reader(path)?
            .take(MAX_REPLAY_BYTES + 1)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() as u64 <= MAX_REPLAY_BYTES,
            "replay exceeds size limit"
        );
        let replay = Self::decode_json(&bytes)?;
        Ok((replay, crate::util::sha256::sha256_hex(&bytes)))
    }

    /// Read the list entry without allocating the recorded frame journal.
    pub fn inspect(
        path: &Path,
    ) -> Result<(String, crate::sim::scenario_session::ScenarioGameMode)> {
        if archive::matches(path) {
            return archive::inspect(path);
        }
        #[derive(Deserialize)]
        struct Inspection {
            header: ReplayHeader,
            startup: Option<ReplayStartup>,
            ending: Option<serde::de::IgnoredAny>,
        }

        let file: Inspection = serde_json::from_reader(std::io::BufReader::new(
            replay_reader(path)?.take(MAX_REPLAY_BYTES),
        ))?;
        let startup = file
            .startup
            .context("diagnostic log has no standalone startup")?;
        startup.validate_header(&file.header)?;
        file.ending
            .context("diagnostic replay has no completed endpoint")?;
        Ok((file.header.map_name, startup.recorded_game_mode()))
    }
}

fn replay_reader(path: &Path) -> Result<Box<dyn std::io::Read>> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let file = std::fs::File::open(path);
    // The browser holds the whole file the page handed over.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let file = crate::util::file_system::read_shared(path).map(std::io::Cursor::new);
    let file =
        file.with_context(|| format!("Failed to open diagnostic log: {}", path.display()))?;
    if path.extension().is_some_and(|ext| ext == "gz") {
        Ok(Box::new(flate2::read::GzDecoder::new(file)))
    } else {
        Ok(Box::new(file))
    }
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests {
    use super::*;
    use crate::sim::command::{COMMAND_RECORD_LEN, CommandEnvelope, CommandRecord};
    use crate::sim::world::Simulation;

    #[test]
    fn diagnostic_replay_metadata_is_optional_and_round_trips() {
        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: REPLAY_VERSION,
            tick_hz: 45,
            seed: 7,
            map_name: "Test.map".to_owned(),
            rules_hash: 17,
        });
        let old = serde_json::to_vec(&log).unwrap();
        assert!(!String::from_utf8_lossy(&old).contains("metadata"));
        assert_eq!(ReplayLog::decode_json(&old).unwrap().metadata, None);
        for commit in [None, Some("abc123".to_owned())] {
            log.metadata = Some(ReplayMetadata {
                game_version: "0.5.4".to_owned(),
                vera20k_commit: commit,
            });
            let bytes = serde_json::to_vec(&log).unwrap();
            let decoded = ReplayLog::decode_json(&bytes).unwrap();
            assert_eq!(decoded.metadata, log.metadata);
            assert_eq!(decoded.header.rules_hash, 17);
        }
    }

    #[test]
    fn obsolete_diagnostic_replay_versions_are_rejected_before_startup_decode() {
        // Version 6 predates the per-building superweapon launch (0x35).
        let old_log = br#"{"header":{"version":6},"startup":{"version":6},"ticks":[]}"#;
        let error = ReplayLog::decode_json(old_log).unwrap_err().to_string();
        assert!(error.contains("incompatible diagnostic replay version 6; expected 7"));

        let old_startup = br#"{"header":{"version":7},"startup":{"version":5},"ticks":[]}"#;
        let error = ReplayLog::decode_json(old_startup).unwrap_err().to_string();
        assert!(error.contains("incompatible replay startup version 5; expected 6"));

        // Version 8 was never released, and 10 is newer than this build.
        for version in [8, 10] {
            let log = format!(
                r#"{{"header":{{"version":7}},"startup":{{"version":{version}}},"ticks":[]}}"#
            );
            let error = ReplayLog::decode_json(log.as_bytes()).unwrap_err();
            assert!(
                error.to_string().contains(&format!(
                    "incompatible replay startup version {version}; expected 6"
                )),
                "{error}"
            );
        }
    }

    use crate::sim::command::Command;

    /// VERA AI and the modules give their orders with the command dispatch,
    /// which a LAN match runs on its send frames only. So does its playback,
    /// at the rate the match had on that frame.
    #[test]
    fn playback_keeps_a_lan_matchs_command_frames() {
        use crate::sim::world::{NetworkCommandBoundary, NetworkQueueContext, NetworkQueuePass};
        let dispatched = |sim: &mut Simulation, every_frame_network| {
            let mut playback = ReplayNetworkBoundary {
                checksum: Default::default(),
                every_frame_network,
            };
            let mut pass = |frame| {
                let context = NetworkQueueContext { frame, checksum: 0 };
                playback
                    .exchange_commands(context, &mut sim.network_command_queues())
                    .unwrap()
            };
            pass(1)?;
            let frames = (0..=12).filter(|&frame| match pass(frame) {
                Some(NetworkQueuePass::Dispatch) => true,
                Some(NetworkQueuePass::SkipDispatch) => false,
                other => panic!("{other:?}"),
            });
            Some(frames.collect::<Vec<u32>>())
        };
        let mut sim = Simulation::with_seed(7);
        assert_eq!(dispatched(&mut sim, false), None, "an offline match");
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        sim.install_network_timing(10);
        for (rate, frames) in [(5, vec![5, 10]), (3, vec![3, 6, 9, 12])] {
            let rate = std::num::NonZeroU8::new(rate).unwrap();
            sim.network_command_queues().install_timing(0, rate, [0, 1]);
            assert_eq!(dispatched(&mut sim, false), Some(frames));
        }
        // An online room's relay orders every frame, whatever the timing.
        assert_eq!(dispatched(&mut sim, true), Some((1..=12).collect()));
    }

    #[test]
    fn native_frame_layout_and_unknown_command_bytes_round_trip() {
        let mut unknown = [0x7b; COMMAND_RECORD_LEN];
        unknown[0] = 0xfe;
        unknown[1] = 0xa4;
        unknown[2] = 3;
        unknown[3..7].copy_from_slice(&17_i32.to_le_bytes());
        let command = CommandRecord::decode_exact(&unknown).unwrap();

        let presentation = NativeReplayPresentation::new(
            [1, 2, 3, 4, 5, 6, 7, 8],
            vec![0x3400_0001, 0x3400_0002],
            [0x1122_3344, 0x5566_7788],
        );
        let frame = NativeReplayFrame::record(presentation, 17, true, [&command]);
        let replay = NativeReplay {
            header: NativeReplayHeader::new(9, "x.map"),
            frames: vec![frame],
        };

        let bytes = replay.encode().unwrap();
        assert_eq!(&bytes[0x1d0..0x1d8], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&bytes[0x1d8..0x1dc], &2_i32.to_le_bytes());
        assert_eq!(&bytes[0x1dc..0x1e0], &0x6800_0003_u32.to_le_bytes());
        assert_eq!(&bytes[0x1e0..0x1e4], &0x3400_0001_u32.to_le_bytes());
        assert_eq!(&bytes[0x1e4..0x1e8], &0x3400_0002_u32.to_le_bytes());
        assert_eq!(&bytes[0x1e8..0x1ec], &0x1122_3344_u32.to_le_bytes());
        assert_eq!(&bytes[0x1ec..0x1f0], &0x5566_7788_u32.to_le_bytes());
        assert_eq!(&bytes[0x1f0..0x1f4], &1_i32.to_le_bytes());
        assert_eq!(&bytes[0x1f4..0x263], &unknown);
        assert_eq!(
            NativeReplay::decode_with_command_schedule(&bytes, |_, _| true).unwrap(),
            replay
        );
    }

    #[test]
    fn native_selection_checksum_wraps_and_playback_starts_from_header() {
        assert_eq!(selection_checksum(&[u32::MAX, 2]), 1);
        assert_eq!(pack_selection_identity(0, 123), u32::MAX);
        assert_eq!(pack_selection_identity(0x34, 0xff12_3456), 0x3412_3456);

        let mut live_cursor = [44, 55];
        let captured = NativeReplayPresentation::record([0; 8], vec![1], &mut live_cursor);
        assert_eq!(captured.cursor, [44, 55]);
        assert_eq!(live_cursor, [0, 0]);

        let replay = NativeReplay {
            header: NativeReplayHeader::new(0xdead_beef, "arena.map"),
            frames: vec![
                NativeReplayFrame::record(
                    NativeReplayPresentation::new([0; 8], vec![1], [0; 2]),
                    0,
                    true,
                    std::iter::empty::<&CommandRecord>(),
                ),
                NativeReplayFrame::record(
                    NativeReplayPresentation::new([0; 8], vec![2], [0; 2]),
                    1,
                    true,
                    std::iter::empty::<&CommandRecord>(),
                ),
            ],
        };
        let mut playback = replay
            .initialize_playback(|header| {
                Ok::<_, ()>((header.seed, header.scenario_name(), Vec::<u32>::new()))
            })
            .unwrap();
        assert_eq!(playback.state.0, 0xdead_beef);
        assert_eq!(playback.state.1, "arena.map");
        while let Some(presentation) = playback.begin_frame() {
            playback.state.2.push(presentation.selected_objects[0]);
            assert!(playback.finish_frame().unwrap().is_empty());
        }
        assert_eq!(playback.state.2, vec![1, 2]);
    }

    /// Play one recorded command built from the replay's real House id and
    /// return the playback error.
    fn play_unknown_id(
        command: impl FnOnce(crate::sim::intern::InternedId) -> CommandEnvelope,
    ) -> String {
        use crate::sim::runtime::SimRuntime;
        let mut sim = Simulation::with_seed(73);
        let human = sim.intern("Human");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                human, 0, None, true, 0, 10,
            ));
        let mut runtime = SimRuntime::from_simulation(sim);
        let mut replay = ReplayLog::new(ReplayHeader {
            version: REPLAY_VERSION,
            tick_hz: 15,
            seed: 73,
            map_name: runtime.simulation.session().map_name().to_owned(),
            rules_hash: 0,
            pixel_conversion_bounds: runtime.simulation.session().pixel_conversion_bounds(),
        });
        replay.record_tick(0, vec![command(human)], None);
        let mut playback =
            ReplayPlayback::from_runtime(&mut runtime, std::sync::Arc::new(replay), 33).unwrap();
        let error = playback
            .advance(&mut runtime, &mut crate::sim::world::FrameEffects::empty())
            .unwrap_err();
        assert_eq!(playback.failure(), Some(format!("{error:#}").as_str()));
        format!("{error:#}")
    }

    #[test]
    fn replay_refuses_a_command_from_an_unknown_house() {
        let error = play_unknown_id(|_| {
            let select = Command::Select {
                entity_ids: Vec::new(),
                additive: false,
            };
            CommandEnvelope::new(
                crate::sim::intern::InternedId::from_index(u32::MAX),
                0,
                select,
            )
        });
        assert_eq!(
            error,
            "replay command names an unknown house or type at tick 0"
        );
    }

    #[test]
    fn replay_refuses_a_command_naming_an_unknown_type() {
        let error = play_unknown_id(|human| {
            let queue = Command::QueueProduction {
                type_id: crate::sim::intern::InternedId::from_index(u32::MAX),
            };
            CommandEnvelope::new(human, 0, queue)
        });
        assert_eq!(
            error,
            "replay command names an unknown house or type at tick 0"
        );
    }

    #[test]
    fn diagnostic_log_json_roundtrip() {
        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: 1,
            tick_hz: 30,
            seed: 42,
            map_name: "test".to_string(),
            rules_hash: 123,
        });
        log.record_tick(
            1,
            vec![
                CommandEnvelope::new(
                    crate::sim::intern::test_intern("Americans"),
                    1,
                    Command::SetRally {
                        rx: 10,
                        ry: 11,
                        producer_ids: vec![1, 2],
                    },
                ),
                CommandEnvelope::synchronized(
                    CommandRecord::encode(
                        0xfe,
                        2,
                        7,
                        &[0xa5; crate::sim::command::COMMAND_RECORD_PAYLOAD_LEN],
                    )
                    .unwrap(),
                    1,
                ),
            ],
            Some(999),
        );
        // A tick that did not hash leaves its hash out.
        log.record_tick(2, Vec::new(), None);
        log.initial_scenario_services
            .push(RecordedServiceInput::Scenario(ScenarioServiceInput::Pause));
        log.ticks[0]
            .scenario_services
            .push(RecordedServiceInput::Scenario(ScenarioServiceInput::Resume));
        let mut bytes = Vec::new();
        log.write_json(&mut bytes).expect("write diagnostic log");
        let json = std::str::from_utf8(&bytes).expect("JSON is UTF-8");
        assert_eq!(json.matches("state_hash").count(), 1);
        let parsed: ReplayLog = serde_json::from_slice(&bytes).expect("deserialize");
        assert_eq!(parsed.header.tick_hz, 30);
        assert_eq!(parsed.ticks.len(), 2);
        assert_eq!(parsed.ticks[0].tick, 1);
        assert_eq!(parsed.ticks[0].state_hash, Some(999));
        assert_eq!(parsed.ticks[0].commands, log.ticks[0].commands);
        assert_eq!(
            parsed.initial_scenario_services,
            log.initial_scenario_services
        );
        assert_eq!(
            parsed.ticks[0].scenario_services,
            log.ticks[0].scenario_services
        );
        assert_eq!(parsed.ticks[1].state_hash, None);
    }

    #[test]
    fn gsi_01_04_exit_diagnostic_replay_roundtrips_without_native_version_bump() {
        let mut sim = Simulation::with_seed(7);
        let owner = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        sim.session_mut_for_test().set_tick_for_test(3);
        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: 1,
            tick_hz: 15,
            seed: 7,
            map_name: "abort.map".to_string(),
            rules_hash: 9,
        });
        log.record_tick(
            4,
            vec![CommandEnvelope::new(owner, 4, Command::ExitMatch)],
            Some(11),
        );

        let json = serde_json::to_string(&log).unwrap();
        let decoded: ReplayLog = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded.header.version, 1);
        assert_eq!(decoded.ticks[0].commands[0].payload, Command::ExitMatch);
        assert_eq!(NATIVE_REPLAY_VERSION, 10);

        let hashes = ReplayRunner::run_fixture(&mut sim, &decoded, None, None, 33);
        assert_eq!(hashes.len(), 1);
        assert!(sim.quit_requested());
        assert_eq!(sim.take_executed_exit_owner(), Some(owner));
        assert_eq!(sim.take_executed_exit_owner(), None);
    }

    #[test]
    fn diagnostic_replay_reproduces_midmatch_game_speed_transition() {
        let make_sim = || {
            let mut sim = Simulation::with_seed(7);
            sim.hash_state_every(std::num::NonZeroU64::MIN);
            let owner = sim.intern("Local");
            sim.houses_mut_for_test()
                .register(crate::sim::house_state::HouseState::new(
                    owner, 0, None, true, 0, 10,
                ));
            (sim, owner)
        };
        let (mut recorded, owner) = make_sim();
        let command = CommandEnvelope::new(owner, 1, Command::SetGameSpeed { speed: 4 });
        let tick = recorded.advance_tick(std::slice::from_ref(&command), None, None, None, 67);
        assert_eq!(recorded.session().game_options().game_speed, 4);

        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: 1,
            tick_hz: 15,
            seed: 7,
            map_name: "speed.map".to_string(),
            rules_hash: 0,
        });
        log.record_tick(tick.tick, vec![command], tick.state_hash);
        let json = serde_json::to_string(&log).expect("serialize GameSpeed replay");
        let decoded: ReplayLog = serde_json::from_str(&json).expect("decode GameSpeed replay");

        let (mut replayed, _) = make_sim();
        let hashes = ReplayRunner::run_fixture(&mut replayed, &decoded, None, None, 67);
        assert_eq!(hashes, vec![tick.state_hash]);
        assert_eq!(replayed.session().game_options().game_speed, 4);
        assert_eq!(replayed.state_hash(), recorded.state_hash());
        assert_eq!(NATIVE_REPLAY_VERSION, 10);
    }

    #[test]
    fn diagnostic_replay_retains_a_future_admission_until_its_frame() {
        let mut sim = Simulation::with_seed(7);
        let owner = sim.intern("Local");
        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: 1,
            tick_hz: 15,
            seed: 7,
            map_name: "future-command.map".to_string(),
            rules_hash: 0,
        });
        log.record_tick(
            1,
            vec![CommandEnvelope::new(
                owner,
                9,
                Command::Stop { entity_id: 41 },
            )],
            Some(0),
        );
        log.record_tick(2, Vec::new(), Some(0));

        let hashes = ReplayRunner::run_fixture(&mut sim, &log, None, None, 33);

        assert_eq!(hashes.len(), 2);
        assert!(
            matches!(sim.pending_command_snapshot().as_slice(), [command] if command.execute_tick == 9),
            "the admission journal retains accepted future work"
        );
    }

    #[test]
    fn diagnostic_replay_reconciles_each_recorded_admission_once() {
        let mut sim = Simulation::with_seed(7);
        let owner = sim.intern("Local");
        let place = CommandEnvelope::new(
            owner,
            1,
            Command::PlaceProducedMobile {
                category: crate::sim::production::ProductionCategory::Infantry,
            },
        );
        let future = CommandEnvelope::new(owner, 9, place.payload.clone());
        let unrelated = CommandEnvelope::new(owner, 1, Command::Stop { entity_id: 41 });
        sim.queue_commands([
            place.clone(),
            unrelated.clone(),
            place.clone(),
            future.clone(),
        ]);

        let due = sim.take_due_replay_commands([place.clone(), future.clone()]);

        assert_eq!(due, [place.clone(), future]);
        assert_eq!(
            sim.pending_command_snapshot(),
            &[unrelated, place],
            "each recorded admission consumes one matching copy, including future work"
        );
    }

    #[test]
    fn replay_restores_the_pathfinder_selected_for_the_match() {
        use crate::rules::personal_rules::PersonalRules;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry, battle_session};

        let session = battle_session("test.map", &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
        let mut admitted = Simulation::with_seed(5).session().clone();
        let class = Some(session.mode.class);
        let mode = ScenarioGameMode::Skirmish;
        admitted.install_admission(mode, class, mode.stock_rule_policy(class));
        for retail in [true, false] {
            let mut options = ReplayStartOptions::default();
            options.personal_rules = PersonalRules::for_room(retail);
            let blueprint = MatchStartBlueprint::capture(
                ReplayLaunchInput::Slots(&session),
                &admitted,
                options,
            )
            .unwrap();
            let wire = serde_json::to_vec(&blueprint).unwrap();
            let recorded: MatchStartBlueprint = serde_json::from_slice(&wire).unwrap();
            let launch = recorded.launch_descriptor("test.map", &[]).unwrap();
            assert_eq!(
                launch.personal_rules().unwrap(),
                &PersonalRules::for_room(retail)
            );
        }
    }

    #[test]
    fn continuation_locals_round_trip_before_the_map_assigns_its_own_flags() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::campaign_carry_over::CampaignCarryOver;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::skirmish_launch::{SkirmishLaunchMode, battle_session};

        use crate::sim::trigger_runtime::RetainedLocalVariables;

        let load = |variables: &str, prior: Option<RetainedLocalVariables>| {
            let mut map = crate::map::rmg::emit::empty_map_file(&Default::default(), 16, 16);
            map.local_variables = crate::map::variable_names::parse_local_variables(
                &IniFile::from_str(&format!("[VariableNames]\n{variables}")),
            );
            let mut sim = Simulation::with_seed(5);
            if let Some(prior) = prior {
                sim.inherit_local_variables_for_fresh_load(prior);
            }
            sim.initialize_trigger_definitions(&map, &Default::default(), None, None, None);
            sim
        };

        let previous = load("7=Previous,1\n8=Previous,1\n99=Last,1\n", None);
        let locals = previous.retain_local_variables_for_fresh_load();
        drop(previous);
        let mut session = battle_session("coop.map", &[]);
        session.mode = SkirmishLaunchMode::stock(3).unwrap();
        let class = Some(session.mode.class);
        let capture = |mode: ScenarioGameMode, record, flags| {
            let mut admitted = Simulation::with_seed(5).session().clone();
            admitted.install_admission(mode, class, mode.stock_rule_policy(class));
            MatchStartBlueprint::capture(
                ReplayLaunchInput::Slots(&session),
                &admitted,
                ReplayStartOptions {
                    campaign_carry_over: record,
                    continuation_locals: flags,
                    ..Default::default()
                },
            )
        };
        let record = Some(CampaignCarryOver::CLEARED);
        let lan = ScenarioGameMode::Lan;
        let start = capture(lan, record, Some(locals.clone())).unwrap();
        let wire = serde_json::to_vec(&start).unwrap();
        let recorded: MatchStartBlueprint = serde_json::from_slice(&wire).unwrap();
        let launch = recorded.launch_descriptor("coop.map", &[]).unwrap();
        let next = "7=Unassigned\n8=Cleared,0\n9=Set,1\n";
        let playback = load(next, launch.continuation_locals());
        assert!(playback.trigger_runtime().local_variable_is_set(7));
        assert!(!playback.trigger_runtime().local_variable_is_set(8));
        assert!(playback.trigger_runtime().local_variable_is_set(9));
        assert!(playback.trigger_runtime().local_variable_is_set(99));
        assert_eq!(
            playback.state_hash(),
            load(next, Some(locals.clone())).state_hash()
        );

        let mut old = serde_json::to_value(&start).unwrap();
        old.as_object_mut().unwrap().remove("continuation_locals");
        let old_start: MatchStartBlueprint = serde_json::from_value(old.clone()).unwrap();
        let launch = old_start.launch_descriptor("coop.map", &[]).unwrap();
        assert!(launch.continuation_locals().is_none());
        for invalid in [vec![100], vec![7, 7], vec![8, 7]] {
            old["continuation_locals"] = serde_json::json!(invalid);
            assert!(serde_json::from_value::<MatchStartBlueprint>(old.clone()).is_err());
        }
        assert!(capture(lan, None, Some(locals.clone())).is_err());
        assert!(capture(ScenarioGameMode::Wol, None, Some(locals)).is_err());
    }

    #[test]
    fn replay_restores_the_seats_own_starting_credits() {
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry, SeatCredits, battle_session};

        let mut session =
            battle_session("test.map", &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
        let mut admitted = Simulation::with_seed(5).session().clone();
        let class = Some(session.mode.class);
        let mode = ScenarioGameMode::Skirmish;
        admitted.install_admission(mode, class, mode.stock_rule_policy(class));
        let capture = |session: &crate::skirmish_launch::SkirmishLaunchSession| {
            let blueprint = MatchStartBlueprint::capture(
                ReplayLaunchInput::Slots(session),
                &admitted,
                ReplayStartOptions::default(),
            )
            .unwrap();
            serde_json::to_value(&blueprint).unwrap()
        };
        // A match without them records what it recorded before them.
        assert!(capture(&session).get("seat_credits").is_none());
        let seats = vec![
            SeatCredits {
                row: 0,
                player: Some(session.local_player().name.clone()),
                credits: 9050,
            },
            SeatCredits {
                row: session.opponents[0].raw_slot_index,
                player: None,
                credits: 10950,
            },
        ];
        session.options.set_seat_credits(seats.clone()).unwrap();
        let recorded: MatchStartBlueprint = serde_json::from_value(capture(&session)).unwrap();
        let launch = recorded.launch_descriptor("test.map", &[]).unwrap();
        assert_eq!(launch.session().options.seat_credits, seats);
    }

    #[test]
    fn easy_and_medium_replays_keep_the_recorded_controller() {
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry, battle_session};

        let session = battle_session(
            "test.map",
            &[
                (LaunchCountry::Russia, AiDifficulty::Easy),
                (LaunchCountry::America, AiDifficulty::Normal),
            ],
        );
        let mut admitted = Simulation::with_seed(5).session().clone();
        let class = Some(session.mode.class);
        let mode = ScenarioGameMode::Skirmish;
        admitted.install_admission(mode, class, mode.stock_rule_policy(class));
        let recorded = MatchStartBlueprint::capture(
            ReplayLaunchInput::Slots(&session),
            &admitted,
            ReplayStartOptions::default(),
        )
        .unwrap();
        let mut wire = serde_json::to_value(&recorded).unwrap();
        assert_eq!(wire["original_ai_slots"], serde_json::json!([1, 2]));
        let restored = recorded.launch_descriptor("test.map", &[]).unwrap();
        assert_eq!(restored.session().original_ai_slots, [1, 2]);
        assert!(restored.session().previous_vera_slots.is_empty());

        // Old team AI games had no Westwood marker for either seat. A
        // multiplayer bonus could also give Medium a Hard commander.
        wire.as_object_mut().unwrap().remove("original_ai_slots");
        let old: MatchStartBlueprint = serde_json::from_value(wire).unwrap();
        let team = old.launch_descriptor("test.map", &[]).unwrap();
        assert_eq!(team.session().previous_vera_slots, [1, 2]);
        let bonus = old.launch_descriptor("test.map", &[2]).unwrap();
        let session = bonus.session();
        assert_eq!(session.previous_vera_slots, [1]);
        assert_eq!(session.legacy_commander_slots, [2]);
        for seat in &session.opponents {
            assert_eq!(session.computer_profile(seat), AiProfile::Vera);
        }
    }

    #[test]
    fn westwood_brutal_replays_distinguish_all_three_historical_hard_controllers() {
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry, battle_session};

        let session = battle_session(
            "test.map",
            &[
                (LaunchCountry::Russia, AiDifficulty::Hard),
                (LaunchCountry::America, AiDifficulty::Vera),
            ],
        );
        let mut admitted = Simulation::with_seed(5).session().clone();
        let class = Some(session.mode.class);
        let mode = ScenarioGameMode::Skirmish;
        admitted.install_admission(mode, class, mode.stock_rule_policy(class));
        let blueprint = MatchStartBlueprint::capture(
            ReplayLaunchInput::Slots(&session),
            &admitted,
            ReplayStartOptions::default(),
        )
        .unwrap();
        let mut wire = serde_json::to_value(&blueprint).unwrap();
        assert_eq!(wire["original_ai_slots"], serde_json::json!([1]));
        let restore = |wire: &serde_json::Value, commanders: &[u8]| {
            let recorded: MatchStartBlueprint = serde_json::from_value(wire.clone()).unwrap();
            let launch = recorded.launch_descriptor("test.map", commanders).unwrap();
            let session = launch.session();
            assert_eq!(
                session.computer_profile(&session.opponents[1]),
                AiProfile::Adaptive
            );
            (
                session.computer_profile(&session.opponents[0]),
                session.previous_vera_slots.clone(),
            )
        };
        assert_eq!(restore(&wire, &[2]), (AiProfile::Original, vec![]));
        wire.as_object_mut().unwrap().remove("original_ai_slots");
        assert_eq!(restore(&wire, &[1, 2]), (AiProfile::Vera, vec![]));
        assert_eq!(restore(&wire, &[2]), (AiProfile::Vera, vec![1]));
    }
}
