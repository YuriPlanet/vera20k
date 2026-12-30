use super::test_support::{player, recording};
use super::*;
use crate::rules::cncnet_client::CncnetClient;
use crate::sim::replay::yrrp::{DroppedHouse, RecordedRng, RecordedSettings};

/// The mode is part of the match's rules; the lobby's choice is not enough.
#[test]
fn a_recorded_red_alert_2_match_keeps_its_mode_in_the_rules() {
    for ra2_mode in [false, true] {
        let mut recording = recording();
        recording.settings.ra2_mode = ra2_mode;
        let launch = launch(&recording).unwrap();
        let rules = launch.personal_rules().unwrap().recording().unwrap();
        assert_eq!(rules.ra2_mode(), ra2_mode);
    }
}

#[test]
fn the_recorded_settings_start_the_match() {
    let mut recording = recording();
    recording.settings.players[1].start = Some(5);
    let launch = launch(&recording).unwrap();
    let session = launch.session();
    let names = session.humans.iter().map(|human| human.name.as_str());
    assert!(names.eq(["Player 1", "Player 2"]));
    let seats: Vec<_> = session
        .humans
        .iter()
        .map(|human| {
            (
                human.raw_slot_index,
                human.slot.country,
                human.slot.color_index,
                human.slot.start_position,
            )
        })
        .collect();
    assert_eq!(
        seats,
        [
            (
                Some(0),
                LaunchCountry::from_country_index(0),
                1,
                LaunchStartPosition::Auto
            ),
            (
                Some(1),
                LaunchCountry::from_country_index(6),
                4,
                LaunchStartPosition::Position(5)
            ),
        ]
    );
    assert_eq!(session.local_player_index, 1);
    let options = &session.options;
    assert_eq!(
        (
            options.starting_credits,
            options.unit_count,
            options.tech_level,
            options.game_speed
        ),
        (7500, 3, 9, 1)
    );
    assert!(options.short_game && options.bases && options.crates && options.multi_engineer);
    assert!(options.build_off_ally && options.harvester_truce);
    assert!(!options.super_weapons && !options.mcv_redeploy && !options.bridges_destroyable);
    assert!(!options.fog_of_war && !options.ally_change_allowed);
    assert_eq!(
        launch
            .personal_rules()
            .and_then(PersonalRules::recording)
            .map(|recording| recording.client()),
        Some(CncnetClient::V9_5_4)
    );
}

/// `count` frames, the last one as `change` leaves it.
fn frames_to(count: u32, change: fn(&mut RecordedFrame)) -> Vec<RecordedFrame> {
    let mut frames: Vec<_> = (0..count)
        .map(|frame| RecordedFrame {
            frame,
            ..RecordedFrame::default()
        })
        .collect();
    change(frames.last_mut().unwrap());
    frames
}

fn event(opcode: u8, house: i32, body: &[u8]) -> RecordedEvent {
    RecordedEvent::Order(CommandRecord::encode(opcode, house, 0, body).unwrap())
}

