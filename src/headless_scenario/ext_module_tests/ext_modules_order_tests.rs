//! Order results (RFC 0001 6i) on a retail battle against one computer
//! house: a module's orders raise `Commanded` on the units that took them
//! and `OrderRefused` with the receiver's reason for the ones refused, and
//! the commands the table gained (`Harvest`, `Enter`, `TakeProduct`,
//! `SuspendProduction`) reach the receiver. A module plans a looping path
//! with `PlanWaypoint`, `PlanConnect` and `PlanCommit`, as the house's player
//! would in Planning Mode. A driven house's capture and C4 orders reach
//! their buildings.

use vera20k_wasm_ext::triggers::{EVENT_COMMANDED, EVENT_ORDER_REFUSED};
use vera20k_wasm_ext::{NAME_TECHNO_TYPE, command_issuer, refuse_reason};

use super::event_tests::{Ev, def};
use super::tests::{scenario_with_computer, spawn_for_computer};
use super::{ExtModulesSlotExt, SimExtModulesExt};
use super::{ModuleSource, cell_ref, house_ref, type_ref};
use crate::headless_scenario::HeadlessScenario;
use crate::sim::world::terrain_cell_level;

/// Records `on_events` keeps, from address [`LOG`].
const KEPT: usize = 32;
const LOG: usize = 16384;

/// One order's bytes (appendix `Order`): kind, unit count, target, value,
/// then the units.
fn order(kind: i32, target: i64, value: i64, units: &[u64]) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    out.extend((units.len() as i32).to_le_bytes());
    out.extend(target.to_le_bytes());
    out.extend(value.to_le_bytes());
    for &unit in units {
        out.extend(unit.to_le_bytes());
    }
    out
}

/// A map module that, in `on_scenario_start`, creates a repeating
/// `Commanded` trigger bound to `bound` (statuses from 8) and a repeating
/// global `OrderRefused` trigger (create statuses at 0 and 4), then issues
/// `orders` for `house` (statuses from 256). `on_events` keeps the first
/// [`KEPT`] records from [`LOG`] and counts them at 80.
fn module(house: i64, bound: &[u64], orders: &[Vec<u8>]) -> Vec<u8> {
    let bytes = |b: &[u8]| b.iter().map(|b| format!("\\{b:02x}")).collect::<String>();
    let commanded = def(0, 2, &[Ev::on(EVENT_COMMANDED)], &[]);
    let refused = def(0, 2, &[Ev::on(EVENT_ORDER_REFUSED)], &[]);
    let binds: String = bound
        .iter()
        .enumerate()
        .map(|(i, unit)| {
            format!(
                "(i32.store (i32.const {}) (call $bind (i64.load (i32.const 64)) (i64.const {unit})))\n",
                8 + 4 * i
            )
        })
        .collect();
    let mut data = String::new();
    let mut calls = String::new();
    let mut at = 4096;
    for (i, order) in orders.iter().enumerate() {
        data.push_str(&format!("(data (i32.const {at}) \"{}\")\n", bytes(order)));
        calls.push_str(&format!(
            "(i32.store (i32.const {}) (call $order (i64.const {house}) (i32.const {at}) (i32.const {})))\n",
            256 + 4 * i,
            order.len()
        ));
        at += order.len().next_multiple_of(8);
    }
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "trigger_create" (func $create (param i32 i32 i32) (result i32)))
  (import "vera:sim@1.0" "trigger_bind" (func $bind (param i64 i64) (result i32)))
  (import "vera:sim@1.0" "order" (func $order (param i64 i32 i32) (result i32)))
  (@custom "vera.delivery" "\01\00\20\00\00\00\10\00\00")
  (memory (export "memory") 1)
  (data (i32.const 2048) "{commanded}")
  (data (i32.const 3072) "{refused}")
  {data}
  (func (export "on_scenario_start")
    (i32.store (i32.const 0) (call $create (i32.const 2048) (i32.const {commanded_len}) (i32.const 64)))
    (i32.store (i32.const 4) (call $create (i32.const 3072) (i32.const {refused_len}) (i32.const 72)))
    {binds}
    {calls})
  (func (export "on_events") (param $ptr i32) (param $count i32) (local $i i32) (local $n i32)
    (block $done
      (loop $next
        (br_if $done (i32.ge_u (local.get $i) (local.get $count)))
        (local.set $n (i32.load (i32.const 80)))
        (if (i32.lt_u (local.get $n) (i32.const {KEPT}))
          (then
            (memory.copy
              (i32.add (i32.const {LOG}) (i32.mul (local.get $n) (i32.const 120)))
              (i32.add (local.get $ptr) (i32.mul (local.get $i) (i32.const 120)))
              (i32.const 120))
            (i32.store (i32.const 80) (i32.add (local.get $n) (i32.const 1)))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $next)))))"#,
        commanded = bytes(&commanded),
        refused = bytes(&refused),
        commanded_len = commanded.len(),
        refused_len = refused.len(),
    ))
    .expect("test module parses")
}

