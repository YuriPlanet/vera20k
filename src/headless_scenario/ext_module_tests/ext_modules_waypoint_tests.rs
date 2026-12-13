//! Waypoints as places (RFC 0001 0.4.2) on the retail Battle against one
//! computer house: a waypoint reference reads its cell through `Cell` and
//! centres a `find` area, and the cell property `Waypoint` reads one index
//! of the waypoint table instead of trying every waypoint slot.

use super::SimExtModulesExt;
use super::tests::{install, mem_i32, mem_i64, prop, query_wat, scenario_with_computer};
use super::{ModuleSource, REF_KIND_SHIFT, REF_WAYPOINT, cell_ref};
use crate::headless_scenario::HeadlessScenario;
use vera20k_wasm_ext::Status;

/// Waypoint `number`'s reference (appendix "References", kind 3).
const fn waypoint_ref(number: i64) -> i64 {
    (REF_WAYPOINT << REF_KIND_SHIFT) | number
}

/// The Battle's start waypoints that hold the computer's start (an object
/// of its stands there) and one that holds none.
fn starts(scene: &HeadlessScenario) -> (i64, (u16, u16), i64) {
    let sim = scene.sim();
    let computer = sim
        .houses()
        .order()
        .iter()
        .copied()
        .find(|id| !sim.houses()[id].is_human() && sim.houses()[id].base_center().is_some())
        .expect("a computer house");
    let within = |cell: (u16, u16), owner, cells: i32| {
        sim.entities().iter_sorted().any(|(id, e)| {
            e.owner() == owner
                && sim.entities().is_object_alive(id)
                && (i32::from(e.position.rx()) - i32::from(cell.0)).abs() <= cells
                && (i32::from(e.position.ry()) - i32::from(cell.1)).abs() <= cells
        })
    };
    let mut held = None;
    let mut empty = None;
    for number in 0..8 {
        if !sim.session().waypoint_is_valid(number) {
            continue;
        }
        let (x, y) = sim.session().waypoint_cell(number).expect("a valid slot");
        let cell = (x as u16, y as u16);
        let anyone = sim
            .houses()
            .order()
            .iter()
            .any(|&owner| within(cell, owner, 4));
        if within(cell, computer, 2) {
            held.get_or_insert((i64::from(number), cell));
        } else if !anyone {
            empty.get_or_insert(i64::from(number));
        }
    }
    let (number, cell) = held.expect("the computer starts on a start waypoint");
    (number, cell, empty.expect("an unused start"))
}

/// `get(waypoint, Cell)` is the waypoint's cell; an unset waypoint is
/// `NotFound`. A `find` around the computer's start waypoint finds its
/// objects there, around an unused start none, around an unset waypoint
/// it answers `NotFound`; cells around a waypoint read their `Waypoint`.
#[test]
#[ignore = "slow; CI runs it"]
fn a_waypoint_names_a_place_to_read_and_search() {
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let (start, cell, empty) = starts(&scene);
    let unset = waypoint_ref(17_000);
    let cell_prop = prop("Cell");
    // Statuses at 0, 4 and 8, values at 16 and 24; find statuses at
    // 256 + 4q, results at 64 + 16q, references at 4096 + 512q.
    let mut body = format!(
        "(i32.store (i32.const 0) (call $get (i64.const {}) (i32.const {cell_prop}) (i32.const 16)))\n\
         (i32.store (i32.const 4) (call $get (i64.const {unset}) (i32.const {cell_prop}) (i32.const 24)))\n",
        waypoint_ref(start)
    );
    let queries = [
        (waypoint_ref(start), 0, 3 * 256, vec![]),
        (waypoint_ref(empty), 0, 3 * 256, vec![]),
        (unset, 0, 3 * 256, vec![]),
        (waypoint_ref(start), 2, 0, vec![("Waypoint", start)]),
    ];
    for (q, (centre, scope, radius, clauses)) in queries.iter().enumerate() {
        let at = 1024 + q as u32 * 256;
        body += &query_wat(at, *scope, Some(*centre), 0, 0, clauses);
        // query_wat sets a cell area; give it this centre and radius.
        body += &format!(
            "(i32.store (i32.const {}) (i32.const 1))\n(i64.store (i32.const {}) (i64.const {centre}))\n(i32.store (i32.const {}) (i32.const {radius}))\n",
            at + 4,
            at + 8,
            at + 16,
        );
        body += &format!(
            "(i32.store (i32.const {}) (call $find (i32.const {at}) (i32.const {}) (i32.const {}) (i32.const 64) (i32.const {})))\n",
            256 + q * 4,
            64 + 16 * clauses.len(),
            4096 + q * 512,
            64 + q * 16
        );
    }
    let module = wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
  (import "vera:sim@1.0" "find" (func $find (param i32 i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_scenario_start")
    {body}))"#
    ))
    .expect("test module parses");
    install(&mut scene, ModuleSource::Map, &module);
    scene.tick();
    let log = scene.runtime.simulation.ext_modules_mut().take_log();
    assert_eq!(scene.sim().ext_modules().status()[0].1, None, "{log:?}");
    assert_eq!(mem_i32(&scene, 0, 0), Status::Ok as i32);
    assert_eq!(mem_i64(&scene, 0, 16), cell_ref(cell.0, cell.1));
    assert_eq!(mem_i32(&scene, 0, 4), Status::NotFound as i32);
    let statuses: Vec<i32> = (0..4).map(|q| mem_i32(&scene, 0, 256 + q * 4)).collect();
    assert_eq!(
        statuses,
        [
            Status::Ok as i32,
            Status::Ok as i32,
            Status::NotFound as i32,
            Status::Ok as i32
        ]
    );
    let counts: Vec<i32> = (0..4).map(|q| mem_i32(&scene, 0, 64 + q * 16)).collect();
    assert!(counts[0] > 0, "the computer's start holds its objects");
    assert_eq!(counts[1..3], [0, 0]);
    assert_eq!(counts[3], 1, "the start waypoint's own cell");
    assert_eq!(mem_i64(&scene, 0, 4096 + 3 * 512), cell_ref(cell.0, cell.1));
}