#[test]
fn a_match_that_cannot_be_reproduced_is_refused_by_name() {
    let refused = |change: fn(&mut Recording)| {
        let mut recording = recording();
        change(&mut recording);
        launch(&recording)
            .err()
            .map_or(String::new(), |error| error.to_string())
    };
    let cases: [(fn(&mut Recording), &str); 15] = [
        (|r| r.next_object_id += 1, "middle of a match"),
        (|r| r.rng.words[9] ^= 1, "middle of a match"),
        (|r| r.settings.game_mode = "Unholy Alliance".into(), "mode"),
        (|r| r.settings.players.truncate(1), "1 players"),
        // Three players could start with other object IDs.
        (
            |r| r.settings.players.push(player(2, false)),
            "3 players; only matches of two",
        ),
        (|r| r.settings.players[1].country = None, "country"),
        (|r| r.settings.players[1].recorder = false, "who made it"),
        (
            |r| r.frames = frames_to(13, |f| f.selection_triggers = vec![1]),
            "frame 12 selecting",
        ),
        (
            |r| r.frames = frames_to(3, |f| f.speed = Some(3)),
            "frame 2 the game speed",
        ),
        (|r| r.frames.clear(), "no frames"),
        // A few bytes could otherwise ask for hours of empty frames.
        (
            |r| r.frames = frames_to(3, |f| f.frame = 2_000_000),
            "no frame 2",
        ),
        (
            |r| {
                r.frames = frames_to(5, |f| {
                    f.dropped = vec![DroppedHouse {
                        house: 2,
                        flagged_frame: 4,
                    }]
                })
            },
            "frame 4 names a player",
        ),
        (
            |r| r.frames = frames_to(5, |f| f.events = vec![event(0x08, 2, &[])]),
            "frame 4 names a player",
        ),
        (
            |r| r.frames = frames_to(5, |f| f.events = vec![event(0x08, -1, &[])]),
            "frame 4 names a player",
        ),
        (
            |r| {
                r.frames = frames_to(5, |f| {
                    f.events = vec![RecordedEvent::ChatFingerprint { house: 9, draws: 1 }]
                })
            },
            "frame 4 names a player",
        ),
    ];
    let missed: Vec<_> = cases
        .into_iter()
        .enumerate()
        .map(|(case, (change, reason))| (case, reason, refused(change)))
        .filter(|(_, reason, error)| !error.contains(reason))
        .collect();
    assert_eq!(missed, []);
    let mut recording = recording();
    recording.frames = frames_to(5, |f| {
        f.events = vec![event(0x08, 1, &[])];
        f.dropped = vec![DroppedHouse {
            house: 1,
            flagged_frame: 4,
        }];
    });
    launch(&recording).unwrap();
}