/// A kept record's fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Record {
    kind: i32,
    subject: i64,
    other: i64,
    house: i64,
    cell: i64,
    value: i64,
    value2: i64,
    id: i32,
}

fn memory(scene: &HeadlessScenario) -> Vec<u8> {
    scene.sim().ext_modules().slot_memory_for_test(0).to_vec()
}

fn i32_at(memory: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(memory[at..at + 4].try_into().expect("4 bytes"))
}

fn records(scene: &HeadlessScenario) -> Vec<Record> {
    let m = memory(scene);
    let i64_at = |at: usize| i64::from_le_bytes(m[at..at + 8].try_into().expect("8 bytes"));
    let count = (i32_at(&m, 80) as usize).min(KEPT);
    (0..count)
        .map(|n| {
            let r = LOG + n * 120;
            Record {
                kind: i32_at(&m, r + 4),
                subject: i64_at(r + 24),
                other: i64_at(r + 32),
                house: i64_at(r + 40),
                cell: i64_at(r + 64),
                value: i64_at(r + 72),
                value2: i64_at(r + 80),
                id: i32_at(&m, r + 88),
            }
        })
        .collect()
}

/// The computer house's orders: a Move, then for the same tank an Attack on
/// a tank that went into limbo; an Apocalypse Tank it has no prerequisites
/// for; a Harvest; an Enter; a `TakeProduct` with nothing built and a
/// `SuspendProduction` with nothing building.
#[test]
#[ignore = "slow; CI runs it"]
fn module_orders_raise_commanded_and_order_refused() {
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let (house, tank, (x, y)) = spawn_for_computer(&mut scene, "MTNK");
    let (_, victim, _) = spawn_for_computer(&mut scene, "MTNK");
    let (_, miner, (mx, my)) = spawn_for_computer(&mut scene, "HARV");
    let (_, conscript, _) = spawn_for_computer(&mut scene, "E2");
    let (_, transport, _) = spawn_for_computer(&mut scene, "SAPC");
    let rules = &scene.runtime.resources.rules;
    let apocalypse = rules.type_handle("APOC").expect("APOC").0;
    let vehicle = rules.type_handle("HTNK").expect("HTNK").0;
    let goal = (x + 6, y);
    let field = (mx + 3, my);
    let orders = [
        order(0, cell_ref(goal.0, goal.1), 0, &[tank]),
        order(3, victim as i64, 0, &[tank]),
        order(9, 0, type_ref(NAME_TECHNO_TYPE, apocalypse), &[]),
        order(26, cell_ref(field.0, field.1), 0, &[miner]),
        order(25, transport as i64, 0, &[conscript]),
        order(27, 0, 3, &[]),
        order(10, 0, type_ref(NAME_TECHNO_TYPE, vehicle), &[]),
    ];
    let computer = house_ref(house);
    let module = module(computer, &[tank, miner, conscript], &orders);
    scene
        .runtime
        .simulation
        .install_ext_module(&scene.runtime.resources.rules, ModuleSource::Map, &module)
        .expect("module installs");
    // The frame that issues the orders; they execute in a later command
    // step, while the attacked tank is in limbo.
    scene.tick();
    let m = memory(&scene);
    let statuses: Vec<i32> = (0..5).map(|i| i32_at(&m, 4 * i)).collect();
    assert_eq!(statuses, [0; 5], "create and bind answer Ok");
    let issued: Vec<i32> = (0..orders.len()).map(|i| i32_at(&m, 256 + 4 * i)).collect();
    assert_eq!(issued, [0; 7], "every order queues");
    let limbo = |scene: &mut HeadlessScenario, on: bool| {
        scene
            .runtime
            .simulation
            .entities_mut_for_test()
            .status_mut_for_test(victim)
            .expect("the attacked tank")
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(on);
    };
    limbo(&mut scene, true);
    scene.tick();
    scene.tick();
    limbo(&mut scene, false);
    for _ in 0..4 {
        scene.tick();
    }
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
    let got = records(&scene);
    let find = |kind: i32, subject: u64, value: i64| {
        got.iter()
            .find(|r| r.kind == kind && r.subject == subject as i64 && r.value == value)
            .copied()
            .unwrap_or_else(|| panic!("no record {kind} on {subject} for {value}: {got:?}"))
    };
    let moved = find(EVENT_COMMANDED, tank, 0);
    assert!(moved.cell != 0 && moved.value2 > 0, "{moved:?}");
    assert_eq!(moved.id, command_issuer::SIM_MODULE);
    let attack = find(EVENT_ORDER_REFUSED, tank, 3);
    assert_eq!(
        (attack.other, attack.house, attack.value2, attack.id),
        (victim as i64, computer, refuse_reason::ILLEGAL_TARGET, -1)
    );
    let produce = find(EVENT_ORDER_REFUSED, 0, 9);
    assert_eq!(
        (produce.value2, produce.id),
        (refuse_reason::PREREQUISITE, apocalypse as i32)
    );
    let harvest = find(EVENT_COMMANDED, miner, 26);
    assert_ne!(harvest.cell, 0, "{harvest:?}");
    assert_eq!(harvest.id, command_issuer::SIM_MODULE);
    let enter = find(EVENT_COMMANDED, conscript, 25);
    assert_eq!(enter.other, transport as i64);
    assert_eq!(enter.id, command_issuer::SIM_MODULE);
    assert_ne!(moved.value2, harvest.value2, "each order its own serial");
    let take = find(EVENT_ORDER_REFUSED, 0, 27);
    assert_eq!(take.value2, refuse_reason::NOT_READY);
    let suspend = find(EVENT_ORDER_REFUSED, 0, 10);
    assert_eq!((suspend.value2, suspend.id), (refuse_reason::OTHER, -1));
}

