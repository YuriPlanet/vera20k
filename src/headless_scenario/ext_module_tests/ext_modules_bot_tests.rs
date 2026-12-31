//! Bot seats (RFC 0001 6j): two bot modules the launch seats on the two
//! computer houses of the retail Battle while the player watches, read from
//! a Bots folder and checked against the launch's digests.

use vera20k_wasm_ext::{DOMAIN_ALL, Status};

use super::tests::{
    ext_hash, install, mem_i32, mem_i64, memory_at, prop, saved_and_loaded, vars_section,
};
use super::{ACTION_ADD_MONEY, BotHelp, ModuleSource, PreparedExtModules, SimExtModulesExt, house_ref};
use crate::headless_scenario::HeadlessScenario;
use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
use crate::skirmish_launch::{AiDifficulty, BotSeat, BotSeatPolicy, LaunchCountry};

const MAP: &str = "XMP03T4.MAP";
const SEED: u32 = 0x1269;
/// The global rules reference (kind 4).
const GLOBAL: i64 = 4 << 48;
/// Houses whose `ControlDomains` the bot tries to write.
const HOUSES: usize = 6;

/// What a bot's `order` and house writes read as "not called".
const SKIPPED: i32 = 99;

/// Credits the bot gives its own house.
const BONUS: i64 = 500;
/// `AddScore` (RFC appendix action 1032): an action on a house that a bot
/// may not run, on its own house either.
const ADD_SCORE: i32 = 1032;

/// A bot. `on_scenario_start` reads `SeatHouse` (value at 0, status at 8),
/// writes `ControlDomains` = 15 on houses 0..[`HOUSES`] (statuses at
/// 16 + 4i), a variable (status at 48), `IgnorePrerequisites` on its own
/// house (status at 56) and `InstantProduction` = 1 on it (status at 92),
/// runs `AddScore` on its own house (status at 96), and sends an empty
/// order (the zeros at 4096) to each other house that exists (statuses at
/// 64 + 4i, [`SKIPPED`] for its own and for none; `Index` read into 200).
/// It gives houses 0..[`HOUSES`] [`BONUS`] credits with `AddMoney`
/// (statuses at 320 + 4i, its own house's `Money` before at 400 and after
/// at 408, the action's parameters at 128..200) and writes
/// `IgnorePrerequisites` (statuses at 352 + 4i) and `InstantProduction` = 1
/// (statuses at 416 + 4i) on each. A house reference with the same low
/// 32 bits as the seat must refuse both calls (statuses at 100 and 104).
/// `on_frame` counts its calls at 52 and traps on call `trap_at` (never
/// for -1).
fn bot(trap_at: i32) -> Vec<u8> {
    let (seat, control) = (prop("SeatHouse"), prop("ControlDomains"));
    let (index, controls) = (prop("Index"), prop("IgnorePrerequisites"));
    let (instant, money) = (prop("InstantProduction"), prop("Money"));
    let claims: String = (0..HOUSES)
        .map(|i| {
            let house = house_ref(i);
            format!(
                "(i32.store (i32.const {}) (call $set (i64.const {house}) (i32.const {control}) (i64.const 15)))
    (i32.store (i32.const {at}) (i32.const {SKIPPED}))
    (if (i32.eqz (call $get (i64.const {house}) (i32.const {index}) (i32.const 200)))
      (then (if (i64.ne (i64.load (i32.const 0)) (i64.const {house}))
        (then (i32.store (i32.const {at}) (call $order (i64.const {house}) (i32.const 4096) (i32.const 24)))))))\n",
                16 + 4 * i,
                at = 64 + 4 * i,
            )
        })
        .collect();
    let cheats: String = (0..HOUSES)
        .map(|i| {
            let house = house_ref(i);
            format!(
                "(i32.store (i32.const {}) (call $action (i32.const {ACTION_ADD_MONEY}) (i64.const {house}) (i32.const 128) (i32.const 72) (i32.const 256)))
    (i32.store (i32.const {}) (call $set (i64.const {house}) (i32.const {controls}) (i64.const 1)))
    (i32.store (i32.const {}) (call $set (i64.const {house}) (i32.const {instant}) (i64.const 1)))\n",
                320 + 4 * i,
                352 + 4 * i,
                416 + 4 * i,
            )
        })
        .collect();
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
  (import "vera:sim@1.0" "set" (func $set (param i64 i32 i64) (result i32)))
  (import "vera:sim@1.0" "var_set" (func $var_set (param i64 i32 i64) (result i32)))
  (import "vera:sim@1.0" "order" (func $order (param i64 i32 i32) (result i32)))
  (import "vera:sim@1.0" "action" (func $action (param i32 i64 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_scenario_start") (local $other_house i64)
    (i32.store (i32.const 8) (call $get (i64.const {GLOBAL}) (i32.const {seat}) (i32.const 0)))
    {claims}
    (i32.store (i32.const 48) (call $var_set (i64.const 0) (i32.const 0) (i64.const 1)))
    (i32.store (i32.const 56) (call $set (i64.load (i32.const 0)) (i32.const {controls}) (i64.const 1)))
    (i32.store (i32.const 92) (call $set (i64.load (i32.const 0)) (i32.const {instant}) (i64.const 1)))
    (drop (call $get (i64.load (i32.const 0)) (i32.const {money}) (i32.const 400)))
    (i64.store (i32.const 144) (i64.const {BONUS}))
    (i32.store (i32.const 96) (call $action (i32.const {ADD_SCORE}) (i64.load (i32.const 0)) (i32.const 128) (i32.const 72) (i32.const 256)))
    {cheats}
    (local.set $other_house (i64.add (i64.load (i32.const 0)) (i64.const 4294967296)))
    (i32.store (i32.const 100) (call $set (local.get $other_house) (i32.const {instant}) (i64.const 0)))
    (i32.store (i32.const 104) (call $action (i32.const {ACTION_ADD_MONEY}) (local.get $other_house) (i32.const 128) (i32.const 72) (i32.const 256)))
    (drop (call $get (i64.load (i32.const 0)) (i32.const {money}) (i32.const 408))))
  (func (export "on_frame")
    (i32.store (i32.const 52) (i32.add (i32.load (i32.const 52)) (i32.const 1)))
    (if (i32.eq (i32.load (i32.const 52)) (i32.const {trap_at})) (then unreachable))))"#
    ))
    .expect("test bot parses")
}

/// The Battle against two computers the player watches, "alpha" playing
/// the first and "beta" (which traps on its third frame) the second; `None`
/// without the retail files.
fn bot_battle() -> Option<HeadlessScenario> {
    battle_of_bots(&[
        ("alpha.wasm", bot(-1), AiDifficulty::Easy),
        ("beta.wasm", bot(3), AiDifficulty::Easy),
    ])
}

/// Holds the process's Bots folder for one launch at a time.
static BOTS_FOLDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The Battle the player watches, each `(file, bytes, difficulty)` a bot on
/// the next computer seat, read from a Bots folder of their own; `None`
/// without the retail files.
fn battle_of_bots(bots: &[(&str, Vec<u8>, AiDifficulty)]) -> Option<HeadlessScenario> {
    const COUNTRIES: [LaunchCountry; 3] = [
        LaunchCountry::Russia,
        LaunchCountry::Cuba,
        LaunchCountry::Libya,
    ];
    battle_of_bots_and_computers(bots, &[], &COUNTRIES, |launch| launch)
}