const MAP: &str = "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
     [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n";

/// The client never ran the modules only VERA reads from a map.
#[test]
fn a_recorded_map_with_vera_modules_is_refused_by_name() {
    let played = |more: &str| {
        let mut recording = recording();
        recording.map = format!("{MAP}{more}").into();
        let nowhere = Path::new("no-such-folder");
        RecordedMatch::check(recording, vec![nowhere.to_owned()])
            .unwrap_err()
            .to_string()
    };
    let mut missed = Vec::new();
    for section in ["VeraWasm", "VeraWasmRulesPack", "VeraWasmUIPack"] {
        let error = played(&format!("[{section}]\n1=c2VjcmV0\n"));
        if !error.contains(&format!("[{section}]")) || error.contains("c2VjcmV0") {
            missed.push((section, error));
        }
    }
    assert_eq!(missed, []);
    // Any other map gets as far as the client's files.
    let plain = played("[Basic]\nName=Wasm\n");
    assert!(plain.contains("list of client files"), "{plain}");
}

/// One early frame's orders, as playback hands them to the match.
fn sent(
    events: Vec<RecordedEvent>,
    objects: &RecordedObjects,
    opening: &mut Opening,
    run: &mut RecordingRun,
) -> Result<usize> {
    sent_in(40, events, objects, opening, run)
}

fn sent_in(
    frame: u32,
    events: Vec<RecordedEvent>,
    objects: &RecordedObjects,
    opening: &mut Opening,
    run: &mut RecordingRun,
) -> Result<usize> {
    let record = RecordedFrame {
        frame,
        events,
        ..RecordedFrame::default()
    };
    orders(&record, objects, opening, run).map(|orders| orders.len())
}

#[test]
fn a_recorded_menu_or_save_is_no_order() {
    let events = [OPTIONS_OPCODE, SAVE_GAME_EVENT, 0x08].map(|opcode| event(opcode, 0, &[]));
    let mut run = RecordingRun::default();
    let sent = sent(
        events.into(),
        &RecordedObjects::default(),
        &mut Opening::default(),
        &mut run,
    );
    assert_eq!((sent.unwrap(), run.orders), (1, 1));
}

const MINE: i32 = 1_020_000;
const THEIRS: i32 = 1_020_001;
const NONE: i32 = 1_020_002;

fn two_objects() -> RecordedObjects {
    let mut objects = RecordedObjects::default();
    objects.add(MINE, 7, Some(0));
    objects.add(THEIRS, 8, Some(1));
    objects
}

fn deploy(house: i32, id: i32) -> RecordedEvent {
    let [a, b, c, d] = id.to_le_bytes();
    event(0x09, house, &[a, b, c, d, 0x34])
}

/// A start whose IDs are off by a few gives the first orders to other objects
/// that do exist, so they have to be the player's own.
#[test]
fn a_wrong_start_stops_playback() {
    let produce = || event(PRODUCE_OPCODE, 0, &[0; 12]);
    let play = |events| {
        sent(
            events,
            &two_objects(),
            &mut Opening::default(),
            &mut RecordingRun::default(),
        )
        .map_err(|error| error.to_string())
    };
    let mut missed = Vec::new();
    for (events, reason) in [
        (vec![deploy(0, NONE)], "does not have"),
        (vec![deploy(0, THEIRS)], "another player"),
        // Every order before the first production counts.
        (vec![deploy(0, MINE), deploy(0, THEIRS)], "another player"),
        (vec![deploy(0, MINE), deploy(0, NONE)], "does not have"),
        // So does each player's first, however late.
        (
            vec![deploy(0, MINE), produce(), deploy(1, MINE)],
            "player 1 orders an object of another player",
        ),
    ] {
        let error = play(events).err().unwrap_or_default();
        if !(error.contains("frame 40") && error.contains(reason)) {
            missed.push((reason, error));
        }
    }
    assert_eq!(missed, []);
    let own = vec![deploy(0, MINE), deploy(1, THEIRS), produce()];
    assert_eq!(play(own), Ok(3));
}

/// A match without bases may never see a production. Once the opening is over,
/// an order that misses its object says nothing about the start.
#[test]
fn a_late_miss_without_any_production_is_no_wrong_start() {
    let (objects, mut opening) = (two_objects(), Opening::default());
    let mut run = RecordingRun::default();
    let mut play = |frame, id| {
        sent_in(frame, vec![deploy(0, id)], &objects, &mut opening, &mut run)
            .map_err(|error| error.to_string())
    };
    assert_eq!(play(16, MINE), Ok(1));
    for id in [THEIRS, NONE] {
        let error = play(399, id).unwrap_err();
        assert!(error.contains("in frame 399 player 0"), "{error}");
    }
    assert_eq!(play(400, THEIRS), Ok(1));
    assert_eq!(play(9_000, NONE), Ok(0));
    // Nor does a player's first order, when it comes that late.
    let late = vec![deploy(1, MINE)];
    let late = sent_in(9_001, late, &objects, &mut opening, &mut run);
    assert_eq!(late.unwrap(), 1);
    assert_eq!((run.unknown_objects, run.foreign_objects), (1, 2));
    assert!(!run.orders_fit());
}

/// Later the two matches may differ. Such orders are counted, and only one
/// without its object is left out.
#[test]
fn later_orders_that_miss_their_object_are_counted() {
    let mut run = RecordingRun::default();
    let events = vec![
        deploy(0, MINE),
        deploy(1, THEIRS),
        event(PRODUCE_OPCODE, 0, &[0; 12]),
    ];
    let (objects, mut opening) = (two_objects(), Opening::default());
    let first = sent(events, &objects, &mut opening, &mut run).unwrap();
    assert_eq!(first, 3);
    assert!(run.orders_fit());
    let late = vec![deploy(0, NONE), deploy(0, THEIRS), deploy(0, THEIRS)];
    let mut one_missing = run.clone();
    let mut one_foreign = run.clone();
    for (event, run) in [
        (deploy(0, NONE), &mut one_missing),
        (deploy(0, THEIRS), &mut one_foreign),
    ] {
        sent(vec![event], &objects, &mut opening, run).unwrap();
        assert!(!run.orders_fit());
    }
    let sent = sent(late, &objects, &mut opening, &mut run).unwrap();
    assert_eq!(
        (
            sent,
            run.orders,
            run.object_orders,
            run.unknown_objects,
            run.foreign_objects
        ),
        (2, 6, 5, 1, 2)
    );
}

#[test]
fn a_run_says_whether_the_recording_was_whole() {
    for complete in [true, false] {
        let mut recording = recording();
        recording.complete = complete;
        let run = RecordingPlayback::new(Arc::new(recording)).run;
        assert_eq!(run.complete, complete);
        let json = serde_json::to_value(&run).unwrap();
        assert_eq!(json["complete"], complete);
    }
}

/// A match on open ground, from the rules a recording plays by.
fn small_match() -> HeadlessScenario {
    small_match_with("")
}

fn small_match_with(ini: &str) -> HeadlessScenario {
    let ini = crate::rules::ini_parser::IniFile::from_str(ini);
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
    rules.set_recording_for_test(Some(RecordingRules::new(CncnetClient::V9_5_4)));
    let mut simulation = crate::sim::world::Simulation::with_seed(77);
    simulation
        .session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Lan);
    simulation.install_network_timing(MAX_AHEAD);
    HeadlessScenario {
        runtime: crate::sim::runtime::SimRuntime {
            simulation,
            resources: std::sync::Arc::new(crate::sim::runtime::SimResources::new(rules)),
        },
        map: MapFile::from_bytes(MAP.as_bytes()).unwrap(),
        source: LoadedMapSource::LegacyFallback {
            label: MAP_FILE.into(),
        },
        phobos_setting: PhobosSetting::On,
    }
}

