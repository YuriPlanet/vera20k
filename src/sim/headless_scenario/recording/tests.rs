use super::*;
use crate::rules::cncnet_client::CncnetClient;
use crate::sim::replay::yrrp::{DroppedHouse, RecordedRng, RecordedSettings};

fn player(index: u8, recorder: bool) -> RecordedPlayer {
    RecordedPlayer {
        name: format!("P{index}"),
        country: Some(index * 2),
        color: index + 1,
        start: None,
        recorder,
    }
}

fn recording() -> Recording {
    let rng = SimRng::new(77).logical_state();
    Recording {
        client: CncnetClient::V9_5_4,
        seed: 77,
        rng: RecordedRng {
            indices: [rng.index_a as u32, rng.index_b as u32],
            words: rng.words.to_vec(),
        },
        next_object_id: 1_000_000,
        game_speed: 1,
        started_unix: 0,
        settings: RecordedSettings {
            players: vec![player(0, false), player(3, true)],
            game_mode: "Battle".into(),
            map_name: "Map".into(),
            client_version: "YR 9.5.4".into(),
            ra2_mode: false,
            tournament: 0,
            credits: 7500,
            unit_count: 3,
            tech_level: 9,
            short_game: true,
            bases: true,
            super_weapons: false,
            crates: true,
            mcv_redeploy: false,
            multi_engineer: true,
            build_off_ally: true,
            bridges_destroyable: false,
            allies_allowed: false,
            harvester_truce: true,
            fog_of_war: false,
        },
        client_files: vec![],
        map: vec![],
        frames: vec![RecordedFrame::default()],
        complete: true,
    }
}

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
        play_recording(&super::super::NoPlugins, nowhere, None, &recording)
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
    assert!(plain.contains("cncnet.mix"), "{plain}");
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
        let run = RecordingPlayback::new(&recording).run;
        assert_eq!(run.complete, complete);
        let json = serde_json::to_value(&run).unwrap();
        assert_eq!(json["complete"], complete);
    }
}

/// A match on open ground, from the rules a recording plays by.
fn small_match() -> HeadlessScenario {
    let ini = crate::rules::ini_parser::IniFile::from_str("");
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
        let mut playback = RecordingPlayback::new(&recording);
        let mut scenario = small_match();
        while playback.advance(&mut scenario).unwrap() {}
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