/// An open ground cell near `(x + dx, y + dy)`: walkable and empty.
fn open_cell(scene: &HeadlessScenario, (x, y): (u16, u16), dx: i32, dy: i32) -> (u16, u16) {
    let sim = scene.sim();
    (0..49)
        .filter_map(|n| {
            let cx = u16::try_from(i32::from(x) + dx + n % 7 - 3).ok()?;
            let cy = u16::try_from(i32::from(y) + dy + n / 7 - 3).ok()?;
            let walkable = sim.path_grid().is_some_and(|grid| grid.is_walkable(cx, cy));
            let empty = sim.occupancy().get(cx, cy).is_none_or(|cell| {
                cell.is_empty_on(crate::sim::movement::locomotor::MovementLayer::Ground)
            });
            (walkable && empty).then_some((cx, cy))
        })
        .min_by_key(|&(cx, cy)| {
            (i32::from(cx) - i32::from(x) - dx).abs() + (i32::from(cy) - i32::from(y) - dy).abs()
        })
        .expect("an open cell near the waypoint")
}

/// The scene, the house reference, the tank and waypoints A, B, C.
type PlannedPatrol = (HeadlessScenario, i64, u64, [(u16, u16); 3]);

/// A battle whose computer house a map module drives: it claims every
/// domain of the house (so its native AI leaves the tank alone), and the
/// module plans a path for a new tank of the house in its first frame:
/// waypoints A, B and C (Move), a connect back to A, and the commit.
fn planned_patrol() -> Option<PlannedPatrol> {
    let mut scene = scenario_with_computer()?;
    let (house, tank, start) = spawn_for_computer(&mut scene, "MTNK");
    let a = open_cell(&scene, start, 7, 0);
    let b = open_cell(&scene, start, 7, 7);
    let c = open_cell(&scene, start, 0, 7);
    let orders = [
        order(28, cell_ref(a.0, a.1), 0, &[tank]),
        order(28, cell_ref(b.0, b.1), 0, &[tank]),
        order(28, cell_ref(c.0, c.1), 0, &[tank]),
        // A click on the path's last waypoint closes no loop.
        order(29, cell_ref(c.0, c.1), 0, &[tank]),
        order(29, cell_ref(a.0, a.1), 0, &[tank]),
        order(30, 0, 0, &[]),
    ];
    let computer = house_ref(house);
    let module = module(computer, &[tank], &orders);
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scene.runtime;
    let name = sim
        .interner()
        .resolve(sim.houses().order()[house])
        .to_string();
    assert_eq!(
        sim.claim_for_test(&name, vera20k_wasm_ext::DOMAIN_ALL as u8, &resources.rules),
        vera20k_wasm_ext::Status::Ok
    );
    sim.install_ext_module(&resources.rules, ModuleSource::Map, &module)
        .expect("module installs");
    Some((scene, computer, tank, [a, b, c]))
}

