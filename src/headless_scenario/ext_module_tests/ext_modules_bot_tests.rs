//! Bot seats (RFC 0001 6j): two bot modules the launch seats on the two
//! computer houses of the retail Battle while the player watches, read from
//! a Bots folder and checked against the launch's digests.

use vera20k_wasm_ext::{DOMAIN_ALL, Status};

use super::tests::{ext_hash, install, mem_i32, mem_i64, prop, saved_and_loaded, vars_section};
use super::{
    ACTION_ADD_MONEY, BotHelp, ExtModulesSlotExt, ModuleSource, PreparedExtModules, house_ref,
};
use crate::headless_scenario::HeadlessScenario;
use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
use crate::skirmish_launch::{AiDifficulty, BotSeat, LaunchCountry, ModelBinding};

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
    battle_with_models(bots, &[], computers, countries, launch)
        .map(|scene| scene.expect("the bot battle loads"))
}

/// A model package a launch binds to a bot seat: the module's model name,
/// the file, the bytes the Bots folder holds (none: the file is missing)
/// and the digest the launch records.
struct ModelFile<'a> {
    seat: u8,
    name: &'a str,
    file: &'a str,
    bytes: Option<Vec<u8>>,
    sha256: String,
}

/// [`battle_of_bots_and_computers`] with `models` bound to the bot seats,
/// and the load's error instead of a panic.
fn battle_with_models(
    bots: &[(&str, Vec<u8>, AiDifficulty)],
    models: &[ModelFile],
    computers: &[AiDifficulty],
    countries: &[LaunchCountry],
    launch: impl FnOnce(MatchLaunchDescriptor) -> MatchLaunchDescriptor,
) -> Option<Result<HeadlessScenario, String>> {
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
        });
    }
    let mut bindings = Vec::new();
    for model in models {
        if let Some(bytes) = &model.bytes {
            std::fs::write(dir.join(model.file), bytes).expect("model file");
        }
        bindings.push(ModelBinding {
            raw_slot_index: model.seat,
            name: model.name.to_owned(),
            file: model.file.to_owned(),
            sha256: model.sha256.clone(),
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
    launch.set_model_bindings(bindings).expect("model bindings");
    let launch = edit(MatchLaunchDescriptor::from_resolved(launch).expect("the launch resolves"));
    let scene = crate::headless_scenario::load_with_launch(&retail, MAP, SEED, launch);
    crate::bot_files::set_bots_dir(None);
    let _ = std::fs::remove_dir_all(dir);
    Some(scene)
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
            && reason.contains("the native AI takes over its house"),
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
                && entity.category() == crate::map::entities::EntityCategory::Structure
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

/// What [`inferring_bot`]'s model reads per row and how many rows it sends.
const FEATURES: usize = 8;
const ROWS: usize = 2;
/// Where the bot keeps its request rows, `infer_run`'s results and
/// `infer_take`'s, and how much room each result has.
const ROWS_AT: usize = 1024;
const RUN_OUT: usize = 2048;
const TAKE_OUT: usize = 3072;
const OUT_CAP: usize = 64;

/// A model of `features` `i8` features and four `i8` outputs.
fn policy(features: usize) -> vera20k_wasm_ext::int_infer::Package {
    use vera20k_wasm_ext::int_infer::{Dtype, Linear, Model, Op, Package, Requant, Value};
    let values = vec![Value::new(Dtype::I8, features), Value::new(Dtype::I8, 4)];
    let linear = Linear {
        src: 0,
        dst: 1,
        weights: (0..4 * features).map(|i| (i % 7) as i8 - 3).collect(),
        bias: vec![5, -5, 0, 100],
        segment: 0,
        requant: vec![Requant { m: 32_768, n: 18 }; 4],
        scales: vec![0x3c00_0000],
    };
    let model = Model::new(values, vec![Op::Linear(linear)], vec![1]).expect("the model loads");
    Package {
        model,
        names: vec!["policy".to_owned()],
    }
}

/// The request rows the bot sends on its call `n`: its data with the
/// first byte replaced by `n`.
fn request_rows(n: u8) -> Vec<u8> {
    let mut rows: Vec<u8> = (0..ROWS * FEATURES)
        .map(|i| (i as u8).wrapping_mul(37))
        .collect();
    rows[0] = n;
    rows
}

/// What `package` computes for `rows`.
fn evaluated(package: &vera20k_wasm_ext::int_infer::Package, rows: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    package
        .model
        .run(rows, &mut out)
        .expect("the rows evaluate");
    out
}

/// A bot that declares the required model "policy" of `package`'s
/// interface. Each `on_frame` call `n` (counted at 0) writes `n` into the
/// first byte of its [`ROWS`] request rows at [`ROWS_AT`], evaluates them
/// with `infer_run` into [`RUN_OUT`] (status at 4) and, on even calls,
/// submits them (status at 8, ticket at 12) or, on odd calls, takes the
/// ticket into [`TAKE_OUT`] (status at 16).
fn inferring_bot(package: &vera20k_wasm_ext::int_infer::Package) -> Vec<u8> {
    let model = &package.model;
    let mut section = vec![1];
    section.extend_from_slice(&1u32.to_le_bytes());
    section.extend_from_slice(&6u16.to_le_bytes());
    section.extend_from_slice(b"policy");
    // Package format 1, contract 1, required.
    section.extend_from_slice(&[1, 0, 1, 0, 0]);
    let input = model.input();
    section.push(input.dtype.bits());
    section.extend_from_slice(&(input.len as u32).to_le_bytes());
    section.extend_from_slice(&(model.outputs().len() as u16).to_le_bytes());
    for &output in model.outputs() {
        let value = model.values()[output];
        section.push(value.dtype.bits());
        section.extend_from_slice(&(value.len as u32).to_le_bytes());
    }
    let escape = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("\\{b:02x}")).collect() };
    let in_len = ROWS * model.input_row_bytes();
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.1" "infer_run" (func $run (param i32 i32 i32 i32 i32 i32) (result i32)))
  (import "vera:sim@1.1" "infer_submit" (func $submit (param i32 i32 i32 i32 i32) (result i32)))
  (import "vera:sim@1.1" "infer_take" (func $take (param i32 i32 i32) (result i32)))
  (@custom "vera.models" "{section}")
  (memory (export "memory") 1)
  (data (i32.const {ROWS_AT}) "{rows}")
  (func (export "on_frame") (local $n i32)
    (local.set $n (i32.load (i32.const 0)))
    (i32.store8 (i32.const {ROWS_AT}) (local.get $n))
    (i32.store (i32.const 4)
      (call $run (i32.const 0) (i32.const {ROWS}) (i32.const {ROWS_AT}) (i32.const {in_len})
        (i32.const {RUN_OUT}) (i32.const {OUT_CAP})))
    (if (i32.and (local.get $n) (i32.const 1))
      (then (i32.store (i32.const 16)
        (call $take (i32.load (i32.const 12)) (i32.const {TAKE_OUT}) (i32.const {OUT_CAP}))))
      (else (i32.store (i32.const 8)
        (call $submit (i32.const 0) (i32.const {ROWS}) (i32.const {ROWS_AT}) (i32.const {in_len})
          (i32.const 12)))))
    (i32.store (i32.const 0) (i32.add (local.get $n) (i32.const 1)))))"#,
        section = escape(&section),
        rows = escape(&request_rows(0)),
    ))
    .expect("test bot parses")
}