fn play_frame(playback: &mut RecordingPlayback, scenario: &mut HeadlessScenario) -> bool {
    playback
        .advance(&mut scenario.runtime, &mut FrameEffects::default())
        .unwrap()
        .is_some()
}

/// Playback holds each frame's own checksum against the recorded one.
#[test]
fn playing_a_frame_compares_its_checksum() {
    let mut original = small_match();
    let recorded: Vec<_> = (0..4)
        .map(|_| {
            let checksum = original.runtime.advance_frame_for_tooling(&[], SIM_TICK_MS);
            checksum.unwrap().unwrap() as u16
        })
        .collect();
    assert!(recorded.windows(2).all(|pair| pair[0] != pair[1]));
    let play = |change: fn(&mut Vec<RecordedFrame>)| {
        let mut recording = recording();
        recording.frames = frames_to(4, |_| ());
        for (frame, &checksum) in recording.frames.iter_mut().zip(&recorded) {
            frame.checksum = Some(checksum);
        }
        change(&mut recording.frames);
        let mut playback = RecordingPlayback::new(Arc::new(recording));
        let mut scenario = small_match();
        while play_frame(&mut playback, &mut scenario) {}
        let run = playback.run;
        assert_eq!((run.frames, run.orders_fit()), (4, true));
        (
            run.checksums,
            run.first_difference.map(|first| first.frame),
            run.checksums_agree(),
        )
    };
    assert_eq!(play(|_| ()), (4, None, true));
    fn other(frame: &mut RecordedFrame) {
        frame.checksum = frame.checksum.map(|sum| !sum);
    }
    assert_eq!(play(|frames| other(&mut frames[2])), (4, Some(2), false));
    assert_eq!(play(|frames| other(&mut frames[3])), (4, Some(3), false));
    // Nothing to compare is no agreement.
    assert_eq!(play(|frames| frames[1].checksum = None), (3, None, false));
    let none = play(|frames| frames.iter_mut().for_each(|frame| frame.checksum = None));
    assert_eq!(none, (0, None, false));
}

/// [`small_match`] on ground, without which no jump restores it.
fn grounded_match() -> HeadlessScenario {
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};

    let mut scenario = small_match();
    let sim = &mut scenario.runtime.simulation;
    let ground = test_grid(20, 20, test_flat_cell);
    sim.install_resolved_terrain_for_new_map(ground);
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(20, 20));
    sim.rebuild_zone_grid(&crate::sim::pathfinding::PathGrid::new(20, 20));
    scenario
}

/// The checksums of `count` frames of [`grounded_match`], as a recording has them.
fn recorded_small_match(count: u32) -> Recording {
    let mut original = grounded_match();
    let mut recording = recording();
    recording.frames = frames_to(count, |_| ());
    for frame in &mut recording.frames {
        let checksum = original.runtime.advance_frame_for_tooling(&[], SIM_TICK_MS);
        frame.checksum = Some(checksum.unwrap().unwrap() as u16);
    }
    recording
}