/// The waypoints (indices into `points`) a unit comes within a cell of, in
/// order, over at most `frames` frames or until `count` are seen.
fn visits(
    scene: &mut HeadlessScenario,
    unit: u64,
    points: &[(u16, u16)],
    frames: u32,
    count: usize,
) -> Vec<usize> {
    let mut seen: Vec<usize> = Vec::new();
    for _ in 0..frames {
        scene.tick();
        let entity = scene.sim().entities().get(unit).expect("the unit lives");
        let at = (entity.position.rx(), entity.position.ry());
        let near = points.iter().position(|&(x, y)| {
            (i32::from(x) - i32::from(at.0)).abs() <= 1
                && (i32::from(y) - i32::from(at.1)).abs() <= 1
        });
        if let Some(index) = near
            && seen.last() != Some(&index)
        {
            seen.push(index);
            if seen.len() >= count {
                break;
            }
        }
    }
    seen
}

/// A module plans a looping path as the house's player would in Planning
/// Mode (waypoints A, B, C, a click on C, which is refused as the path's
/// last waypoint, then a click back on A, then leaving Planning Mode): the
/// tank drives A, B, C and round again, and each planning order raises
/// `Commanded` or `OrderRefused` with its command number and waypoint.
#[test]
#[ignore = "slow; CI runs it"]
fn a_module_planned_path_runs_its_waypoints_in_order_and_loops() {
    let Some((mut scene, _, tank, [a, b, c])) = planned_patrol() else {
        return;
    };
    // The frame that issues the orders.
    scene.tick();
    let m = memory(&scene);
    let issued: Vec<i32> = (0..6).map(|i| i32_at(&m, 256 + 4 * i)).collect();
    assert_eq!(issued, [0; 6], "every order queues");
    let seen = visits(&mut scene, tank, &[a, b, c], 6000, 7);
    assert_eq!(seen, [0, 1, 2, 0, 1, 2, 0], "the path's legs, twice round");
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
    let got = records(&scene);
    let commanded: Vec<(i64, i64)> = got
        .iter()
        .filter(|r| r.kind == EVENT_COMMANDED && r.subject == tank as i64)
        .map(|r| (r.value, r.cell))
        .collect();
    assert_eq!(
        commanded,
        [
            (28, cell_ref(a.0, a.1)),
            (28, cell_ref(b.0, b.1)),
            (28, cell_ref(c.0, c.1)),
            (29, cell_ref(a.0, a.1)),
        ],
        "one Commanded per planning order, none for the path's own legs: {got:?}"
    );
    let serials: std::collections::BTreeSet<i64> = got
        .iter()
        .filter(|r| r.kind == EVENT_COMMANDED)
        .map(|r| r.value2)
        .collect();
    assert_eq!(serials.len(), 4, "each order its own serial");
    let refused: Vec<(i64, i64, i64, i64)> = got
        .iter()
        .filter(|r| r.kind == EVENT_ORDER_REFUSED)
        .map(|r| (r.subject, r.value, r.cell, r.value2))
        .collect();
    assert_eq!(
        refused,
        [(tank as i64, 29, cell_ref(c.0, c.1), refuse_reason::OTHER)],
        "{got:?}"
    );
}