/// [`battle_of_bots`], then a native computer of each `computers` difficulty
/// on the seats after the bots'; seat `n` plays `countries[n]`. `launch`
/// edits the resolved launch.
fn battle_of_bots_and_computers(
    bots: &[(&str, Vec<u8>, AiDifficulty)],
    computers: &[AiDifficulty],
    countries: &[LaunchCountry],
    launch: impl FnOnce(MatchLaunchDescriptor) -> MatchLaunchDescriptor,
) -> Option<HeadlessScenario> {
    let edit = launch;
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    let _folder = BOTS_FOLDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = std::env::temp_dir().join(format!("vera20k-bots-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("bots folder");
    let mut seats = Vec::new();
    for (row, (file, bytes, _)) in bots.iter().enumerate() {
        std::fs::write(dir.join(file), bytes).expect("bot file");
        seats.push(BotSeat {
            raw_slot_index: row as u8 + 1,
            file: (*file).to_owned(),
            sha256: crate::util::sha256::sha256_hex(bytes),
            policy: Default::default(),
        });
    }
    crate::bot_files::set_bots_dir(Some(dir.clone()));
    let opponents: Vec<_> = bots
        .iter()
        .map(|(_, _, difficulty)| *difficulty)
        .chain(computers.iter().copied())
        .zip(countries.iter().copied())
        .map(|(difficulty, country)| (country, difficulty))
        .collect();
    let mut launch = crate::headless_scenario::battle_session(MAP, &opponents);
    launch.humans[0].set_observer(true);
    launch.humans[0].slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
    launch.set_bot_seats(seats).expect("bot seats");
    let launch = edit(MatchLaunchDescriptor::from_resolved(launch).expect("the launch resolves"));
    let scene = crate::headless_scenario::load_with_launch(&retail, MAP, SEED, launch)
        .expect("the bot battle loads");
    crate::bot_files::set_bots_dir(None);
    let _ = std::fs::remove_dir_all(dir);
    Some(scene)
}

#[test]
#[ignore = "requires RA2_DIR"]
fn checkpoint_rebinds_only_the_declared_local_bot() {
    crate::test_fixture::on_game_stack(check_local_checkpoint);
}

fn check_local_checkpoint() {
    use crate::headless_scenario as headless;
    use crate::sim::replay::{ReplayLaunchInput, ReplayLog, SkirmishCheckpoint};
    use crate::util::{base64, sha256};
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let _folder = BOTS_FOLDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let code = bot(-1);
    let dir = std::env::temp_dir().join(format!("vera20k-checkpoint-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("alpha.wasm"), &code).unwrap();
    crate::bot_files::set_bots_dir(Some(dir.clone()));
    let mut launch = headless::battle_session(MAP, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
    launch
        .set_bot_seats(vec![BotSeat {
            raw_slot_index: 1,
            file: "alpha.wasm".to_owned(),
            sha256: sha256::sha256_hex(&code),
            policy: Default::default(),
        }])
        .unwrap();
    let mut scene = headless::load_session(&retail, MAP, SEED, launch.clone()).unwrap();
    let origin =
        headless::record_authored_match(&mut scene, ReplayLaunchInput::Slots(&launch), 4).unwrap();
    let log = origin.checkpoint(&mut scene.runtime.simulation).unwrap();
    let path = dir.join("checkpoint.json");
    log.write_json(&mut std::fs::File::create(&path).unwrap())
        .unwrap();
    assert_eq!(ReplayLog::inspect(&path).unwrap().0, MAP);
    let log = ReplayLog::load(&path).unwrap();
    let startup = log.standalone_startup().unwrap();
    let fresh = headless::load_replay_start(&retail, MAP, startup).unwrap();
    let mut json = serde_json::to_value(&log).unwrap();
    let payload = &mut json["startup"]["checkpoint"];
    let mut bytes = base64::base64_decode(payload["data"].as_str().unwrap()).unwrap();
    assert!(!bytes.windows(code.len()).any(|part| part == code));
    let digest = sha256::sha256_bytes(&code);
    let index = bytes
        .windows(digest.len())
        .position(|part| part == digest)
        .unwrap();
    let no_bot = headless::battle_session(MAP, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
    let plain = headless::load_session(&retail, MAP, SEED, no_bot).unwrap();
    let error = plain
        .runtime
        .restore_skirmish_checkpoint(&bytes, 4, scene.sim().state_hash())
        .err()
        .unwrap();
    assert!(
        error.to_string().contains("checkpoint module seats"),
        "{error}"
    );
    bytes[index] ^= 1;
    payload["data"] = base64::base64_encode(&bytes).into();
    payload["sha256"] = sha256::sha256_hex(&bytes).into();
    let changed = serde_json::from_value(json).unwrap();
    let error = headless::verify_replay(&retail, &changed, None).unwrap_err();
    assert!(
        error.to_string().contains("checkpoint module identity"),
        "{error}"
    );
    let bound = SkirmishCheckpoint::bind(
        fresh.runtime,
        log,
        &fresh.source,
        fresh.map.ini.content_hash(),
    )
    .unwrap();
    let (mut first, replay) = headless::record_checkpoint(&bound, 8).unwrap();
    let (mut second, _) = headless::record_checkpoint(&bound, 8).unwrap();
    assert_eq!(
        first.simulation.state_hash(),
        second.simulation.state_hash()
    );
    assert!(
        first.simulation.skirmish_checkpoint().unwrap()
            == second.simulation.skirmish_checkpoint().unwrap()
    );
    assert_eq!(
        headless::verify_replay(&retail, &replay, None)
            .unwrap()
            .final_tick,
        12
    );
    std::fs::write(dir.join("alpha.wasm"), bot(5)).unwrap();
    assert!(headless::verify_replay(&retail, &replay, None).is_err());
    crate::bot_files::set_bots_dir(None);
    assert!(headless::verify_replay(&retail, &replay, None).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires RA2_DIR"]
fn checkpoint_preserves_released_domains_without_changing_bot_seats() {
    crate::test_fixture::on_game_stack(|| {
        let mut live = bot_battle().expect("retail map");
        let mut fresh = bot_battle().expect("same local roster");
        for scene in [&mut live, &mut fresh] {
            scene.runtime.simulation.prepare_authored_replay_world();
        }
        // The second bot stops on its third call. The first gives up all
        // but one domain while continuing to play the same house.
        for _ in 0..4 {
            live.tick();
        }
        let first = house_index(&live, "Computer1");
        let second = house_index(&live, "Computer2");
        let owner = live.sim().houses().order()[first];
        assert_eq!(
            live.runtime.simulation.write_module_claim(
                owner,
                first as u32,
                ModuleSource::Bot(1),
                1,
                &live.runtime.resources.rules,
            ),
            Status::Ok
        );
        let tick = live.sim().session().tick();
        let hash = live.sim().state_hash();
        let bytes = live.runtime.simulation.skirmish_checkpoint().unwrap();
        let claims = live.sim().ext_modules().claims();
        assert_eq!(claims.mask(first), 1);
        assert_eq!(claims.mask(second), 0);
        assert_eq!(claims.bot_house(2), Some(second));
        let restored = fresh
            .runtime
            .restore_skirmish_checkpoint(&bytes, tick, hash)
            .unwrap();
        assert_eq!(restored.simulation.ext_modules().claims(), claims);

        // The same two local modules assigned to different houses cannot
        // authorize the recorded bindings.
        let roster = fresh
            .runtime
            .simulation
            .ext_modules_mut()
            .claims_mut_for_test();
        *roster = Default::default();
        assert!(roster.seat_bot_for_test(first as u32, 2));
        assert!(roster.seat_bot_for_test(second as u32, 1));
        let error = fresh
            .runtime
            .restore_skirmish_checkpoint(&bytes, tick, hash)
            .err()
            .unwrap();
        assert!(
            error.to_string().contains("checkpoint module seats"),
            "{error}"
        );

        fresh.runtime = restored;
        fresh.tick();
        live.tick();
        assert_eq!(fresh.sim().state_hash(), live.sim().state_hash());
    });
}

/// A bot, a bot that traps in frame 40, and a native computer.
fn controllers_launch(
    dir: &std::path::Path,
    traps: [i32; 2],
) -> (crate::skirmish_launch::SkirmishLaunchSession, [Vec<u8>; 2]) {
    let mut launch = crate::headless_scenario::battle_session(
        MAP,
        &[
            (LaunchCountry::Russia, AiDifficulty::Easy),
            (LaunchCountry::Cuba, AiDifficulty::Easy),
            (LaunchCountry::Libya, AiDifficulty::Hard),
        ],
    );
    let codes = traps.map(bot);
    let seats = ["alpha.wasm", "beta.wasm"].iter().zip(&codes).zip(1..);
    let seats = seats.map(|((file, code), raw_slot_index)| {
        std::fs::write(dir.join(file), code).unwrap();
        BotSeat {
            raw_slot_index,
            file: (*file).to_owned(),
            sha256: crate::util::sha256::sha256_hex(code),
            policy: Default::default(),
        }
    });
    launch.set_bot_seats(seats.collect()).unwrap();
    (launch, codes)
}

/// An ordinary recording: a hash every 300 frames, and a pause and a cheat at
/// the first minute, whose bots are needed once more, to convert it.
#[test]
#[ignore = "requires RA2_DIR"]
fn an_ordinary_recording_converts_and_then_plays_without_its_controllers() {
    crate::test_fixture::on_game_stack(check_conversion);
}

fn check_conversion() {
    use crate::headless_scenario as headless;
    use crate::sim::replay::{ReplayLaunchInput, ReplayLog, ReplayPlayback};
    use crate::sim::scenario_services::ScenarioServiceInput;
    use crate::sim::world::FrameEffects;
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let _folder = BOTS_FOLDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    crate::bot_files::set_bots_dir(Some(dir.path().to_owned()));
    let (launch, _) = controllers_launch(dir.path(), [-1, 40]);
    let mut scene = headless::load_session(&retail, MAP, SEED, launch.clone()).unwrap();
    let mut log =
        headless::record_authored_match(&mut scene, ReplayLaunchInput::Slots(&launch), 900)
            .unwrap();
    for service in [ScenarioServiceInput::Pause, ScenarioServiceInput::Resume] {
        log.apply_scenario_service(&mut scene.runtime.simulation, service);
    }
    // Unlike the pause, this leaves a different world after the frame.
    let resources = scene.runtime.resources.clone();
    let cheat = crate::sim::skirmish_cheats::SkirmishCheat::Money(5000);
    log.apply_skirmish_cheat(&mut scene.runtime.simulation, &resources.rules, cheat)
        .unwrap();
    let mut log = headless::record_frames(&mut scene.runtime, log, 60, &[]).unwrap();
    for entry in &mut log.ticks {
        entry.state_hash = entry.state_hash.filter(|_| entry.tick.is_multiple_of(300));
    }
    assert!(!log.carries_actions());
    let source = dir.path().join("replay_tick960_1.json");
    log.write_json(&mut std::fs::File::create(&source).unwrap())
        .unwrap();
    let original = std::fs::read(&source).unwrap();

    // A recording this engine does not reproduce names its frame and leaves
    // no file.
    let packed = dir.path().join("match.vrep");
    let mut other = log.clone();
    other.ticks[599].state_hash = Some(1);
    let error = headless::pack_replay(&retail, other, None, &packed).unwrap_err();
    assert!(format!("{error:#}").contains("tick 600"), "{error:#}");
    assert!(!packed.exists());

    // The game writes a match that needs its bots as one file with its map
    // too. That file converts as the bare log does.
    let assets = crate::assets::asset_manager::AssetManager::new(
        &retail,
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let map = crate::map::source::map_bytes(&scene.source, &assets).unwrap();
    let ordinary = dir.path().join("ordinary.vrep");
    log.write_match(&map, None, &ordinary).unwrap();
    let ordinary = ReplayLog::load(&ordinary).unwrap();
    assert!(!ordinary.carries_actions() && ordinary.embedded_map().is_some());
    headless::pack_replay(&retail, ordinary, None, &packed).unwrap();
    assert_eq!(std::fs::read(&source).unwrap(), original);

    // Neither bot is there any more.
    crate::bot_files::set_bots_dir(None);
    assert!(headless::verify_replay(&retail, &log, None).is_err());
    let replay = ReplayLog::load(&packed).unwrap();
    assert!(replay.carries_actions());
    assert!(replay.ticks.iter().any(|tick| !tick.computer_inputs.is_empty()));
    assert!(replay.ticks.iter().any(|tick| !tick.bot_inputs.is_empty()));
    let map = replay.embedded_map().unwrap().to_owned();
    let end = headless::verify_replay(&retail, &replay, Some(&map)).unwrap();
    assert_eq!(end.final_tick, 960);

    // The packed minute stands after the pause and leads to the same end.
    let startup = replay.standalone_startup().unwrap();
    let mut fresh = headless::load_replay_start(&retail, &map, startup).unwrap();
    crate::sim::replay::prepare_authored_replay_world(&mut fresh.runtime.simulation);
    let mut player = ReplayPlayback::prepare(
        &mut fresh.runtime,
        std::sync::Arc::new(replay),
        &fresh.source,
        fresh.map.ini.content_hash(),
    )
    .unwrap();
    player.enable_seeking(&mut fresh.runtime).unwrap();
    player.request_seek(930).unwrap();
    let mut runtime = player.pump_seek(&fresh.runtime, 960).unwrap().unwrap();
    let stats = player.cache_stats().unwrap();
    assert_eq!((stats.disk_restores, stats.steps, stats.rejected), (1, 30, 0));
    while player.can_advance() {
        player
            .advance(&mut runtime, &mut FrameEffects::empty())
            .unwrap();
    }
    assert_eq!(player.verification(&runtime).unwrap(), end);

    let written = std::fs::read(&packed).unwrap();
    crate::bot_files::set_bots_dir(Some(dir.path().to_owned()));
    let again = ReplayLog::load(&source).unwrap();
    assert!(headless::pack_replay(&retail, again, None, &packed).is_err());
    assert_eq!(std::fs::read(&packed).unwrap(), written);
    crate::bot_files::set_bots_dir(None);
}

/// A match that goes on from a save writes its replay as a new match does:
/// one file, which plays without the bots and can jump. One bot stops before
/// the save, the other after it.
#[test]
#[ignore = "requires RA2_DIR"]
fn a_loaded_match_writes_a_replay_like_a_new_one() {
    crate::test_fixture::on_game_stack(check_loaded_match);
}
/// The voice line after a victory, which never ends.
struct AlwaysSpeaking;

impl crate::sim::world::OutcomeWaitBoundary for AlwaysSpeaking {
    fn wait_complete(
        &mut self,
        _owner: crate::sim::intern::InternedId,
        _kind: crate::sim::house_state::HouseOutcomeKind,
    ) -> bool {
        false
    }
}

fn check_loaded_match() {
    use crate::headless_scenario as headless;
    use crate::sim::replay::{
        LiveMinutes, ReplayLaunchInput, ReplayLog, ReplayPlayback, ReplayStartup,
    };
    use crate::sim::world::FrameEffects;
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let _folder = BOTS_FOLDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    crate::bot_files::set_bots_dir(Some(dir.path().to_owned()));
    let (launch, codes) = controllers_launch(dir.path(), [40, 150]);
    let mut scene = headless::load_session(&retail, MAP, SEED, launch.clone()).unwrap();
    scene.runtime.simulation.begin_action_recording().unwrap();
    let before =
        headless::record_authored_match(&mut scene, ReplayLaunchInput::Slots(&launch), 100)
            .unwrap();
    let start = before.startup.as_ref().unwrap().for_save().unwrap();

    // A load changes the rules the match runs on, as the player's does.
    let mut probe = saved_and_loaded(&scene);
    probe.runtime.simulation.publish_scenario_started();
    crate::sim::replay::prepare_authored_replay_world(&mut probe.runtime.simulation);
    let once = ReplayStartup::resume(&start, &mut probe.runtime.simulation, true).unwrap();
    let resources = headless::load_replay_start(&retail, MAP, &once)
        .unwrap()
        .runtime
        .resources;
    let mut header = before.header.clone();
    header.rules_hash = resources.rules.simulation_config_hash();
    header.seed = 4321;
    assert_ne!(header.rules_hash, before.header.rules_hash);

    // The same save goes on twice, once without a recording.
    let resumed = || {
        let mut loaded = saved_and_loaded(&scene);
        loaded.runtime.resources = resources.clone();
        let sim = &mut loaded.runtime.simulation;
        // Loading from the menu draws new random streams.
        sim.initialize_random_number_system(4321);
        sim.publish_scenario_started();
        crate::sim::replay::prepare_authored_replay_world(sim);
        sim.hash_state_every(std::num::NonZeroU64::MIN);
        loaded
    };
    let (mut loaded, mut plain) = (resumed(), resumed());
    let mut log = ReplayLog::new(header.clone());
    let startup = ReplayStartup::resume(&start, &mut loaded.runtime.simulation, true).unwrap();
    log.startup = Some(Box::new(startup));
    let assets = crate::assets::asset_manager::AssetManager::new(
        &retail,
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let map = crate::map::source::map_bytes(&scene.source, &assets).unwrap();
    log.check_packs(&map).expect("known before the first frame");
    let mut minutes = LiveMinutes::start().unwrap();
    let log =
        headless::record_match(&mut loaded.runtime, log, 1000, &[], |log, sim, checksums| {
            minutes.before_frame(log, sim, checksums)
        })
        .unwrap();
    let unrecorded = ReplayLog::new(header);
    headless::record_frames(&mut plain.runtime, unrecorded, 1000, &[]).unwrap();
    assert_eq!(
        loaded.sim().state_hash(),
        plain.sim().state_hash(),
        "recording changed the match"
    );
    assert!(log.ticks.iter().any(|tick| !tick.computer_inputs.is_empty()));
    assert!(log.ticks.iter().any(|tick| !tick.bot_inputs.is_empty()));

    let packed = dir.path().join("match.vrep");
    // A recording without an end is no replay.
    let mut cut = log.clone();
    cut.record_tick(1101, Vec::new(), None);
    assert!(cut.write_match(&map, None, &packed).is_err());
    assert!(!packed.exists());
    // Closing the game while the victory is announced leaves that frame out.
    let mut left = log.clone();
    let sim = &mut loaded.runtime.simulation;
    let frame = sim.session().binary_frame() as i32;
    let player = *sim
        .houses()
        .order()
        .iter()
        .find(|owner| sim.houses()[*owner].is_human())
        .unwrap();
    let house = sim.houses_mut_for_test().get_mut(&player).unwrap();
    assert!(house.accept_win_result(frame, 0, false));
    let output = loaded
        .runtime
        .advance_frame(
            &[],
            1000 / log.header.tick_hz,
            crate::sim::world::TickLane::Ordinary,
            &mut FrameEffects::empty().with_outcome_wait(&mut AlwaysSpeaking),
        )
        .unwrap();
    assert!(output.outcome_waiting);
    left.finish(loaded.sim());
    let waiting = dir.path().join("waiting.vrep");
    left.write_match(&map, None, &waiting).unwrap();
    log.write_match(&map, Some(minutes), &packed).unwrap();
    println!("replay of 1000 frames: {} bytes", std::fs::metadata(&packed).unwrap().len());

    // Neither bot plays as it did any more.
    for (file, code) in ["alpha.wasm", "beta.wasm"].iter().zip(&codes) {
        let changed = [code.as_slice(), &[0, 1, 0]].concat();
        std::fs::write(dir.path().join(file), changed).unwrap();
    }
    let replay = ReplayLog::load(&packed).unwrap();
    let map = replay.embedded_map().unwrap().to_owned();
    let end = headless::verify_replay(&retail, &replay, Some(&map)).unwrap();
    assert_eq!((end.final_tick, end.checked_hashes), (1100, 1000));
    let left = ReplayLog::load(&waiting).unwrap();
    assert_eq!(headless::verify_replay(&retail, &left, Some(&map)).unwrap(), end);

    // The minute taken during the match leads to the same end.
    let startup = replay.standalone_startup().unwrap();
    let mut fresh = headless::load_replay_start(&retail, &map, startup).unwrap();
    crate::sim::replay::prepare_authored_replay_world(&mut fresh.runtime.simulation);
    let mut player = ReplayPlayback::prepare(
        &mut fresh.runtime,
        std::sync::Arc::new(replay),
        &fresh.source,
        fresh.map.ini.content_hash(),
    )
    .unwrap();
    player.enable_seeking(&mut fresh.runtime).unwrap();
    player.request_seek(930).unwrap();
    let mut runtime = player.pump_seek(&fresh.runtime, 960).unwrap().unwrap();
    let stats = player.cache_stats().unwrap();
    assert_eq!((stats.disk_restores, stats.steps, stats.rejected), (1, 30, 0));
    while player.can_advance() {
        player
            .advance(&mut runtime, &mut FrameEffects::empty())
            .unwrap();
    }
    assert_eq!(player.verification(&runtime).unwrap(), end);
    crate::bot_files::set_bots_dir(None);
}

/// A match that records from its first frame needs no conversion, also when a
/// bot stops halfway and the native AI plays on for it.
#[test]
#[ignore = "requires RA2_DIR"]
fn a_recorded_match_plays_after_its_bots_changed() {
    crate::test_fixture::on_game_stack(|| {
        use crate::headless_scenario as headless;
        use crate::sim::ext_state::recorded::BotOperation;
        use crate::sim::replay::ReplayLaunchInput;
        let (retail, _) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
        let _folder = BOTS_FOLDER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        crate::bot_files::set_bots_dir(Some(dir.path().to_owned()));
        let (launch, codes) = controllers_launch(dir.path(), [-1, 40]);
        let mut scene = headless::load_session(&retail, MAP, SEED, launch.clone()).unwrap();
        let mut plain = headless::load_session(&retail, MAP, SEED, launch.clone()).unwrap();
        scene
            .runtime
            .simulation
            .begin_action_recording()
            .unwrap();
        let input = ReplayLaunchInput::Slots(&launch);
        let log = headless::record_authored_match(&mut scene, input, 200).unwrap();
        headless::record_authored_match(&mut plain, input, 200).unwrap();
        assert_eq!(
            scene.sim().state_hash(),
            plain.sim().state_hash(),
            "recording changed the match"
        );
        let stops = log.ticks.iter().filter(|tick| {
            tick.bot_inputs
                .iter()
                .any(|input| matches!(input.operation, BotOperation::Stop { .. }))
        });
        assert_eq!(stops.count(), 1);
        for (file, code) in ["alpha.wasm", "beta.wasm"].iter().zip(&codes) {
            let changed = [code.as_slice(), &[0, 1, 0]].concat();
            std::fs::write(dir.path().join(file), changed).unwrap();
        }
        let end = headless::verify_replay(&retail, &log, None).unwrap();
        assert_eq!((end.final_tick, end.checked_hashes), (200, 200));

        // A tape that differs in one decision is caught, not shown.
        let mut other = log.clone();
        let tick = other
            .ticks
            .iter_mut()
            .find(|tick| !tick.computer_inputs.is_empty())
            .unwrap();
        tick.computer_inputs.clear();
        assert!(headless::verify_replay(&retail, &other, None).is_err());
        crate::bot_files::set_bots_dir(None);
    });
}

fn house_index(scene: &HeadlessScenario, name: &str) -> usize {
    let sim = scene.sim();
    sim.interner()
        .get(name)
        .and_then(|id| sim.houses().index_of(id))
        .expect("the computer house")
}

/// Each bot plays its own seat: `SeatHouse` names it, it holds every
/// domain there and can change its own money and production controls.
/// It cannot write variables or change other houses. Saving preserves
/// the seats. If a bot traps, native AI takes over its house. The seat
/// remains reserved and the house keeps its production controls.
/// A map module cannot give orders to a bot's units or claim its seat.
#[test]
#[ignore = "slow; CI runs it"]
fn two_bots_each_play_their_own_seat() {
    let Some(mut scene) = bot_battle() else {
        return;
    };
    let seats = [
        house_index(&scene, "Computer1"),
        house_index(&scene, "Computer2"),
    ];
    scene.tick();
    let sources: Vec<_> = scene
        .sim()
        .ext_modules()
        .status()
        .iter()
        .map(|(source, _)| *source)
        .collect();
    assert_eq!(sources, [ModuleSource::Bot(1), ModuleSource::Bot(2)]);
    for (slot, &own) in seats.iter().enumerate() {
        assert_eq!(mem_i32(&scene, slot, 8), Status::Ok as i32);
        assert_eq!(mem_i64(&scene, slot, 0), house_ref(own));
        for house in 0..HOUSES {
            let status = mem_i32(&scene, slot, 16 + 4 * house);
            assert_eq!(
                status == Status::Ok as i32,
                house == own,
                "bot {slot} writing house {house}: status {status}"
            );
        }
        assert_eq!(mem_i32(&scene, slot, 48), Status::Refused as i32);
        assert_eq!(mem_i32(&scene, slot, 56), Status::Ok as i32);
        assert_eq!(mem_i32(&scene, slot, 92), Status::Ok as i32);
        assert_eq!(mem_i32(&scene, slot, 96), Status::Refused as i32, "bot {slot} AddScore");
        for (at, call) in [(100, "InstantProduction"), (104, "AddMoney")] {
            assert_eq!(
                mem_i32(&scene, slot, at),
                Status::Refused as i32,
                "bot {slot} {call} with a truncated seat match"
            );
        }
        for house in 0..HOUSES {
            for (what, at) in [("AddMoney", 320), ("IgnorePrerequisites", 352), ("InstantProduction", 416)] {
                let status = mem_i32(&scene, slot, at + 4 * house);
                assert_eq!(
                    status == Status::Ok as i32,
                    house == own,
                    "bot {slot} {what} on house {house}: status {status}"
                );
            }
        }
        assert_eq!(mem_i64(&scene, slot, 408) - mem_i64(&scene, slot, 400), BONUS);
        let controls = scene.sim().ext_modules().held().house_controls(own as u32);
        assert!(controls.ignore_prerequisites, "bot {slot}'s house ignores prerequisites");
        assert_eq!(controls.instant_production, 1, "bot {slot}'s house finishes buildings at once");
        let orders: Vec<_> = (0..HOUSES)
            .map(|house| mem_i32(&scene, slot, 64 + 4 * house))
            .collect();
        assert_eq!(orders[own], SKIPPED);
        let sent: Vec<_> = orders.iter().filter(|&&status| status != SKIPPED).collect();
        assert!(
            sent.len() >= 2 && sent.iter().all(|&&status| status == Status::Refused as i32),
            "bot {slot}'s orders to other houses: {orders:?}"
        );
        assert_eq!(scene.sim().ext_modules().claims().mask(own), DOMAIN_ALL);
    }
    // What each bot did for its own house: the calls on it that returned
    // `Ok` (`IgnorePrerequisites` and `InstantProduction` twice, `AddMoney`
    // once), none of the refused ones.
    let help = BotHelp {
        add_money: 1,
        add_money_credits: BONUS,
        ignore_prerequisites: 2,
        instant_production: 2,
    };
    assert_eq!(
        scene.sim().ext_modules().bot_help(),
        [(ModuleSource::Bot(1), help), (ModuleSource::Bot(2), help)]
    );

    let loaded = saved_and_loaded(&scene);
    assert_eq!(ext_hash(&loaded), ext_hash(&scene));
    assert_eq!(
        loaded.sim().ext_modules().claims().bot_house(2),
        Some(seats[1])
    );

    for _ in 0..3 {
        scene.tick();
    }
    let status = scene.sim().ext_modules().status();
    assert!(status[0].1.is_none(), "alpha plays on");
    let reason = status[1].1.as_deref().expect("beta stopped");
    assert!(
        reason.contains("beta.wasm")
            && reason.contains("seat 3")
            && reason.contains("the native AI takes over its house")
            && reason.contains("wasm `unreachable` instruction executed")
            && !reason.contains("wasm backtrace:"),
        "{reason}"
    );
    let claims = scene.sim().ext_modules().claims();
    assert_eq!(
        claims.mask(seats[1]),
        0,
        "beta's house goes to the native AI"
    );
    assert_eq!(claims.bot_house(2), Some(seats[1]));
    assert_eq!(mem_i32(&scene, 1, 52), 3);
    assert!(mem_i32(&scene, 0, 52) > 3, "alpha's frames go on");
    // What beta set for its house stays, as completed effects do.
    let controls = scene.sim().ext_modules().held().house_controls(seats[1] as u32);
    assert!(controls.ignore_prerequisites && controls.instant_production == 1, "{controls:?}");

    // A map module gives a bot's unit a Guard mission and claims the
    // stopped bot's house: both refused.
    let unit = {
        let sim = scene.sim();
        let owner = sim.houses().order()[seats[0]];
        sim.entities()
            .iter_sorted()
            .find(|(_, entity)| entity.owner() == owner)
            .map(|(id, _)| id)
            .expect("the bot's house owns a unit")
    };
    let (mission, control) = (prop("Mission"), prop("ControlDomains"));
    let beta = house_ref(seats[1]);
    let map = wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "set" (func $set (param i64 i32 i64) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_scenario_start")
    (i32.store (i32.const 0) (call $set (i64.const {unit}) (i32.const {mission}) (i64.const 5)))
    (i32.store (i32.const 4) (call $set (i64.const {beta}) (i32.const {control}) (i64.const 15)))))"#
    ))
    .expect("parses");
    install(&mut scene, ModuleSource::Map, &map);
    scene.tick();
    assert_eq!(mem_i32(&scene, 0, 0), Status::Refused as i32);
    assert_eq!(mem_i32(&scene, 0, 4), Status::Refused as i32);
    assert_eq!(scene.sim().ext_modules().claims().mask(seats[1]), 0);
}

/// Number of houses queried by the test bot.
const READ_HOUSES: usize = 12;

/// A bot that reads the `Bot*` house properties each frame. `on_frame`
/// counts its calls at 52 and traps on call `trap_at` (never for -1), then
/// reads its own house (`SeatHouse` at 0): `BotStatus` (status at 8, value
/// at 16), `BotSeat` (24, 32), and `BotFile` and `BotDigest` through
/// `name_of` ([`read_text`] at 64 and 192). For houses 0..[`READ_HOUSES`]
/// it reads `BotStatus` (status at 512 + 16i, value at 520 + 16i).
fn bot_reader(trap_at: i32) -> Vec<u8> {
    let (seat_house, status, seat) = (prop("SeatHouse"), prop("BotStatus"), prop("BotSeat"));
    let (file, digest) = (prop("BotFile"), prop("BotDigest"));
    let string = vera20k_wasm_ext::NAME_STRING;
    let houses: String = (0..READ_HOUSES)
        .map(|i| {
            format!(
                "(i32.store (i32.const {}) (call $get (i64.const {}) (i32.const {status}) (i32.const {})))\n",
                512 + 16 * i,
                house_ref(i),
                520 + 16 * i,
            )
        })
        .collect();
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
  (import "vera:sim@1.0" "name_of" (func $name_of (param i32 i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func $text (param $house i64) (param $prop i32) (param $at i32)
    (i32.store (local.get $at)
      (call $get (local.get $house) (local.get $prop) (i32.add (local.get $at) (i32.const 8))))
    (if (i32.eqz (i32.load (local.get $at)))
      (then (i32.store (i32.add (local.get $at) (i32.const 16))
        (call $name_of (i32.const {string}) (i32.load (i32.add (local.get $at) (i32.const 8)))
          (i32.add (local.get $at) (i32.const 32)) (i32.const 64)
          (i32.add (local.get $at) (i32.const 20)))))))
  (func (export "on_frame") (local $own i64)
    (i32.store (i32.const 52) (i32.add (i32.load (i32.const 52)) (i32.const 1)))
    (if (i32.eq (i32.load (i32.const 52)) (i32.const {trap_at})) (then unreachable))
    (drop (call $get (i64.const {GLOBAL}) (i32.const {seat_house}) (i32.const 0)))
    (local.set $own (i64.load (i32.const 0)))
    (i32.store (i32.const 8) (call $get (local.get $own) (i32.const {status}) (i32.const 16)))
    (i32.store (i32.const 24) (call $get (local.get $own) (i32.const {seat}) (i32.const 32)))
    (call $text (local.get $own) (i32.const {file}) (i32.const 64))
    (call $text (local.get $own) (i32.const {digest}) (i32.const 192))
    {houses}))"#
    ))
    .expect("test bot parses")
}

/// The text [`bot_reader`] wrote at `at` in bot `slot`'s memory: `get`'s
/// status at `at`, `name_of`'s at `at + 16`, the length at `at + 20` and
/// the text from `at + 32`.
fn read_text(scene: &HeadlessScenario, slot: usize, at: usize) -> String {
    assert_eq!(mem_i32(scene, slot, at), Status::Ok as i32, "get at {at}");
    assert_eq!(mem_i32(scene, slot, at + 16), Status::Ok as i32, "name_of at {at}");
    let len = mem_i32(scene, slot, at + 20) as usize;
    let text: [u8; 64] = memory_at(scene, slot, at + 32);
    String::from_utf8(text[..len].to_vec()).expect("UTF-8")
}

/// One house's `Bot*` properties and `Difficulty` as `get` reads them, the
/// two strings through `name_of`.
#[derive(Debug, PartialEq, Eq)]
struct BotReading {
    seat: i64,
    status: i64,
    difficulty: i64,
    file: (String, Status),
    digest: (String, Status),
}

/// [`BotReading`] of `house` for the module `source` sees, and its
/// `BotFrameOps`.
fn bot_reading(
    scene: &mut HeadlessScenario,
    source: ModuleSource,
    house: usize,
) -> (BotReading, i64) {
    use vera20k_wasm_ext::{NAME_STRING, SimHost};
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scene.runtime;
    sim.with_module_host(&resources.rules, source, |host| {
        let reference = house_ref(house);
        let mut value = |name: &str| {
            let (value, status) = host.get(reference, prop(name)).expect("get");
            assert_eq!(status, Status::Ok, "house {house} {name}");
            value
        };
        let (seat, status, difficulty) =
            (value("BotSeat"), value("BotStatus"), value("Difficulty"));
        let ops = value("BotFrameOps");
        let mut text = |name: &str| match host.get(reference, prop(name)).expect("get") {
            (id, Status::Ok) => host.name_of(NAME_STRING, id as i32).expect("name_of"),
            (id, status) => {
                assert_eq!(id, 0, "house {house} {name}: the empty value");
                (String::new(), status)
            }
        };
        let (file, digest) = (text("BotFile"), text("BotDigest"));
        (
            BotReading {
                seat,
                status,
                difficulty,
                file,
                digest,
            },
            ops,
        )
    })
}

/// Every module reads which bot plays a house: its seat, its file and code
/// digest, whether it waits for its first frame, plays or stopped, and
/// what its latest frame cost; a house's `Difficulty` is its seat's level.
/// A bot reads its own seat in its own call, and `find` clauses read the
/// properties too. A save keeps every reading.
#[test]
#[ignore = "slow; CI runs it"]
fn houses_tell_which_bot_plays_them() {
    use super::{BOT_NONE, BOT_PLAYING, BOT_STOPPED, BOT_WAITING};
    use vera20k_wasm_ext::{Area, Clause, ClauseSubject, MAX_SCAN, Op, Query, SCOPE_HOUSES, SimHost};
    const COUNTRIES: [LaunchCountry; 3] = [
        LaunchCountry::Russia,
        LaunchCountry::Cuba,
        LaunchCountry::Libya,
    ];
    let (alpha, beta) = (bot_reader(-1), bot_reader(3));
    let digests = [
        crate::util::sha256::sha256_hex(&alpha),
        crate::util::sha256::sha256_hex(&beta),
    ];
    let bots = [
        ("alpha.wasm", alpha, AiDifficulty::Easy),
        ("beta.wasm", beta, AiDifficulty::Hard),
    ];
    let Some(mut scene) =
        battle_of_bots_and_computers(&bots, &[AiDifficulty::Normal], &COUNTRIES, |launch| launch)
    else {
        return;
    };
    let seats = ["Computer1", "Computer2"].map(|name| house_index(&scene, name));
    let computer = house_index(&scene, "Computer3");
    let observer = house_index(&scene, "Player");
    let statuses = |scene: &HeadlessScenario, slot: usize| -> Vec<i64> {
        [seats[0], seats[1], computer, observer]
            .iter()
            .map(|&house| {
                assert!(house < READ_HOUSES, "house {house} beyond the bot's reads");
                assert_eq!(mem_i32(scene, slot, 512 + 16 * house), Status::Ok as i32);
                mem_i64(scene, slot, 520 + 16 * house)
            })
            .collect()
    };

    // Alpha runs first, so on its first frame beta waits for its own.
    scene.tick();
    for (slot, (&own, file)) in seats.iter().zip(["alpha.wasm", "beta.wasm"]).enumerate() {
        assert_eq!(mem_i64(&scene, slot, 0), house_ref(own));
        assert_eq!(mem_i32(&scene, slot, 8), Status::Ok as i32);
        assert_eq!(mem_i64(&scene, slot, 16), BOT_PLAYING, "bot {slot} plays");
        assert_eq!(mem_i32(&scene, slot, 24), Status::Ok as i32);
        assert_eq!(mem_i64(&scene, slot, 32), slot as i64 + 1, "bot {slot}'s seat");
        assert_eq!(read_text(&scene, slot, 64), file);
        assert_eq!(read_text(&scene, slot, 192), digests[slot]);
    }
    assert_eq!(statuses(&scene, 0), [BOT_PLAYING, BOT_WAITING, BOT_NONE, BOT_NONE]);
    assert_eq!(statuses(&scene, 1), [BOT_PLAYING, BOT_PLAYING, BOT_NONE, BOT_NONE]);

    // Beta traps on its third frame; alpha sees it stopped on the next.
    for _ in 0..3 {
        scene.tick();
    }
    assert!(scene.sim().ext_modules().status()[1].1.is_some(), "beta stopped");
    assert_eq!(statuses(&scene, 0), [BOT_PLAYING, BOT_STOPPED, BOT_NONE, BOT_NONE]);

    let expected = |seat: i64, status: i64, difficulty: i64, bot: Option<usize>| BotReading {
        seat,
        status,
        difficulty,
        file: bot.map_or((String::new(), Status::NotFound), |bot| {
            (["alpha.wasm", "beta.wasm"][bot].to_owned(), Status::Ok)
        }),
        digest: bot.map_or((String::new(), Status::NotFound), |bot| {
            (digests[bot].clone(), Status::Ok)
        }),
    };
    let readings = [
        (seats[0], expected(1, BOT_PLAYING, 0, Some(0))),
        (seats[1], expected(2, BOT_STOPPED, 2, Some(1))),
        (computer, expected(-1, BOT_NONE, 1, None)),
    ];
    for (house, expected) in &readings {
        let (reading, ops) = bot_reading(&mut scene, ModuleSource::Map, *house);
        assert_eq!(&reading, expected, "house {house}");
        assert_eq!(ops > 0, *house != computer, "house {house} BotFrameOps {ops}");
    }
    // Alpha's own seat, read while its call holds its slot.
    let (own, _) = bot_reading(&mut scene, ModuleSource::Bot(1), seats[0]);
    assert_eq!(own, readings[0].1);
    // A clause reads `BotStatus`.
    let playing = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scene.runtime;
        sim.with_module_host(&resources.rules, ModuleSource::Map, |host| {
            let query = Query {
                scope: SCOPE_HOUSES,
                area: Area::Map,
                type_ref: 0,
                owner: 0,
                viewpoint: 0,
                after: 0,
                clauses: vec![Clause {
                    subject: ClauseSubject::Property(prop("BotStatus")),
                    op: Op::Eq,
                    value: BOT_PLAYING,
                }],
                max_scan: MAX_SCAN,
            };
            let (page, status) = host.find(&query, 16).expect("find");
            assert_eq!(status, Status::Ok);
            page.found
                .iter()
                .map(|&(_, reference)| reference)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(playing, [house_ref(seats[0])]);

    let mut loaded = saved_and_loaded(&scene);
    assert_eq!(ext_hash(&loaded), ext_hash(&scene));
    for (house, expected) in &readings {
        let (reading, _) = bot_reading(&mut loaded, ModuleSource::Map, *house);
        assert_eq!(&reading, expected, "loaded house {house}");
    }
    assert_eq!(
        bot_reading(&mut loaded, ModuleSource::Map, seats[0]).1,
        bot_reading(&mut scene, ModuleSource::Map, seats[0]).1,
        "a save keeps alpha's latest frame cost"
    );
}

/// A bot never runs at the rules stage and declares no variables.
#[test]
fn a_bot_with_on_rules_or_variables_is_not_seated() {
    let on_rules =
        wat::parse_str(r#"(module (memory (export "memory") 1) (func (export "on_rules")))"#)
            .expect("parses");
    let mut modules = PreparedExtModules::default();
    let error = modules.add_bot(1, "rules.wasm", &on_rules).unwrap_err();
    assert!(error.contains("on_rules"), "{error}");
    let vars = wat::parse_str(format!(
        r#"(module {} (memory (export "memory") 1))"#,
        vars_section(&[("Wave", 0, 3, 7)])
    ))
    .expect("parses");
    let error = modules.add_bot(1, "vars.wasm", &vars).unwrap_err();
    assert!(error.contains("vera.vars"), "{error}");
    let plain = wat::parse_str(r#"(module (memory (export "memory") 1))"#).expect("parses");
    modules
        .add_bot(1, "plain.wasm", &plain)
        .expect("a plain bot loads");
    assert!(modules.add_bot(1, "again.wasm", &plain).is_err());
}

/// A bot that stops on its third frame: by a trap, or with `spin` by
/// running past its budget.
fn stopping_bot(spin: bool) -> Vec<u8> {
    let stop = if spin {
        "(loop $spin (br $spin))"
    } else {
        "unreachable"
    };
    wat::parse_str(format!(
        r#"(module
  (memory (export "memory") 1)
  (func (export "on_frame")
    (i32.store (i32.const 0) (i32.add (i32.load (i32.const 0)) (i32.const 1)))
    (if (i32.eq (i32.load (i32.const 0)) (i32.const 3)) (then {stop}))))"#
    ))
    .expect("test bot parses")
}

/// Whether house `index` is building something: in a factory of one of its
/// buildings, as the house AI builds, or in one of its house queues, as the
/// VERA AI commander builds.
fn producing(scene: &HeadlessScenario, index: usize) -> bool {
    use crate::sim::production::ProductionCategory as Category;
    let sim = scene.sim();
    let owner = sim.houses().order()[index];
    let factories = sim.production().factories();
    sim.entities()
        .iter_sorted()
        .any(|(id, entity)| entity.owner() == owner && factories.building_factory(id).is_some())
        || [
            Category::Building,
            Category::Defense,
            Category::Infantry,
            Category::Vehicle,
            Category::Aircraft,
            Category::Ship,
        ]
        .into_iter()
        .any(|category| {
            factories
                .view(owner, category)
                .is_some_and(|view| view.object.is_some())
        })
}

fn structures(scene: &HeadlessScenario, index: usize) -> usize {
    let sim = scene.sim();
    let owner = sim.houses().order()[index];
    sim.entities()
        .iter_sorted()
        .filter(|&(id, entity)| {
            entity.owner() == owner
                && entity.category().is_structure()
                && sim.entities().is_object_alive(id)
        })
        .count()
}

/// Gives house `name` a Construction Yard `yard` near its MCV and queues
/// `building` there as its bot would; returns the queued product.
fn bot_queues_a_building(
    scene: &mut HeadlessScenario,
    name: &str,
    yard: &str,
    building: &str,
) -> u64 {
    use crate::sim::production::ProductionCategory;
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scene.runtime;
    let rules = &resources.rules;
    let owner = sim.interner().get(name).expect("the house");
    let (x, y) = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| entity.owner() == owner)
        .map(|(_, entity)| (entity.position.rx(), entity.position.ry()))
        .expect("the house's MCV");
    (-8..=8_i32)
        .flat_map(|dy| (-8..=8_i32).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| dx.abs().max(dy.abs()) >= 4)
        .find_map(|(dx, dy)| {
            let at = |c: u16, d: i32| u16::try_from(i32::from(c) + d).ok();
            sim.spawn_object(yard, name, at(x, dx)?, at(y, dy)?, 0, rules)
        })
        .expect("room for the yard");
    crate::sim::production::enqueue_by_type(
        sim,
        rules,
        name,
        building,
        &mut crate::sim::world::FrameEffects::default(),
        false,
    )
    .expect("the bot's build is queued");
    sim.production()
        .factories()
        .view(owner, ProductionCategory::Building)
        .and_then(|view| view.object?.entity_id)
        .expect("the queued product")
}

/// The native AI takes over the house of a bot that stops (RFC 0001 6j),
/// whether the bot trapped or ran past its budget, on a Normal seat (VERA AI
/// without its commander), a Brutal one (Original AI) and a VERA AI one
/// (its commander): it deploys the MCV, starts production and builds, and
/// the commander thinks again. What the VERA AI seat's bot left in its
/// house's queue goes when it stops, so the commander, which delivers only
/// what it ordered, does not wait behind it. The houses stay the bots'
/// seats.
#[test]
#[ignore = "slow; CI runs it"]
fn the_native_ai_takes_over_a_stopped_bots_house() {
    let Some(mut scene) = battle_of_bots(&[
        ("normal.wasm", stopping_bot(false), AiDifficulty::Normal),
        ("brutal.wasm", stopping_bot(true), AiDifficulty::Hard),
        ("vera.wasm", stopping_bot(false), AiDifficulty::Vera),
    ]) else {
        return;
    };
    let seats = ["Computer1", "Computer2", "Computer3"].map(|name| house_index(&scene, name));
    let commanders = seats.map(|index| {
        let sim = scene.sim();
        sim.houses()[&sim.houses().order()[index]].plays_commander()
    });
    assert_eq!(
        commanders,
        [false, false, true],
        "only the VERA AI seat has a commander"
    );
    let left = bot_queues_a_building(&mut scene, "Computer3", "NACNST", "NAPOWR");
    let started: Vec<_> = seats
        .iter()
        .map(|&index| structures(&scene, index))
        .collect();
    for _ in 0..3 {
        scene.tick();
    }
    assert!(
        !scene.sim().entities().contains(left),
        "the stopped bot's queued build goes"
    );
    let stopped_at = scene.sim().session().binary_frame();
    let status = scene.sim().ext_modules().status();
    for (seat, (source, reason)) in status.iter().enumerate() {
        let reason = reason.as_deref().expect("every bot stopped");
        assert!(
            reason.contains("the native AI takes over its house"),
            "{reason}"
        );
        assert_eq!(*source, ModuleSource::Bot(seat as u8 + 1));
        let claims = scene.sim().ext_modules().claims();
        assert_eq!(claims.mask(seats[seat]), 0, "{reason}");
        assert_eq!(claims.bot_house(seat as u8 + 1), Some(seats[seat]));
    }
    assert!(
        status[1]
            .1
            .as_deref()
            .is_some_and(|reason| reason.contains("budget"))
    );

    // The commander's own build in the queue the bot's held.
    let commander_builds = |scene: &HeadlessScenario| {
        let sim = scene.sim();
        let owner = sim.houses().order()[seats[2]];
        sim.production()
            .factories()
            .view(owner, crate::sim::production::ProductionCategory::Building)
            .and_then(|view| view.object)
            .is_some_and(|object| object.commander_order)
    };
    let mut produced = [false; 3];
    let mut commanded = false;
    let mut frames = 0;
    while frames < 3600
        && !(produced.iter().all(|&p| p)
            && commanded
            && seats
                .iter()
                .zip(&started)
                .all(|(&index, &start)| structures(&scene, index) >= start + 2))
    {
        scene.tick();
        frames += 1;
        for (seat, &index) in seats.iter().enumerate() {
            produced[seat] |= producing(&scene, index);
        }
        commanded |= commander_builds(&scene);
    }
    for (seat, &index) in seats.iter().enumerate() {
        assert!(produced[seat], "seat {seat}'s native AI starts production");
        assert!(
            structures(&scene, index) >= started[seat] + 2,
            "seat {seat}'s native AI deploys and builds within {frames} frames"
        );
    }
    assert!(commanded, "the commander builds in the queue the bot held");
    let sim = scene.sim();
    let vera = &sim.houses()[&sim.houses().order()[seats[2]]];
    assert!(
        vera.vera_commander()
            .is_some_and(|c| c.next_think > stopped_at),
        "the commander thinks again"
    );
}

/// A bot that does nothing: its seat's economy is the engine's alone.
fn idle_bot() -> Vec<u8> {
    wat::parse_str(r#"(module (memory (export "memory") 1))"#).expect("test bot parses")
}

/// Gives house `name` a finished `building` a few cells from its MCV.
fn spawn_near_mcv(scene: &mut HeadlessScenario, name: &str, building: &str) -> u64 {
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scene.runtime;
    let rules = &resources.rules;
    let owner = sim.interner().get(name).expect("the house");
    let (x, y) = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| entity.owner() == owner)
        .map(|(_, entity)| (entity.position.rx(), entity.position.ry()))
        .expect("the house's MCV");
    (-8..=8_i32)
        .flat_map(|dy| (-8..=8_i32).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| dx.abs().max(dy.abs()) >= 4)
        .find_map(|(dx, dy)| {
            let at = |c: u16, d: i32| u16::try_from(i32::from(c) + d).ok();
            sim.spawn_object(building, name, at(x, dx)?, at(y, dy)?, 0, rules)
        })
        .unwrap_or_else(|| panic!("room for {name}'s {building}"))
}

fn money(scene: &HeadlessScenario, name: &str) -> i32 {
    let sim = scene.sim();
    sim.houses()[&sim.interner().get(name).expect("the house")]
        .economy()
        .available_money()
}

/// What house `name` is paid for a 20-bale load of ore (retail Value=25)
/// unloaded at a refinery of its own, and for selling a power plant (a
/// refinery's `Soylent=` sets its refund for every house).
fn ore_load_and_sale(scene: &mut HeadlessScenario, name: &str) -> (i32, i32) {
    let resources = std::sync::Arc::clone(&scene.runtime.resources);
    let sold = spawn_near_mcv(scene, name, "NAPOWR");
    let before = money(scene, name);
    assert!(
        crate::sim::production::sell_building_now_for_test(
            &mut scene.runtime.simulation,
            &resources.rules,
            sold,
        ),
        "{name} sells its power plant"
    );
    let refund = money(scene, name) - before;
    let refinery = spawn_near_mcv(scene, name, "NAREFN");
    let before = money(scene, name);
    scene
        .runtime
        .simulation
        .pay_refinery_owner_for_test(&resources.rules, refinery, 0, 20);
    (money(scene, name) - before, refund)
}

/// A bot seat plays the player's economy (RFC 0001 6j) on the retail
/// Battle: a bot on a Normal seat and one on a Brutal seat (as a launcher's
/// `spawn.ini` may seat it) take no `MultiplayerAICM=` opening grant, no
/// `AIVirtualPurifiers=` on an ore load and the player's 50%
/// `RefundPercent=` on a sale, and play the player's `[Normal]` row. A
/// Normal and a Brutal computer in the same match keep the computer's rules.
/// A save keeps the bots' economy; a launch recorded without the rule (an
/// older replay) keeps the computer's for its bots.
#[test]
#[ignore = "slow; CI runs it"]
fn bot_seats_play_the_players_economy() {
    const RUSSIA: [LaunchCountry; 4] = [LaunchCountry::Russia; 4];
    let bots = [
        ("idle.wasm", idle_bot(), AiDifficulty::Normal),
        ("idle.wasm", idle_bot(), AiDifficulty::Hard),
    ];
    let computers = [AiDifficulty::Normal, AiDifficulty::Hard];
    let Some(scene) = battle_of_bots_and_computers(&bots, &computers, &RUSSIA, |launch| launch)
    else {
        return;
    };
    let names = ["Computer1", "Computer2", "Computer3", "Computer4"];
    {
        let sim = scene.sim();
        assert!(sim.session().rule_policy().bot_seat_player_economy());
        assert!(sim.session().has_stock_rule_policy());
        let house = |name| &sim.houses()[&sim.interner().get(name).expect("the house")];
        let bot_seats = names.map(|name| house(name).bot_seat());
        assert_eq!(bot_seats, [true, true, false, false]);
        let difficulties = names.map(|name| house(name).difficulty());
        use crate::sim::house_state::HouseDifficulty::{Hard, Normal};
        assert_eq!(difficulties, [Normal, Hard, Normal, Hard]);
        // The observer's house plays a human's row; so do both bots.
        let human = house("Player").scalar_difficulty_biases();
        assert_eq!(house("Computer1").scalar_difficulty_biases(), human);
        assert_eq!(house("Computer2").scalar_difficulty_biases(), human);
        assert_ne!(house("Computer4").scalar_difficulty_biases(), human);
    }
    // The opening grant: `MultiplayerAICM=400,0,0` gives Brutal 5x.
    let start = money(&scene, "Computer3");
    assert_eq!(
        names.map(|name| money(&scene, name)),
        [start, start, start, start * 5],
    );

    // A save keeps it: the loaded houses are the bots' by their claims.
    let mut loaded = saved_and_loaded(&scene);
    assert_eq!(ext_hash(&loaded), ext_hash(&scene));
    {
        let sim = loaded.sim();
        let bot_seats = names
            .map(|name| sim.houses()[&sim.interner().get(name).expect("the house")].bot_seat());
        assert_eq!(bot_seats, [true, true, false, false]);
    }
    let paid = names.map(|name| ore_load_and_sale(&mut loaded, name));
    // 20 bales of ore at 25 is 500; each virtual purifier adds 25%.
    // NAPOWR costs 600.
    assert_eq!(paid, [(500, 300), (500, 300), (750, 600), (1000, 600)]);

    // A launch recorded before the rule keeps the computer's economy.
    let Some(mut legacy) = battle_of_bots_and_computers(&bots, &computers, &RUSSIA, |launch| {
        let class = launch.session().mode.class;
        let policy = crate::sim::scenario_session::ScenarioGameMode::Skirmish
            .stock_rule_policy(Some(class))
            .with_bot_seat_player_economy(false);
        launch.with_rule_policy(policy)
    }) else {
        return;
    };
    assert!(legacy.sim().session().has_stock_rule_policy());
    assert_eq!(
        names.map(|name| money(&legacy, name)),
        [start, start * 5, start, start * 5],
    );
    let paid = names.map(|name| ore_load_and_sale(&mut legacy, name));
    assert_eq!(paid, [(750, 600), (1000, 600), (750, 600), (1000, 600)]);
}

/// The frames on which [`repacking_bot`] and [`repacking_map_module`]
/// order: the first with the match's `MCVRedeploy` off, the second with it
/// on.
const REPACK_FRAMES: [i32; 2] = [30, 90];

/// `UndeployBuilding` (appendix 8.3 command 7).
const UNDEPLOY_BUILDING: i32 = 7;

/// The `order` bytes at 4096: `UndeployBuilding` with no target, the units
/// written from 4120.
const ORDER_AT: i32 = 4096;

/// A bot that on each of its frames [`REPACK_FRAMES`] (counted at 60) finds
/// its own house's buildings (`find` with `Owner` = `SeatHouse` and
/// `Category` = Building, at most 8; status at 16 + 4n, count at 2048) and
/// orders every one of them to pack up (status at 32 + 4n), as a player's
/// undeploy click on the Construction Yard does.
fn repacking_bot() -> Vec<u8> {
    let (seat, category) = (prop("SeatHouse"), prop("Category"));
    let orders: String = REPACK_FRAMES
        .iter()
        .enumerate()
        .map(|(n, frame)| {
            format!(
                "(if (i32.eq (i32.load (i32.const 60)) (i32.const {frame}))
      (then
        (drop (call $get (i64.const {GLOBAL}) (i32.const {seat}) (i32.const 0)))
        (i64.store (i32.const 1056) (i64.load (i32.const 0)))
        (i32.store (i32.const 1080) (i32.const 1))
        (i32.store (i32.const 1092) (i32.const {category}))
        (i64.store (i32.const 1096) (i64.const 3))
        (i32.store (i32.const {find_at})
          (call $find (i32.const 1024) (i32.const 80) (i32.const {units}) (i32.const 8) (i32.const 2048)))
        (i32.store (i32.const {ORDER_AT}) (i32.const {UNDEPLOY_BUILDING}))
        (i32.store (i32.const {count}) (i32.load (i32.const 2048)))
        (i32.store (i32.const {order_at})
          (call $order (i64.load (i32.const 0)) (i32.const {ORDER_AT})
            (i32.add (i32.const 24) (i32.mul (i32.load (i32.const 2048)) (i32.const 8)))))))\n",
                find_at = 16 + 4 * n,
                order_at = 32 + 4 * n,
                count = ORDER_AT + 4,
                units = ORDER_AT + 24,
            )
        })
        .collect();
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
  (import "vera:sim@1.0" "find" (func $find (param i32 i32 i32 i32 i32) (result i32)))
  (import "vera:sim@1.0" "order" (func $order (param i64 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_frame")
    (i32.store (i32.const 60) (i32.add (i32.load (i32.const 60)) (i32.const 1)))
    {orders}))"#
    ))
    .expect("test bot parses")
}

/// A map module that on each of its frames [`REPACK_FRAMES`] (counted at
/// 60) orders `yard` of house `house`, which no module claims, to pack up
/// (statuses at 32 + 4n).
fn repacking_map_module(house: i64, yard: u64) -> Vec<u8> {
    let orders: String = REPACK_FRAMES
        .iter()
        .enumerate()
        .map(|(n, frame)| {
            format!(
                "(if (i32.eq (i32.load (i32.const 60)) (i32.const {frame}))
      (then (i32.store (i32.const {}) (call $order (i64.const {house}) (i32.const {ORDER_AT}) (i32.const 32)))))\n",
                32 + 4 * n
            )
        })
        .collect();
    let bytes: String = [UNDEPLOY_BUILDING.to_le_bytes(), 1_i32.to_le_bytes()]
        .concat()
        .into_iter()
        .chain([0_u8; 16])
        .chain(yard.to_le_bytes())
        .map(|b| format!("\\{b:02x}"))
        .collect();
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "order" (func $order (param i64 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const {ORDER_AT}) "{bytes}")
  (func (export "on_frame")
    (i32.store (i32.const 60) (i32.add (i32.load (i32.const 60)) (i32.const 1)))
    {orders}))"#
    ))
    .expect("test module parses")
}

/// Live objects of type `name` house `owner` holds.
fn owned(scene: &HeadlessScenario, owner: &str, name: &str) -> Vec<u64> {
    let sim = scene.sim();
    let owner = sim.interner().get(owner).expect("the house");
    sim.entities()
        .iter_sorted()
        .filter(|&(id, entity)| {
            entity.owner() == owner
                && sim.entities().is_object_alive(id)
                && sim.interner().resolve(entity.type_ref()) == name
        })
        .map(|(id, _)| id)
        .collect()
}

fn selling(scene: &HeadlessScenario, id: u64) -> bool {
    scene
        .sim()
        .entities()
        .get_with_hot(id)
        .is_some_and(|(entity, hot)| entity.building_down(hot.mission()))
}

fn set_mcv_redeploy(scene: &mut HeadlessScenario, on: bool) {
    scene
        .runtime
        .simulation
        .session_mut_for_test()
        .game_options_mut_for_test()
        .mcv_redeploy = on;
}

/// A bot packs its Construction Yard back up into an MCV, as a player
/// does (RFC 0001 6j, "A bot plays as a player does"), on the retail Battle
/// beside a native computer: its `UndeployBuilding` order is refused while
/// the match's `MCVRedeploy` is off and converts the yard into the house's
/// MCV once it is on. The same order from a map module for the native
/// computer's yard, which no module claims, is refused as the computer's
/// own pack-up is.
#[test]
#[ignore = "slow; CI runs it"]
fn a_bot_packs_up_its_construction_yard_as_a_player() {
    const RUSSIA: [LaunchCountry; 2] = [LaunchCountry::Russia; 2];
    let bots = [("repack.wasm", repacking_bot(), AiDifficulty::Normal)];
    let Some(mut scene) =
        battle_of_bots_and_computers(&bots, &[AiDifficulty::Normal], &RUSSIA, |launch| launch)
    else {
        return;
    };
    assert!(scene.sim().session().game_options().mcv_redeploy);
    let mcv = scene
        .runtime
        .resources
        .rules
        .object("NACNST")
        .and_then(|yard| yard.undeploys_into.clone())
        .expect("the Soviet yard undeploys");
    let bot_yard = spawn_near_mcv(&mut scene, "Computer1", "NACNST");
    let computer_yard = spawn_near_mcv(&mut scene, "Computer2", "NACNST");
    let computer = house_ref(house_index(&scene, "Computer2"));
    install(
        &mut scene,
        ModuleSource::Map,
        &repacking_map_module(computer, computer_yard),
    );
    let slot = |scene: &HeadlessScenario, wanted: ModuleSource| {
        scene
            .sim()
            .ext_modules()
            .status()
            .iter()
            .position(|(source, _)| *source == wanted)
            .expect("the module's slot")
    };
    let (bot, map) = (
        slot(&scene, ModuleSource::Bot(1)),
        slot(&scene, ModuleSource::Map),
    );
    assert_eq!(
        owned(&scene, "Computer1", &mcv).len(),
        1,
        "the bot's MCV waits"
    );

    // `MCVRedeploy` off: the receiver refuses the bot as it refuses a player.
    set_mcv_redeploy(&mut scene, false);
    for _ in 0..(REPACK_FRAMES[0] + 20) {
        scene.tick();
    }
    assert_eq!(
        mem_i32(&scene, bot, 16),
        Status::Ok as i32,
        "the bot's find"
    );
    assert_eq!(
        mem_i32(&scene, bot, 2048),
        1,
        "the bot finds its one building"
    );
    assert_eq!(
        mem_i32(&scene, bot, 32),
        Status::Ok as i32,
        "the bot's order queues"
    );
    assert!(scene.sim().entities().is_object_alive(bot_yard));
    assert!(!selling(&scene, bot_yard), "MCVRedeploy=no refuses the bot");
    assert_eq!(owned(&scene, "Computer1", &mcv).len(), 1);

    // `MCVRedeploy` on: the bot's yard packs up; the native computer's
    // does not, though a module orders it.
    set_mcv_redeploy(&mut scene, true);
    let mut packed = false;
    for _ in 0..600 {
        scene.tick();
        packed |= selling(&scene, bot_yard);
        if !scene.sim().entities().is_object_alive(bot_yard) {
            break;
        }
    }
    assert_eq!(mem_i32(&scene, bot, 20), Status::Ok as i32);
    assert_eq!(mem_i32(&scene, bot, 36), Status::Ok as i32);
    assert!(packed, "the bot's yard packs up");
    assert!(
        !scene.sim().entities().is_object_alive(bot_yard),
        "and leaves the map"
    );
    assert_eq!(
        owned(&scene, "Computer1", &mcv).len(),
        2,
        "the bot's house gets the yard's MCV"
    );
    assert!(owned(&scene, "Computer1", "NACNST").is_empty());

    for n in 0..2 {
        assert_eq!(
            mem_i32(&scene, map, 32 + 4 * n),
            Status::Ok as i32,
            "the map module's order {n} queues"
        );
    }
    assert!(
        scene.sim().entities().is_object_alive(computer_yard),
        "the native computer's yard stands"
    );
    assert!(!selling(&scene, computer_yard));
}

/// What became of two Attack orders, one at a tank of the ordering house's
/// own and one at its ally's, over 150 frames.
struct FriendlyFire {
    /// Each order's status.
    statuses: [Status; 2],
    /// Frames after which each attacker held its order's target.
    held: [usize; 2],
    /// Frames on which each attacker was on or queued for Attack.
    attacking: [usize; 2],
    /// Health each target lost.
    lost: [i32; 2],
}

/// A tank of `owner` on a free cell near the bot's (Computer1's) MCV, which
/// the idle bot never deploys, so each run's tanks stand together.
fn tank_near_the_bots_mcv(scene: &mut HeadlessScenario, owner: &str) -> u64 {
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scene.runtime;
    let rules = &resources.rules;
    let bot = sim.interner().get("Computer1").expect("the bot's house");
    let (x, y) = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| entity.owner() == bot)
        .map(|(_, entity)| (entity.position.rx(), entity.position.ry()))
        .expect("the bot's MCV");
    (-6..=6_i32)
        .flat_map(|dy| (-6..=6_i32).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| dx.abs().max(dy.abs()) >= 3)
        .find_map(|(dx, dy)| {
            let at = |c: u16, d: i32| u16::try_from(i32::from(c) + d).ok();
            sim.spawn_object("HTNK", owner, at(x, dx)?, at(y, dy)?, 0, rules)
        })
        .unwrap_or_else(|| panic!("room for {owner}'s tank"))
}

/// The Battle with a bot on Computer1 and a native computer on Computer2,
/// the two allied. `orderer` sends one of its tanks to Attack another of its
/// own and one to Attack a tank of its ally, through `source`'s `order`,
/// after the map's module claims `orderer`'s `Forces` when `map_forces`;
/// `None` without the retail files.
fn friendly_fire_run(
    orderer: &str,
    source: ModuleSource,
    map_forces: bool,
) -> Option<FriendlyFire> {
    use super::SimExtModulesExt;
    use crate::sim::combat::TargetKind;
    use crate::sim::mission::{MissionId, MissionType};
    use vera20k_wasm_ext::{Order, SimHost};

    const RUSSIA: [LaunchCountry; 2] = [LaunchCountry::Russia; 2];
    let bots = [("idle.wasm", idle_bot(), AiDifficulty::Easy)];
    let mut scene = battle_of_bots_and_computers(&bots, &[AiDifficulty::Easy], &RUSSIA, |l| l)?;
    for (asker, other) in [("COMPUTER1", "COMPUTER2"), ("COMPUTER2", "COMPUTER1")] {
        scene
            .runtime
            .simulation
            .house_alliances_mut_for_test()
            .entry(asker.into())
            .or_default()
            .insert(other.into());
    }
    let ally = if orderer == "Computer1" {
        "Computer2"
    } else {
        "Computer1"
    };
    let pairs = [
        (
            tank_near_the_bots_mcv(&mut scene, orderer),
            tank_near_the_bots_mcv(&mut scene, orderer),
        ),
        (
            tank_near_the_bots_mcv(&mut scene, orderer),
            tank_near_the_bots_mcv(&mut scene, ally),
        ),
    ];
    if source == ModuleSource::Map {
        install(&mut scene, ModuleSource::Map, &idle_bot());
    }
    let index = house_index(&scene, orderer);
    if map_forces {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scene.runtime;
        let owner = sim.interner().get(orderer).expect("the orderer's house");
        let index = u32::try_from(index).expect("a house index");
        let forces = vera20k_wasm_ext::DOMAIN_FORCES as u8;
        let status =
            sim.write_module_claim(owner, index, ModuleSource::Map, forces, &resources.rules);
        assert_eq!(
            status,
            Status::Ok,
            "the map's module claims {orderer}'s Forces"
        );
    }
    let house = house_ref(index);
    let health = |scene: &HeadlessScenario, id: u64| {
        scene
            .sim()
            .entities()
            .health(id)
            .map_or(0, |health| health.current())
    };
    let before = pairs.map(|(_, target)| health(&scene, target));
    let runtime = &mut scene.runtime;
    let statuses = pairs.map(|(attacker, target)| {
        runtime
            .simulation
            .with_module_host(&runtime.resources.rules, source, |host| {
                SimHost::order(
                    host,
                    house,
                    &Order {
                        kind: 3,
                        target: target as i64,
                        value: 0,
                        units: vec![attacker as i64],
                    },
                )
            })
            .expect("a valid order")
    });
    let attack = MissionId::from_known(MissionType::Attack);
    let (mut held, mut attacking) = ([0; 2], [0; 2]);
    for _ in 0..150 {
        scene.tick();
        let sim = scene.sim();
        for (i, &(attacker, target)) in pairs.iter().enumerate() {
            if sim.entities().attack_target_of(attacker) == Some(TargetKind::Entity(target)) {
                held[i] += 1;
            }
            if sim
                .entities()
                .mission(attacker)
                .is_some_and(|mission| mission.current() == attack || mission.queued() == attack)
            {
                attacking[i] += 1;
            }
        }
    }
    let lost = [0, 1].map(|i| before[i] - health(&scene, pairs[i].1));
    Some(FriendlyFire {
        statuses,
        held,
        attacking,
        lost,
    })
}

/// A bot plays as a player does (RFC 0001 6j): its tanks keep an Attack
/// order at a tank of its own house and at its ally's, and fire. The native
/// computer's tanks, given the same orders, let both targets go on the frame
/// the order runs, and
/// so do they once the map's module claims the computer's `Forces`: only a
/// bot seat plays by the player's rule.
#[test]
#[ignore = "slow; CI runs it"]
fn a_bot_seat_attacks_its_own_and_its_allys_units() {
    let Some(bot) = friendly_fire_run("Computer1", ModuleSource::Bot(1), false) else {
        return;
    };
    assert_eq!(bot.statuses, [Status::Ok; 2]);
    // The order queued before the first frame runs in its module phase and
    // the tanks hold their targets from the next frame on.
    assert_eq!(bot.held, [149; 2], "the bot's tanks keep their targets");
    assert!(
        bot.lost.iter().all(|&lost| lost > 0),
        "the bot's tanks fire: {:?}",
        bot.lost
    );

    for map_forces in [false, true] {
        let native =
            friendly_fire_run("Computer2", ModuleSource::Map, map_forces).expect("retail data");
        assert_eq!(native.statuses, [Status::Ok; 2]);
        assert!(
            native.attacking.iter().all(|&frames| frames > 0),
            "the orders reach the computer's tanks (Forces claimed: {map_forces}): {:?}",
            native.attacking
        );
        // The target is visible for one frame before the computer drops it.
        assert!(
            native.held.iter().all(|&frames| frames <= 1),
            "the computer drops both targets (Forces claimed: {map_forces}): {:?}",
            native.held
        );
        assert_eq!(
            native.lost, [0; 2],
            "and never fires (Forces claimed: {map_forces})"
        );
    }
}

/// The retail Battle with `file`'s bot bytes on Computer1 under
/// [`BotSeatPolicy::StandardPlayer`] and a native computer of each
/// `computers` difficulty on the following seats; `None` without the retail
/// files, `Some(Err)` when the launch does not load.
fn standard_bot_battle(
    file: &str,
    bytes: &[u8],
    difficulty: AiDifficulty,
    computers: &[AiDifficulty],
) -> Option<Result<HeadlessScenario, String>> {
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    let _folder = BOTS_FOLDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("bots folder");
    std::fs::write(dir.path().join(file), bytes).expect("bot file");
    crate::bot_files::set_bots_dir(Some(dir.path().to_owned()));
    let opponents: Vec<_> = std::iter::once((LaunchCountry::Russia, difficulty))
        .chain(computers.iter().map(|&difficulty| (LaunchCountry::Russia, difficulty)))
        .collect();
    let mut launch = crate::headless_scenario::battle_session(MAP, &opponents);
    launch.humans[0].set_observer(true);
    launch.humans[0].slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
    launch
        .set_bot_seats(vec![BotSeat {
            raw_slot_index: 1,
            file: file.to_owned(),
            sha256: crate::util::sha256::sha256_hex(bytes),
            policy: BotSeatPolicy::StandardPlayer,
        }])
        .expect("the bot seat");
    let loaded = MatchLaunchDescriptor::from_resolved(launch)
        .map_err(|error| error.to_string())
        .and_then(|launch| {
            crate::headless_scenario::load_with_launch(&retail, MAP, SEED, launch)
        });
    crate::bot_files::set_bots_dir(None);
    Some(loaded)
}

/// One house's living on-map objects, as gameplay observation sees them.
#[derive(Clone, Default, Debug)]
struct HouseSnapshot {
    structures: usize,
    units: usize,
    health: i64,
    /// Object id -> (type name, is structure).
    kinds: std::collections::BTreeMap<u64, (String, bool)>,
    positions: std::collections::BTreeMap<u64, (u16, u16)>,
    hp: std::collections::BTreeMap<u64, i64>,
}

fn house_snapshot(scene: &HeadlessScenario, name: &str) -> HouseSnapshot {
    let sim = scene.sim();
    let Some(owner) = sim.interner().get(name) else {
        return HouseSnapshot::default();
    };
    let mut snap = HouseSnapshot::default();
    for (id, entity) in sim.entities().iter_sorted() {
        if entity.owner() != owner || !sim.entities().is_object_alive(id) {
            continue;
        }
        let ty = sim.interner().resolve(entity.type_ref()).to_owned();
        let structure = entity.category().is_structure();
        snap.kinds.insert(id, (ty, structure));
        snap.positions.insert(id, (entity.position.rx(), entity.position.ry()));
        let hp = i64::from(sim.entities().health(id).map_or(0, |health| health.current()));
        snap.health += hp;
        snap.hp.insert(id, hp);
        if structure {
            snap.structures += 1;
        } else {
            snap.units += 1;
        }
    }
    snap
}

/// Real Host gameplay integration: the rebuilt SkyLyn Bot WASM named by
/// `VERA20K_SKYLYN_BOT_WASM` plays Computer1 under `StandardPlayer` on the
/// retail Battle against a native computer. Ticks the match and asserts
/// observable guest effects with no trap.
///
/// Run with the retail assets and the Bot artifact path:
/// `RA2_DIR=<retail> VERA20K_REQUIRE_RETAIL_ASSETS=1 \`
/// `VERA20K_SKYLYN_BOT_WASM=<path to skylyn_bot.wasm> \`
/// `python -m tools.cargo_run -- test --locked -p vera20k-headless --lib \`
/// `  --features test-focus,tests-sim-ext-modules -- real_skylyn_bot_ --ignored --nocapture`
const REAL_BOT_FRAMES: usize = 9000;

#[test]
#[ignore = "requires RA2_DIR and the rebuilt skylyn_bot.wasm"]
fn real_skylyn_bot_plays_a_retail_battle() {
    let Some(bot_path) = std::env::var_os("VERA20K_SKYLYN_BOT_WASM").map(std::path::PathBuf::from)
    else {
        eprintln!("SKIPPED: set VERA20K_SKYLYN_BOT_WASM to the rebuilt skylyn_bot.wasm");
        return;
    };
    let bytes = std::fs::read(&bot_path)
        .unwrap_or_else(|error| panic!("read real bot {}: {error}", bot_path.display()));
    let digest = crate::util::sha256::sha256_hex(&bytes);
    println!(
        "REAL BOT artifact: {} ({} bytes, sha256 {digest})",
        bot_path.display(),
        bytes.len()
    );
    let Some(loaded) = standard_bot_battle("skylyn_bot.wasm", &bytes, AiDifficulty::Normal, &[AiDifficulty::Vera]) else {
        eprintln!("SKIPPED: retail assets are not available");
        return;
    };
    let mut scene = loaded.unwrap_or_else(|error| panic!("the real bot battle loads: {error}"));
    let frames: usize = std::env::var("VERA20K_BOT_LIVE_FRAMES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(REAL_BOT_FRAMES);
    let bot = house_index(&scene, "Computer1");
    let enemy = house_index(&scene, "Computer2");
    let owner_bot = scene.sim().houses().order()[bot];
    let owner_enemy = scene.sim().houses().order()[enemy];
    let initial_bot = house_snapshot(&scene, "Computer1");
    let initial_enemy = house_snapshot(&scene, "Computer2");
    let initial_money = money(&scene, "Computer1");
    let mut prev_bot = initial_bot.clone();
    let mut prev_enemy = initial_enemy.clone();
    let mut ever_bot_types: std::collections::BTreeSet<String> =
        initial_bot.kinds.values().map(|(ty, _)| ty.clone()).collect();
    let mut new_structures: std::collections::BTreeMap<String, usize> = Default::default();
    let mut new_units: std::collections::BTreeMap<String, usize> = Default::default();
    let mut moved_bot_units: std::collections::BTreeMap<u64, String> = Default::default();
    let mut bot_lost: std::collections::BTreeMap<String, usize> = Default::default();
    let mut enemy_lost: std::collections::BTreeMap<String, usize> = Default::default();
    let mut bot_logs: Vec<String> = Vec::new();
    let mut ops_max = 0u64;
    let mut ops_total = 0u64;
    let mut producing_frames = 0usize;
    let mut first_producing: Option<usize> = None;
    let mut first_income: Option<usize> = None;
    let mut first_new_structure: Option<usize> = None;
    let mut first_new_unit: Option<usize> = None;
    let mut first_damage: Option<usize> = None;
    let mut first_move: Option<usize> = None;
    let mut income_events = 0usize;
    let mut income_total = 0i64;
    let mut credits_min = initial_money;
    let mut credits_max = initial_money;
    let mut spent_max = 0i32;
    let mut score_max = 0i32;
    let mut damage_to_bot = 0i64;
    let mut damage_to_enemy = 0i64;
    let mut stopped: Option<(usize, String)> = None;
    let mut prev_money = initial_money;
    let mut frames_run = 0usize;
    for frame in 1..=frames {
        scene.tick();
        frames_run = frame;
        let lines = scene.runtime.simulation.ext_modules_mut().take_log();
        for line in lines {
            if bot_logs.len() < 4000 {
                bot_logs.push(format!("frame {frame}: {line}"));
            }
        }
        let status = scene.sim().ext_modules().status();
        let slot = status
            .iter()
            .position(|(source, _)| *source == ModuleSource::Bot(1));
        if let Some(reason) = slot.and_then(|slot| status[slot].1.clone()) {
            stopped = Some((frame, reason));
            break;
        }
        let ops = scene
            .sim()
            .ext_modules()
            .last_frame_ops()
            .get(slot.unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(0);
        ops_max = ops_max.max(ops);
        ops_total += ops;
        let is_producing = producing(&scene, bot);
        if is_producing {
            producing_frames += 1;
            first_producing.get_or_insert(frame);
        }
        let bot_snap = house_snapshot(&scene, "Computer1");
        let enemy_snap = house_snapshot(&scene, "Computer2");
        {
            let sim = scene.sim();
            let house = &sim.houses()[&owner_bot];
            let (credits, spent, score) = (
                house.economy().available_money(),
                house.economy().spent_credits(),
                house.economy().score(),
            );
            if credits > prev_money {
                income_events += 1;
                income_total += i64::from(credits - prev_money);
                first_income.get_or_insert(frame);
            }
            prev_money = credits;
            credits_min = credits_min.min(credits);
            credits_max = credits_max.max(credits);
            spent_max = spent_max.max(spent);
            score_max = score_max.max(score);
        }
        for (id, (ty, structure)) in &bot_snap.kinds {
            if !prev_bot.kinds.contains_key(id) {
                ever_bot_types.insert(ty.clone());
                if *structure {
                    *new_structures.entry(ty.clone()).or_default() += 1;
                    first_new_structure.get_or_insert(frame);
                } else {
                    *new_units.entry(ty.clone()).or_default() += 1;
                    first_new_unit.get_or_insert(frame);
                }
            }
            if let Some(before) = prev_bot.positions.get(id)
                && bot_snap.positions.get(id).is_some_and(|after| after != before)
            {
                moved_bot_units.entry(*id).or_insert_with(|| ty.clone());
                first_move.get_or_insert(frame);
            }
        }
        for (id, (ty, _)) in &prev_bot.kinds {
            match bot_snap.hp.get(id) {
                Some(&now) => {
                    let before = prev_bot.hp.get(id).copied().unwrap_or(now);
                    if now < before {
                        damage_to_bot += before - now;
                        first_damage.get_or_insert(frame);
                    }
                }
                None => *bot_lost.entry(ty.clone()).or_default() += 1,
            }
        }
        for (id, (ty, _)) in &prev_enemy.kinds {
            match enemy_snap.hp.get(id) {
                Some(&now) => {
                    let before = prev_enemy.hp.get(id).copied().unwrap_or(now);
                    if now < before {
                        damage_to_enemy += before - now;
                        first_damage.get_or_insert(frame);
                    }
                }
                None => *enemy_lost.entry(ty.clone()).or_default() += 1,
            }
        }
        if (frame + 298) % 300 == 0 || frame == 1 {
            println!(
                "frame {frame}: ops={ops} ops_max={ops_max} bot structs={} units={} money={} spent={} score={} producing={is_producing} newS={:?} newU={:?} moved={} income_events={income_events} damage=({damage_to_bot},{damage_to_enemy}) lost=({:?},{:?}) logs={}",
                bot_snap.structures,
                bot_snap.units,
                money(&scene, "Computer1"),
                scene.sim().houses()[&owner_bot].economy().spent_credits(),
                scene.sim().houses()[&owner_bot].economy().score(),
                new_structures,
                new_units,
                moved_bot_units.len(),
                bot_lost.values().sum::<usize>(),
                enemy_lost.values().sum::<usize>(),
                bot_logs.len(),
            );
        }
        prev_bot = bot_snap;
        prev_enemy = enemy_snap;
    }
    let final_bot = house_snapshot(&scene, "Computer1");
    let final_enemy = house_snapshot(&scene, "Computer2");
    let rules = &scene.runtime.resources.rules;
    let deployed_from_initial_mcv: Vec<String> = initial_bot
        .kinds
        .values()
        .filter_map(|(ty, _)| {
            rules
                .object(ty.as_str())
                .and_then(|object| object.undeploys_into.clone())
        })
        .collect();
    let produced_structures: Vec<&String> = new_structures
        .keys()
        .filter(|ty| !deployed_from_initial_mcv.contains(ty))
        .collect();
    let has_economy_building = ever_bot_types
        .iter()
        .filter_map(|ty| rules.object(ty.as_str()))
        .any(|object| object.refinery || object.resource_destination);
    let has_harvester = ever_bot_types
        .iter()
        .filter_map(|ty| rules.object(ty.as_str()))
        .any(|object| object.harvester || object.resource_gatherer);
    let bot_stats = scene.sim().houses()[&owner_bot].stats();
    let enemy_stats = scene.sim().houses()[&owner_enemy].stats();
    let (bot_kills, bot_units_lost, bot_buildings_lost) =
        (bot_stats.units_killed(), bot_stats.units_lost(), bot_stats.buildings_lost());
    let (enemy_kills, enemy_units_lost, enemy_buildings_lost) =
        (enemy_stats.units_killed(), enemy_stats.units_lost(), enemy_stats.buildings_lost());
    let _ = (&owner_enemy, &enemy, &final_enemy);
    println!("REAL BOT artifact sha256 {digest}");
    println!("REAL BOT summary: frames_run={frames_run} stopped={stopped:?} initial_money={initial_money}");
    println!(
        "  opening/base: initial structures={} units={} types={:?}; final structures={} units={} types={:?}",
        initial_bot.structures,
        initial_bot.units,
        initial_bot.kinds.values().map(|(t, _)| t.clone()).collect::<Vec<_>>(),
        final_bot.structures,
        final_bot.units,
        final_bot.kinds.values().map(|(t, _)| t.clone()).collect::<Vec<_>>(),
    );
    println!(
        "  production: producing_frames={producing_frames} first_producing={first_producing:?} first_new_structure={first_new_structure:?} first_new_unit={first_new_unit:?} new_structures={new_structures:?} produced_structures={produced_structures:?} new_units={new_units:?}"
    );
    println!(
        "  economy: credits_min={credits_min} credits_max={credits_max} income_events={income_events} income_total={income_total} first_income={first_income:?} spent_max={spent_max} score_max={score_max} has_refinery={has_economy_building} has_harvester={has_harvester}"
    );
    println!(
        "  strategy/orders: moved_bot_units={} first_move={first_move:?} ops_max={ops_max} ops_total={ops_total} bot_log_count={}",
        moved_bot_units.len(),
        bot_logs.len()
    );
    println!(
        "  combat: damage_to_bot={damage_to_bot} damage_to_enemy={damage_to_enemy} first_damage={first_damage:?} bot_kills={bot_kills} bot_lost_units={bot_units_lost} bot_lost_bld={bot_buildings_lost} enemy_kills={enemy_kills} enemy_lost_units={enemy_units_lost} enemy_lost_bld={enemy_buildings_lost} vanished_bot={bot_lost:?} vanished_enemy={enemy_lost:?}"
    );
    println!("REAL BOT logs ({} lines):", bot_logs.len());
    for line in bot_logs.iter().take(60) {
        println!("  {line}");
    }
    // The module stayed alive and playing throughout.
    assert!(
        stopped.is_none(),
        "the real bot stopped at frame {:?}: {}\nlogs: {bot_logs:#?}",
        stopped.as_ref().map(|(frame, _)| *frame),
        stopped.as_ref().map(|(_, reason)| reason.as_str()).unwrap_or("")
    );
    let final_status = scene.sim().ext_modules().status();
    let final_slot = final_status
        .iter()
        .find(|(source, _)| *source == ModuleSource::Bot(1))
        .expect("the bot slot");
    assert!(final_slot.1.is_none(), "the bot module has a stop reason: {:?}", final_slot.1);
    assert_eq!(scene.sim().ext_modules().claims().bot_house(1), Some(bot));
    assert_eq!(
        scene.sim().ext_modules().claims().bot_policy_of_seat(1),
        Some(BotSeatPolicy::StandardPlayer)
    );
    assert_eq!(scene.sim().ext_modules().claims().mask(bot), DOMAIN_ALL);
    let help = scene.sim().ext_modules().bot_help();
    let bot_cheats = help
        .iter()
        .find(|(source, _)| *source == ModuleSource::Bot(1))
        .map(|(_, help)| *help)
        .unwrap_or_default();
    assert_eq!(
        (bot_cheats.add_money, bot_cheats.ignore_prerequisites, bot_cheats.instant_production),
        (0, 0, 0),
        "the real bot used no host cheat actions: {bot_cheats:?}"
    );
    // StandardPlayer hides the sim-only Bot* house metadata from its own
    // reads (BotSeat/BotStatus are Refused by design), so the Host slot
    // status and frame operations are the liveness evidence here.
    assert!(ops_max > 0 && ops_total > 0, "the bot used no frame operations");

    // Opening/MCV or base: the MCV deployed and a base structure stands.
    assert!(
        final_bot.structures > initial_bot.structures,
        "the real bot built no base structure: initial={} final={} new={new_structures:?}",
        initial_bot.structures,
        final_bot.structures
    );
    // Production of buildings and units: a factory ran, a building beyond the
    // MCV's own deployment was placed, and a unit was produced.
    assert!(producing_frames > 0, "the real bot never ran a production factory");
    assert!(
        !produced_structures.is_empty(),
        "the real bot produced no building: new={new_structures:?} produced={produced_structures:?}"
    );
    assert!(!new_units.is_empty(), "the real bot produced no unit: new={new_units:?}");
    // Economy: real spending, real income (ore/mining, no cheat actions).
    assert!(spent_max > 0, "the real bot never spent credits");
    assert!(
        income_events > 0 && income_total > 0,
        "the real bot's credits never rose: initial={initial_money} min={credits_min} max={credits_max} spent={spent_max}"
    );
    assert!(
        has_economy_building && has_harvester,
        "the real bot built no refinery/harvester economy: refinery={has_economy_building} harvester={has_harvester} types={ever_bot_types:?}"
    );
    // Strategy/orders: units moved and module logs came from the real guest.
    assert!(
        !moved_bot_units.is_empty(),
        "no bot unit moved under orders in {frames_run} frames"
    );
    assert!(
        bot_logs.iter().any(|line| line.contains("skylyn")),
        "the real bot wrote no module log line: {bot_logs:?}"
    );
    // Combat: real damage or recorded kills/losses, not MCV deployment or
    // buildings vanishing from the map through a sale or conversion.
    let combat_damage = damage_to_bot + damage_to_enemy;
    let combat_recorded = bot_kills
        + enemy_kills
        + bot_units_lost
        + bot_buildings_lost
        + enemy_units_lost
        + enemy_buildings_lost;
    assert!(
        combat_damage > 0 || combat_recorded > 0,
        "no real combat damage/kills/losses in {frames_run} frames (damage bot={damage_to_bot} enemy={damage_to_enemy}; kills bot={bot_kills} enemy={enemy_kills}; losses bot units={bot_units_lost} bld={bot_buildings_lost} enemy units={enemy_units_lost} bld={enemy_buildings_lost}; vanished bot={bot_lost:?} enemy={enemy_lost:?})"
    );
}