/// A bot's model names must be ones it declares, each required one bound,
/// to a package of the declared interface (RFC 0003 section 3).
#[test]
fn a_bot_is_seated_only_with_the_models_it_declares() {
    use std::sync::Arc;
    let package = Arc::new(policy(FEATURES));
    let bytes = inferring_bot(&package);
    let bind = |name: &str, package: &Arc<_>| vec![(name.to_owned(), Arc::clone(package))];
    let mut modules = PreparedExtModules::default();
    let error = modules
        .add_bot_with_models(1, "infer.wasm", &bytes, Vec::new())
        .unwrap_err();
    assert!(
        error.contains("required model policy is not bound"),
        "{error}"
    );
    let error = modules
        .add_bot_with_models(1, "infer.wasm", &bytes, bind("value", &package))
        .unwrap_err();
    assert!(error.contains("declares no model value"), "{error}");
    let wider = Arc::new(policy(FEATURES + 1));
    let error = modules
        .add_bot_with_models(1, "infer.wasm", &bytes, bind("policy", &wider))
        .unwrap_err();
    assert!(
        error.contains("infer.wasm") && error.contains("policy"),
        "{error}"
    );
    modules
        .add_bot_with_models(1, "infer.wasm", &bytes, bind("POLICY", &package))
        .expect("names compare without case");
    // A launch binds every name a module may declare, and no longer one.
    assert_eq!(
        crate::skirmish_launch::MAX_MODEL_NAME,
        vera20k_wasm_ext::MAX_MODEL_NAME
    );
}

/// A mod's or map's module gets no packages: one that declares a required
/// model cannot start, an optional one answers `NotFound`.
#[test]
fn a_rules_module_with_a_required_model_is_refused() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::ext_modules::SimExtModulesExt;
    let package = policy(FEATURES);
    let required = inferring_bot(&package);
    let empty = IniFile::empty();
    let error = PreparedExtModules::load(&empty, Some(&required), &empty, 0, 0)
        .err()
        .expect("the mod module is refused");
    assert!(
        error.contains("rules.wasm") && error.contains("required model policy is not bound"),
        "{error}"
    );
    let mut sim = crate::sim::world::Simulation::new();
    let rules = crate::rules::ruleset::RuleSet::from_ini(&empty).expect("empty rules");
    let error = sim
        .install_ext_module(&rules, ModuleSource::Map, &required)
        .unwrap_err();
    assert!(
        error.contains("required model policy is not bound"),
        "{error}"
    );
}