/// The same planned path plays the same on every run: two runs keep equal
/// state hashes each frame, and so do two runs resumed from one save made
/// while the planning orders wait for their command step. A resumed run
/// drives the path as the live run does.
#[test]
#[ignore = "slow; CI runs it"]
fn a_module_planned_path_plays_alike_on_every_run_and_after_a_save() {
    // Four loaded matches and two save loads: more than libtest's stack.
    crate::test_fixture::on_game_stack(plays_alike_on_every_run_and_after_a_save);
}

fn plays_alike_on_every_run_and_after_a_save() {
    use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};
    let Some((mut live, _, tank, points)) = planned_patrol() else {
        return;
    };
    let (mut twin, ..) = planned_patrol().expect("second load");
    // The frame that issues the orders; they wait in the module's slot.
    live.tick();
    twin.tick();
    assert_eq!(live.sim().state_hash(), twin.sim().state_hash());
    let bytes = GameSnapshot::save_validated(
        live.sim(),
        0,
        live.runtime.resources.rules.simulation_config_hash(),
        "planning orders queued",
        0,
    );
    let resume = || {
        let mut resumed = scenario_with_computer().expect("another load");
        let mut snapshot = GameSnapshot::load(&bytes).expect("save loads");
        crate::headless_scenario::attach_snapshot_drivers(&mut snapshot);
        let (restored, _) = snapshot
            .restore_player_world(
                crate::sim::world::SnapshotProcessState::Live(live.sim()),
                &resumed.runtime.resources.rules,
                resumed.sim().resolved_terrain().expect("terrain").clone(),
                *resumed.sim().terrain_speed_config(),
                PlayerSaveCells::FixtureBaseline,
            )
            .expect("player world restores");
        resumed.runtime.simulation = restored;
        resumed
    };
    let mut resumed = resume();
    let mut resumed_twin = resume();
    assert_eq!(
        resumed.sim().state_hash(),
        resumed_twin.sim().state_hash(),
        "at the load"
    );
    // The load itself re-registers planning tokens and seat sight, so the
    // resumed runs compare with the live one by what the tank does.
    let drive = |scene: &HeadlessScenario| {
        let sim = scene.sim();
        let entity = sim.entities().get(tank).expect("the tank lives");
        (
            (entity.position.rx(), entity.position.ry()),
            sim.entities().mission(tank).map(|m| m.current()),
            sim.houses()
                .order()
                .iter()
                .flat_map(|&house| sim.planning_paths(house))
                .map(|path| (path.actor_id, path.cells, path.loop_start))
                .collect::<Vec<_>>(),
        )
    };
    let mut seen: Vec<usize> = Vec::new();
    for frame in 1..=2000 {
        live.tick();
        twin.tick();
        resumed.tick();
        resumed_twin.tick();
        assert_eq!(
            twin.sim().state_hash(),
            live.sim().state_hash(),
            "the twin run at frame {frame}"
        );
        assert_eq!(
            resumed_twin.sim().state_hash(),
            resumed.sim().state_hash(),
            "the resumed runs at frame {frame}"
        );
        let now = drive(&live);
        assert_eq!(drive(&resumed), now, "the resumed run at frame {frame}");
        if let Some(index) = points.iter().position(|&p| p == now.0)
            && seen.last() != Some(&index)
        {
            seen.push(index);
        }
    }
    assert!(seen.len() >= 3, "the tank drove its path: {seen:?}");
}