/// The window's playback cursor takes the same steps as the command line and
/// counts the same, and a jump takes the count back with the match.
#[test]
fn a_viewer_plays_and_jumps_to_the_same_result() {
    crate::test_fixture::on_game_stack(|| {
        use crate::sim::replay::ReplayPlayback;

        let mut recording = recorded_small_match(4_000);
        let changed = recording.frames[3_800].checksum.map(|sum| !sum);
        recording.frames[3_800].checksum = changed;
        recording.game_speed = 0;
        let recording = Arc::new(recording);

        let mut scenario = grounded_match();
        let sim = &mut scenario.runtime.simulation;
        let mut playback = RecordingPlayback::start(recording.clone(), sim);
        while play_frame(&mut playback, &mut scenario) {}
        let expected = playback.run().clone();
        assert_eq!((expected.frames, expected.checksums), (4_000, 4_000));
        assert_eq!(expected.first_difference.unwrap().frame, 3_800);

        let mut runtime = grounded_match().runtime;
        let mut viewer = ReplayPlayback::for_recording(&mut runtime, recording);
        viewer.enable_seeking(&mut runtime).unwrap();
        assert_eq!((viewer.position(), viewer.duration_frames()), (0, 4_000));
        assert_eq!(viewer.tick_hz(), 60);
        let to_end = |viewer: &mut ReplayPlayback, runtime: &mut SimRuntime| {
            while viewer.can_advance() {
                let output = viewer.advance(runtime, &mut FrameEffects::default());
                assert!(output.unwrap().is_some());
            }
            assert!(viewer.is_finished() && viewer.failure().is_none());
            let output = viewer.advance(runtime, &mut FrameEffects::default());
            assert!(output.unwrap().is_none());
            viewer.recording_run().cloned().unwrap()
        };
        assert_eq!(to_end(&mut viewer, &mut runtime), expected);
        // Before the difference, from the stored minute, and from the start.
        for target in [3_750, 100] {
            viewer.request_seek(target).unwrap();
            runtime = loop {
                if let Some(jumped) = viewer.pump_seek(&runtime, 64).unwrap() {
                    break jumped;
                }
            };
            let run = viewer.recording_run().unwrap();
            assert_eq!((viewer.position(), run.frames), (target, target as u32));
            assert_eq!(run.first_difference, None);
            assert_eq!(to_end(&mut viewer, &mut runtime), expected);
        }
        assert_eq!(viewer.cache_stats().unwrap().restores, 2);
    });
}

/// Two players with a tank each.
fn match_with_tanks() -> HeadlessScenario {
    use crate::sim::house_state::HouseState;

    let mut scenario = small_match_with(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n",
    );
    let runtime = &mut scenario.runtime;
    let (sim, rules) = (&mut runtime.simulation, &runtime.resources.rules);
    crate::sim::arena_fixture::flat_ground(sim, rules);
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    // Nobody has a building to lose.
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let id = sim.interner_mut_for_test().intern(name);
        let house = HouseState::new(id, index as i32, None, true, 0, 10);
        sim.houses_mut_for_test().register(house);
        let at = 5 + 8 * index as u16;
        sim.spawn_object("TANK", name, at, at, 0, rules).unwrap();
    }
    sim.resolve_type_handles(rules);
    scenario
}

/// Where the tanks are, and the IDs a recording has for them.
fn tanks(runtime: &SimRuntime) -> Vec<(i32, (u16, u16))> {
    let entities = runtime.simulation.entities().iter_with_hot();
    entities
        .map(|(_, tank, _)| {
            (
                tank.native_unique_id(),
                (tank.position.rx(), tank.position.ry()),
            )
        })
        .collect()
}