/// A bot evaluates the package its seat binds (RFC 0003): `infer_run`
/// returns what the model computes and a request submitted in one frame is
/// taken in the next. A save made while the request waits holds the package
/// and the request, so the loaded game takes the same result and keeps the
/// same state hash. A missing or different package file refuses the match.
#[test]
#[ignore = "slow; CI runs it"]
fn a_bot_evaluates_its_bound_model_and_a_save_keeps_its_requests() {
    const COUNTRIES: [LaunchCountry; 2] = [LaunchCountry::Russia, LaunchCountry::Cuba];
    let package = policy(FEATURES);
    let bytes = package.encode();
    let bound = |bytes: Option<Vec<u8>>| ModelFile {
        seat: 1,
        name: "policy",
        file: "policy.scim",
        bytes,
        sha256: crate::util::sha256::sha256_hex(&package.encode()),
    };
    let bots = [("infer.wasm", inferring_bot(&package), AiDifficulty::Easy)];
    let Some(scene) = battle_with_models(&bots, &[bound(Some(bytes))], &[], &COUNTRIES, |l| l)
    else {
        return;
    };
    let mut scene = scene.expect("the bot battle loads");
    let out_len = evaluated(&package, &request_rows(0)).len();
    let memory = |scene: &HeadlessScenario, at: usize| {
        scene.sim().ext_modules().slot_memory_for_test(0)[at..at + out_len].to_vec()
    };
    for _ in 0..5 {
        if mem_i32(&scene, 0, 0) > 0 {
            break;
        }
        scene.tick();
    }
    assert_eq!(mem_i32(&scene, 0, 0), 1, "one on_frame call");
    assert_eq!(mem_i32(&scene, 0, 4), Status::Ok as i32, "infer_run");
    assert_eq!(
        memory(&scene, RUN_OUT),
        evaluated(&package, &request_rows(0))
    );
    assert_eq!(mem_i32(&scene, 0, 8), Status::Ok as i32, "infer_submit");
    assert_eq!(mem_i32(&scene, 0, 12), 1, "the first ticket");

    let mut loaded = saved_and_loaded(&scene);
    assert_eq!(ext_hash(&loaded), ext_hash(&scene));
    scene.tick();
    loaded.tick();
    for game in [&scene, &loaded] {
        assert_eq!(mem_i32(game, 0, 0), 2);
        assert_eq!(mem_i32(game, 0, 16), Status::Ok as i32, "infer_take");
        assert_eq!(
            memory(game, TAKE_OUT),
            evaluated(&package, &request_rows(0))
        );
        assert_eq!(memory(game, RUN_OUT), evaluated(&package, &request_rows(1)));
    }
    assert_eq!(ext_hash(&loaded), ext_hash(&scene));
    assert_eq!(
        loaded.sim().ext_modules().slot_memory_for_test(0),
        scene.sim().ext_modules().slot_memory_for_test(0)
    );

    for (bytes, why) in [
        (None, "policy.scim in"),
        (Some(b"other".to_vec()), "differs"),
    ] {
        let Some(refused) = battle_with_models(&bots, &[bound(bytes)], &[], &COUNTRIES, |l| l)
        else {
            return;
        };
        let error = refused.err().expect("the match is refused");
        assert!(
            error.contains("bot seat 2, model policy") && error.contains(why),
            "{error}"
        );
    }

}

/// Two seats bind the same package from two files: each file is read and
/// checked, whichever seat comes first, and the seats share the package.
#[test]
#[ignore = "slow; CI runs it"]
fn two_seats_check_both_files_of_one_package() {
    const COUNTRIES: [LaunchCountry; 2] = [LaunchCountry::Russia, LaunchCountry::Cuba];
    let package = policy(FEATURES);
    let file = package.encode();
    let sha256 = crate::util::sha256::sha256_hex(&file);
    let bot = inferring_bot(&package);
    let bots = [
        ("infer.wasm", bot.clone(), AiDifficulty::Easy),
        ("infer2.wasm", bot, AiDifficulty::Easy),
    ];
    let on = |seat: u8, file: &'static str, bytes: Option<&Vec<u8>>| ModelFile {
        seat,
        name: "policy",
        file,
        bytes: bytes.cloned(),
        sha256: sha256.clone(),
    };
    for (missing, first, second) in [
        ("copy.scim in", Some(&file), None),
        ("policy.scim in", None, Some(&file)),
    ] {
        let models = [on(1, "policy.scim", first), on(2, "copy.scim", second)];
        let Some(refused) = battle_with_models(&bots, &models, &[], &COUNTRIES, |l| l) else {
            return;
        };
        let error = refused.err().expect("a missing file refuses the match");
        assert!(error.contains(missing), "{error}");
    }
    let models = [
        on(1, "policy.scim", Some(&file)),
        on(2, "copy.scim", Some(&file)),
    ];
    let Some(shared) = battle_with_models(&bots, &models, &[], &COUNTRIES, |l| l) else {
        return;
    };
    shared.expect("both files hold the package");
}
