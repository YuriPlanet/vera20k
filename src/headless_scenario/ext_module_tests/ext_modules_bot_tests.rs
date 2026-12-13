//! Bot seats (RFC 0001 6j): two bot modules the launch seats on the two
//! computer houses of the retail Battle while the player watches, read from
//! a Bots folder and checked against the launch's digests.

use vera20k_wasm_ext::{DOMAIN_ALL, Status};

use super::tests::{ext_hash, install, mem_i32, mem_i64, prop, saved_and_loaded, vars_section};
use super::{ACTION_ADD_MONEY, ModuleSource, PreparedExtModules, house_ref};
use crate::headless_scenario::HeadlessScenario;
use crate::skirmish_launch::{AiDifficulty, BotSeat, LaunchCountry};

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
/// the first and "beta" (which traps on its third frame) the second, from
/// a Bots folder of their own; `None` without the retail files.
fn bot_battle() -> Option<HeadlessScenario> {
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    let dir = std::env::temp_dir().join(format!("vera20k-bots-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("bots folder");
    let mut seats = Vec::new();
    for (row, (file, bytes)) in [("alpha.wasm", bot(-1)), ("beta.wasm", bot(3))]
        .into_iter()
        .enumerate()
    {
        std::fs::write(dir.join(file), &bytes).expect("bot file");
        seats.push(BotSeat {
            raw_slot_index: row as u8 + 1,
            file: file.to_owned(),
            sha256: crate::util::sha256::sha256_hex(&bytes),
        });
    }
    crate::bot_files::set_bots_dir(Some(dir.clone()));
    let mut launch = crate::headless_scenario::battle_session(
        MAP,
        &[
            (LaunchCountry::Russia, AiDifficulty::Easy),
            (LaunchCountry::Cuba, AiDifficulty::Easy),
        ],
    );
    launch.humans[0].set_observer(true);
    launch.humans[0].slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
    launch.set_bot_seats(seats).expect("bot seats");
    let scene = crate::headless_scenario::load_session(&retail, MAP, SEED, launch)
        .expect("the bot battle loads");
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
/// domain there, it may give its own house money and production controls,
/// and every other house and every write past its own play refuse: claims,
/// orders, money and production controls elsewhere, a variable. A map
/// module cannot set a bot's unit's mission. A save keeps the seats. A bot
/// that traps stops alone and its house keeps the claims, so the native AI
/// never takes it over.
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
        reason.contains("beta.wasm") && reason.contains("seat 3"),
        "{reason}"
    );
    assert_eq!(
        scene.sim().ext_modules().claims().mask(seats[1]),
        DOMAIN_ALL
    );
    assert_eq!(mem_i32(&scene, 1, 52), 3);
    assert!(mem_i32(&scene, 0, 52) > 3, "alpha's frames go on");
    // What beta set for its house stays, as completed effects do.
    let controls = scene.sim().ext_modules().held().house_controls(seats[1] as u32);
    assert!(controls.ignore_prerequisites && controls.instant_production == 1, "{controls:?}");

    // A map module gives a bot's unit a Guard mission: refused.
    let unit = {
        let sim = scene.sim();
        let owner = sim.houses().order()[seats[0]];
        sim.entities()
            .iter_sorted()
            .find(|(_, entity)| entity.owner() == owner)
            .map(|(id, _)| id)
            .expect("the bot's house owns a unit")
    };
    let mission = prop("Mission");
    let map = wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "set" (func $set (param i64 i32 i64) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_scenario_start")
    (i32.store (i32.const 0) (call $set (i64.const {unit}) (i32.const {mission}) (i64.const 5)))))"#
    ))
    .expect("parses");
    install(&mut scene, ModuleSource::Map, &map);
    scene.tick();
    assert_eq!(mem_i32(&scene, 0, 0), Status::Refused as i32);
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