fn drive(house: i32, id: i32, x: i16, y: i16) -> RecordedEvent {
    use crate::sim::command::{MegaMissionOrder, MegaMissionRecord, MegaMissionTarget};

    let RecordedEvent::Order(mut order) = event(0x04, house, &[0; 40]) else {
        unreachable!()
    };
    MegaMissionRecord {
        house_id: house as i8,
        frame: 0,
        source_id: id,
        order: MegaMissionOrder::Move {
            target_x: x,
            target_y: y,
        },
        auxiliary: MegaMissionTarget::Null,
    }
    .write_into(&mut order)
    .unwrap();
    RecordedEvent::Order(order)
}

/// A jump takes the units, their orders and what is known of both back with it.
#[test]
fn a_jump_keeps_units_and_their_orders() {
    crate::test_fixture::on_game_stack(|| {
        use crate::sim::replay::ReplayPlayback;

        let start = tanks(&match_with_tanks().runtime);
        let [(mine, _), (theirs, _)] = start[..] else {
            panic!("two tanks: {start:?}")
        };
        let mut recording = recording();
        recording.frames = frames_to(4_000, |_| ());
        for (frame, order) in [
            (20, drive(0, mine, 12, 5)),
            (21, drive(1, theirs, 13, 6)),
            // Not this player's to order, and known only from the objects seen.
            (1_000, drive(0, theirs, 3, 3)),
            (3_850, drive(0, mine, 4, 12)),
            (3_860, drive(1, theirs, 15, 15)),
        ] {
            recording.frames[frame].events = vec![order];
        }
        let play = |recording: &Recording| {
            let mut scenario = match_with_tanks();
            let sim = &mut scenario.runtime.simulation;
            let mut playback = RecordingPlayback::start(Arc::new(recording.clone()), sim);
            let mut at_3_750 = Vec::new();
            let mut sums = Vec::new();
            while let Some(output) = playback
                .advance(&mut scenario.runtime, &mut FrameEffects::default())
                .unwrap()
            {
                sums.push(output.multiplayer_checksum.unwrap().checksum.unwrap().value as u16);
                if sums.len() == 3_750 {
                    at_3_750 = tanks(&scenario.runtime);
                }
            }
            let run = playback.run().clone();
            (run, sums, at_3_750, tanks(&scenario.runtime))
        };
        let (_, sums, ..) = play(&recording);
        for (frame, sum) in recording.frames.iter_mut().zip(sums) {
            frame.checksum = Some(sum);
        }
        let (expected, _, at_3_750, at_end) = play(&recording);
        assert!(expected.checksums_agree());
        assert_eq!((expected.object_orders, expected.foreign_objects), (5, 1));
        assert!(at_3_750 != start && at_end != at_3_750, "{at_end:?}");

        let mut runtime = match_with_tanks().runtime;
        let mut viewer = ReplayPlayback::for_recording(&mut runtime, Arc::new(recording));
        viewer.enable_seeking(&mut runtime).unwrap();
        let to_end = |viewer: &mut ReplayPlayback, runtime: &mut SimRuntime| {
            while viewer.can_advance() {
                viewer
                    .advance(runtime, &mut FrameEffects::default())
                    .unwrap();
            }
            assert_eq!(viewer.recording_run(), Some(&expected));
            assert_eq!(tanks(runtime), at_end);
        };
        to_end(&mut viewer, &mut runtime);
        viewer.request_seek(3_750).unwrap();
        runtime = loop {
            if let Some(jumped) = viewer.pump_seek(&runtime, 64).unwrap() {
                break jumped;
            }
        };
        assert_eq!(viewer.position(), 3_750);
        assert_eq!(viewer.recording_run().unwrap().object_orders, 3);
        assert_eq!(tanks(&runtime), at_3_750);
        to_end(&mut viewer, &mut runtime);
    });
}