/// The cell property `Waypoint` answers as trying every waypoint slot
/// (the lowest defined waypoint on the cell, -1 for none) on every cell of
/// the map, from one index lookup per cell. The two timings are printed.
#[test]
#[ignore = "slow; CI runs it"]
fn the_waypoint_property_reads_the_index() {
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let module = wat::parse_str(r#"(module (memory (export "memory") 1))"#).expect("parses");
    install(&mut scene, ModuleSource::Map, &module);
    let (width, height) = {
        let terrain = scene.sim().resolved_terrain().expect("terrain");
        (terrain.width(), terrain.height())
    };
    let session = scene.sim().session().clone();
    let started = std::time::Instant::now();
    let mut expected = std::collections::BTreeMap::new();
    for number in 0..crate::map::waypoints::WAYPOINT_SLOT_COUNT as i32 {
        if session.waypoint_is_valid(number) {
            let cell = session.waypoint_cell(number).expect("a slot");
            expected.entry(cell).or_insert(i64::from(number));
        }
    }
    let slots = started.elapsed();
    assert!(expected.len() >= 4, "the map sets its starts");
    let waypoint = prop("Waypoint");
    let runtime = &mut scene.runtime;
    let started = std::time::Instant::now();
    let read =
        runtime
            .simulation
            .with_module_host(&runtime.resources.rules, ModuleSource::Map, |host| {
                let reader = host.reader();
                let mut cells = Vec::new();
                for y in 0..height {
                    for x in 0..width {
                        let (value, status) =
                            reader.read(cell_ref(x, y), waypoint).expect("a valid read");
                        if status == Status::Ok {
                            cells.push(((x as i16, y as i16), value));
                        }
                    }
                }
                cells
            });
    let indexed = started.elapsed();
    assert!(read.len() > 1000, "the map's cells read");
    for (cell, value) in read {
        assert_eq!(
            value,
            expected.get(&cell).copied().unwrap_or(-1),
            "{cell:?}"
        );
    }
    println!(
        "Waypoint over {width}x{height} cells: index {indexed:?}; \
         one pass of the {} waypoint slots {slots:?}, which the old read made on every cell",
        crate::map::waypoints::WAYPOINT_SLOT_COUNT
    );
}

/// The index keeps the lowest waypoint of a cell, never answers the empty
/// cell (0, 0), and installing a new table replaces it.
#[test]
#[ignore = "slow; CI runs it"]
fn the_waypoint_index_follows_the_installed_table() {
    use crate::map::waypoints::Waypoint;
    let Some(scene) = scenario_with_computer() else {
        return;
    };
    let mut session = scene.sim().session().clone();
    let table = |entries: &[(u32, u16, u16)]| {
        entries
            .iter()
            .map(|&(index, rx, ry)| (index, Waypoint { index, rx, ry }))
            .collect::<std::collections::HashMap<_, _>>()
    };
    session.install_waypoints(&table(&[(5, 40, 41), (3, 40, 41), (9, 0, 0), (7, 12, 13)]));
    assert_eq!(session.waypoint_at((40, 41)), Some(3));
    assert_eq!(session.waypoint_at((12, 13)), Some(7));
    assert_eq!(session.waypoint_at((0, 0)), None);
    session.install_waypoints(&table(&[(2, 12, 13)]));
    assert_eq!(session.waypoint_at((40, 41)), None);
    assert_eq!(session.waypoint_at((12, 13)), Some(2));
}