/// A neutral `kind` building on flat, walkable, empty ground 4 to 12 cells
/// from `near`, clear of `avoid` by 4 cells.
fn neutral_building_near(
    scene: &mut HeadlessScenario,
    kind: &str,
    near: (u16, u16),
    avoid: Option<u64>,
) -> u64 {
    let rules = &scene.runtime.resources.rules;
    let sim = &mut scene.runtime.simulation;
    let avoid = avoid
        .and_then(|id| sim.entities().get(id))
        .map(|building| (building.position.rx(), building.position.ry()));
    for n in 0..625_i32 {
        let (Ok(x), Ok(y)) = (
            u16::try_from(i32::from(near.0) + n % 25 - 12),
            u16::try_from(i32::from(near.1) + n / 25 - 12),
        ) else {
            continue;
        };
        if x.abs_diff(near.0).max(y.abs_diff(near.1)) < 4
            || avoid.is_some_and(|(ax, ay)| ax.abs_diff(x).max(ay.abs_diff(y)) < 5)
        {
            continue;
        }
        let level = terrain_cell_level(sim.resolved_terrain(), x, y);
        let clear = (x.saturating_sub(1)..=x + 3).all(|cx| {
            (y.saturating_sub(1)..=y + 3).all(|cy| {
                terrain_cell_level(sim.resolved_terrain(), cx, cy) == level
                    && sim
                        .path_grid()
                        .is_some_and(|grid| grid.is_walkable_for_infantry(cx, cy))
                    && sim.occupancy().get(cx, cy).is_none_or(|cell| {
                        cell.is_empty_on(crate::sim::movement::locomotor::MovementLayer::Ground)
                    })
            })
        });
        if clear && let Some(id) = sim.spawn_object(kind, "Neutral", x, y, 0, rules) {
            return id;
        }
    }
    panic!("no ground for {kind} near {near:?}");
}

/// A computer house a module drives, every domain claimed as a bot seat's
/// are: its `CaptureBuilding` order walks a Soviet engineer into a neutral
/// oil derrick, which the house then owns, and its `PlantC4` order walks
/// Tanya into a neutral power plant, which the charge destroys. Both orders
/// head for the building with no target, which the computer arm of
/// `Mission_Capture` (`0x004D4C14..0x004D4C6B`) must not turn into Hunt.
#[test]
#[ignore = "slow; CI runs it"]
fn a_driven_house_captures_and_plants_c4_by_order() {
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let (house, engineer, at) = spawn_for_computer(&mut scene, "SENGINEER");
    let (_, tanya, _) = spawn_for_computer(&mut scene, "TANY");
    let derrick = neutral_building_near(&mut scene, "CAOILD", at, None);
    let plant = neutral_building_near(&mut scene, "GAPOWR", at, Some(derrick));
    let owner = scene.sim().houses().order()[house];
    let name = scene.sim().interner().resolve(owner).to_owned();
    {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scene.runtime;
        assert_eq!(
            sim.claim_for_test(&name, vera20k_wasm_ext::DOMAIN_ALL as u8, &resources.rules),
            vera20k_wasm_ext::Status::Ok
        );
        sim.resolve_type_handles(&resources.rules);
    }
    let orders = [
        order(17, derrick as i64, 0, &[engineer]),
        order(18, plant as i64, 0, &[tanya]),
    ];
    let module = module(house_ref(house), &[engineer, tanya], &orders);
    scene
        .runtime
        .simulation
        .install_ext_module(&scene.runtime.resources.rules, ModuleSource::Map, &module)
        .expect("module installs");
    let hunt = crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Hunt);
    let mut hunted = Vec::new();
    let (mut captured, mut destroyed) = (false, false);
    for _ in 0..1800 {
        scene.tick();
        let sim = scene.sim();
        for id in [engineer, tanya] {
            if sim
                .entities()
                .mission(id)
                .is_some_and(|mission| mission.current() == hunt || mission.queued() == hunt)
                && !hunted.contains(&id)
            {
                hunted.push(id);
            }
        }
        captured = sim.entities().get(derrick).map(|building| building.owner()) == Some(owner);
        destroyed = sim
            .entities()
            .health(plant)
            .is_none_or(|health| health.current() <= 0);
        if captured && destroyed {
            break;
        }
    }
    let m = memory(&scene);
    let issued: Vec<i32> = (0..orders.len()).map(|i| i32_at(&m, 256 + 4 * i)).collect();
    assert_eq!(issued, [0; 2], "both orders queue");
    assert!(hunted.is_empty(), "sent hunting: {hunted:?}");
    assert!(captured, "the engineer captures the derrick");
    assert!(destroyed, "Tanya's charge destroys the power plant");
}