/// What a stored minute keeps of a recording counts towards the limit too.
#[test]
fn a_stored_minute_counts_the_objects_seen() {
    crate::test_fixture::on_game_stack(|| {
        use crate::sim::replay::{REPLAY_VERSION, ReplayHeader, ReplayPlayback};

        let mut runtime = grounded_match().runtime;
        let mut stored = |objects: i32| {
            let mut playback = RecordingPlayback::new(Arc::new(recording()));
            for id in 1..=objects {
                playback.objects.add(id, id as u64, None);
            }
            let bytes = playback.storage();
            let header = ReplayHeader {
                pixel_conversion_bounds: Default::default(),
                version: REPLAY_VERSION,
                tick_hz: 60,
                seed: 77,
                map_name: MAP_FILE.into(),
                rules_hash: 0,
            };
            let mut viewer = ReplayPlayback::with_recording(header, playback, SIM_TICK_MS);
            viewer.enable_seeking(&mut runtime).unwrap();
            (bytes, viewer.cache_stats().unwrap().storage)
        };
        let (none, without) = stored(0);
        let (bytes, with) = stored(5_000);
        assert_eq!(none, 0);
        assert!(bytes > 5_000 * 16, "{bytes}");
        assert_eq!(with - without, bytes);
    });
}

/// The checksum depends on an order that no saved world has.
#[test]
fn a_jump_keeps_the_originals_order() {
    crate::test_fixture::on_game_stack(|| {
        let mut runtime = grounded_match().runtime;
        let order = |runtime: &SimRuntime| format!("{:?}", runtime.simulation.original_order());
        let before = order(&runtime);
        runtime.advance_frame_for_tooling(&[], SIM_TICK_MS).unwrap();
        let kept = order(&runtime);
        assert_ne!(kept, before);
        let point = runtime.simulation.replay_point().unwrap();
        let jumped = grounded_match().runtime.restore_replay_point(&point);
        assert_eq!(order(&jumped.unwrap()), kept);
    });
}

/// A copied cursor still knows the objects seen before it was copied.
#[test]
fn a_copy_of_the_playback_keeps_what_it_has_seen() {
    let mut playback = RecordingPlayback::new(Arc::new(recording()));
    playback.objects = two_objects();
    playback.opening.covers(3, 1);
    let copy = playback.clone();
    let RecordedEvent::Order(mut order) = deploy(0, MINE) else {
        unreachable!()
    };
    assert_eq!(copy.objects.resolve(&mut order), Named::Own);
    assert_eq!(copy.opening.seen, [1]);
}

/// Where the client's archives are looked for when nobody names a folder.
#[test]
fn the_client_archives_may_lie_beside_the_recording() {
    let root = std::env::temp_dir().join(format!("vera-recording-folders-{}", std::process::id()));
    let [game, client] = ["game", "client"].map(|name| root.join(name));
    let beside = client.join("Replays");
    for folder in [&game, &beside] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let file = beside.join("match.yrrp");
    std::fs::write(&file, b"none").unwrap();
    let own = |folder: &Path| folder.canonicalize().unwrap();
    let found = |client_dir| client_folders(&file, &game, client_dir).unwrap();
    assert_eq!(found(None), [game.clone(), own(&beside), own(&client)]);
    #[cfg(unix)]
    {
        let links = root.join("links");
        std::fs::create_dir_all(&links).unwrap();
        let link = links.join("another name.yrrp");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(
            client_folders(&link, &game, None).unwrap(),
            [
                game.clone(),
                own(&links),
                own(&root),
                own(&beside),
                own(&client)
            ]
        );
    }
    let named = Path::new("named");
    assert_eq!(found(Some(named)), [game.clone(), named.to_owned()]);
    let unreadable = RecordedMatch::open(&file, &game, None).unwrap_err();
    assert!(
        unreadable
            .downcast_ref::<crate::sim::replay::yrrp::RecordingError>()
            .is_some(),
        "{unreadable}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn only_the_first_different_checksum_is_reported() {
    let mut run = RecordingRun::default();
    // A recording keeps the low half.
    run.compare(0, 0x1234, 0xabcd_1234);
    assert_eq!((run.checksums, run.first_difference), (1, None));
    run.compare(1, 0x1234, 0x1235);
    run.compare(2, 7, 8);
    run.compare(3, 9, 9);
    let first = ChecksumDifference {
        frame: 1,
        recorded: 0x1234,
        played: 0x1235,
    };
    assert_eq!((run.checksums, run.first_difference), (4, Some(first)));
}
