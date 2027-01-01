//! Bridges for Wasm modules (RFC 0001 0.6.0): the object property
//! `OnBridge`, the cell property `BridgeDeck`, and stock event 31
//! (`BridgeDestroyed`) on a bound cell.

use vera20k_wasm_ext::Status;
use vera20k_wasm_ext::triggers::ACTION_MODULE;

use super::tests::{install, mem_i32, prop};
use super::{ExtModulesSlotExt, ModuleSource, SimExtModulesExt, cell_ref};
use crate::headless_scenario::HeadlessScenario;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::world::bridge_orchestrator::BridgeDamageDrivers;
use crate::sim::world::{FrameEffects, Simulation, TickLane};

/// Stock event 31 and the module action's key.
const BRIDGE_DESTROYED: i32 = 31;
const KEY: i32 = 7;

/// A property of `reference` as a map module reads it.
fn read(sim: &mut Simulation, rules: &RuleSet, reference: i64, name: &str) -> (i64, Status) {
    sim.with_module_host(rules, ModuleSource::Map, |host| {
        host.reader().read(reference, prop(name))
    })
    .expect("a valid read")
}

fn deck(sim: &mut Simulation, rules: &RuleSet, (x, y): (u16, u16)) -> i64 {
    let (value, status) = read(sim, rules, cell_ref(x, y), "BridgeDeck");
    assert_eq!(status, Status::Ok, "BridgeDeck at ({x}, {y})");
    value
}

/// `BridgeDeck` answers each kind of bridge from its own owner: a high
/// bridge's structural bit, a low bridge's overlay band short of its
/// collapsed caps. The two families of low bridge both read 2.
#[test]
fn bridge_deck_reads_high_and_low_bridges() {
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::rules::ini_parser::IniFile;

    let rules = RuleSet::from_ini(&IniFile::from_str("")).expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let (high, low) = ((5, 5), (9, 9));
    assert_eq!(deck(&mut sim, &rules, high), 0, "plain ground");
    assert_eq!(deck(&mut sim, &rules, low), 0, "plain ground");

    // A high bridge: the structural bit the bridge stamp sets and a
    // collapse clears.
    let structural = |sim: &mut Simulation, set: bool| {
        let cell = sim
            .resolved_terrain_mut_for_test()
            .as_mut()
            .and_then(|terrain| terrain.cell_mut_for_test(high.0, high.1))
            .expect("arena cell");
        if set {
            cell.bridge_facts.raw_flags |= BRIDGE_FLAG_STRUCTURAL;
        } else {
            cell.bridge_facts.raw_flags &= !BRIDGE_FLAG_STRUCTURAL;
        }
    };
    structural(&mut sim, true);
    assert_eq!(deck(&mut sim, &rules, high), 1, "a standing high deck");
    structural(&mut sim, false);
    assert_eq!(deck(&mut sim, &rules, high), 0, "a fallen high deck");

    // Low bridges: wooden LOBRDG (74..99, caps 100 and 101) and concrete
    // LOBRDB (205..230, caps 231 and 232).
    for (overlay, expected) in [
        (74, 2),
        (99, 2),
        (100, 0),
        (101, 0),
        (205, 2),
        (230, 2),
        (231, 0),
        (232, 0),
        // A low bridge's end piece and a high bridge's overlay are no
        // standing low deck.
        (122, 0),
        (24, 0),
    ] {
        sim.overlay_cell_mut_for_test(low.0, low.1).overlay_id = Some(overlay);
        assert_eq!(deck(&mut sim, &rules, low), expected, "overlay {overlay}");
    }
    // The high deck takes precedence over an overlay in the same cell.
    sim.overlay_cell_mut_for_test(high.0, high.1).overlay_id = Some(74);
    assert_eq!(deck(&mut sim, &rules, high), 2);
    structural(&mut sim, true);
    assert_eq!(deck(&mut sim, &rules, high), 1);
    assert!(super::has_kind(
        &rules,
        vera20k_wasm_ext::TABLE_PROPERTY,
        prop("BridgeDeck")
    ));
    assert!(super::has_kind(
        &rules,
        vera20k_wasm_ext::TABLE_PROPERTY,
        prop("OnBridge")
    ));
}

/// `OnBridge` answers the object's own on-bridge bit (`Object+0x8C`), set
/// on a high bridge's deck, and nothing else.
#[test]
fn on_bridge_reads_the_object_bit() {
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::game_entity::GameEntity;

    let rules = RuleSet::from_ini(&IniFile::from_str("")).expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let owner = sim.interner().get("Americans").expect("arena house");
    let kind = sim.intern("MTNK");
    for on_bridge in [false, true] {
        let id = if on_bridge { 41 } else { 40 };
        let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
            id,
            6,
            6,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(300),
            kind,
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        hot.status_mut_for_test().set_on_bridge_for_test(on_bridge);
        sim.entities_mut_for_test()
            .insert_with_hot_for_test(entity, hot);
        let (value, status) = read(&mut sim, &rules, id as i64, "OnBridge");
        assert_eq!(status, Status::Ok);
        assert_eq!(value, i64::from(on_bridge), "on_bridge {on_bridge}");
    }
}

/// XMP02T2's high bridge: an east-west span over x 102..109, y 92..95,
/// whose middle (x 104..107) the map starts collapsed, with a bridge hut on
/// either bank. The map as a scenario, with no opponent to defeat, so the
/// match goes on (a match that has ended delivers no records).
const MAP: &str = "XMP02T2.MAP";
const SPAN_X: std::ops::RangeInclusive<u16> = 102..=109;
const SPAN_Y: std::ops::RangeInclusive<u16> = 92..=95;
const GAP: (u16, u16) = (105, 93);
const WEST_HUT: (u16, u16) = (99, 96);
/// The house the test's units play for.
const OWNER: &str = "Player";

fn scenario() -> Option<HeadlessScenario> {
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    Some(crate::headless_scenario::load(&retail, MAP, 0x0B21).expect("retail scenario loads"))
}

/// A trigger definition: event 31 and one `Module` action.
fn bridge_trigger() -> Vec<u8> {
    let i32s = |values: &[i32]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let mut out = 0i64.to_le_bytes().to_vec();
    out.extend(i32s(&[2, 7, 0, -1, 1, 1]));
    out.extend(i32s(&[BRIDGE_DESTROYED, 0, 0, -1]));
    out.extend(0i64.to_le_bytes());
    out.extend(i32s(&[0, 0]));
    out.extend(i32s(&[ACTION_MODULE, 0, KEY, 0, 0, 0]));
    out.extend(0i64.to_le_bytes());
    out.extend([0; 72 - 24]);
    out
}

/// A module that binds one event-31 trigger to each of `cells` (statuses
/// OR-ed at 72, create's at 76) and keeps every record it gets at 8192,
/// counting them at 80.
fn bridge_module(cells: &[(u16, u16)]) -> Vec<u8> {
    let def = bridge_trigger();
    let bytes = def.iter().map(|b| format!("\\{b:02x}")).collect::<String>();
    let binds = cells
        .iter()
        .map(|&(x, y)| {
            format!(
                "(i32.store (i32.const 72) (i32.or (i32.load (i32.const 72)) \
                 (call $bind (i64.load (i32.const 64)) (i64.const {}))))\n",
                cell_ref(x, y)
            )
        })
        .collect::<String>();
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "trigger_create" (func $create (param i32 i32 i32) (result i32)))
  (import "vera:sim@1.0" "trigger_bind" (func $bind (param i64 i64) (result i32)))
  (@custom "vera.delivery" "\01\00\04\00\00\80\03\00\00")
  (memory (export "memory") 1)
  (data (i32.const 2048) "{bytes}")
  (func (export "on_scenario_start")
    (i32.store (i32.const 76) (call $create (i32.const 2048) (i32.const {len}) (i32.const 64)))
    {binds})
  (func (export "on_events") (param $ptr i32) (param $count i32)
    (local $n i32)
    (local.set $n (i32.load (i32.const 80)))
    (if (i32.le_u (i32.add (local.get $n) (local.get $count)) (i32.const 64))
      (then (memory.copy
        (i32.add (i32.const 8192) (i32.mul (local.get $n) (i32.const 120)))
        (local.get $ptr)
        (i32.mul (local.get $count) (i32.const 120)))))
    (i32.store (i32.const 80) (i32.add (local.get $n) (local.get $count)))))"#,
        len = def.len(),
    ))
    .expect("test module parses")
}

/// The records the module kept: (kind, holder, cell).
fn records(scene: &HeadlessScenario) -> Vec<(i32, i64, i64)> {
    let memory = scene.sim().ext_modules().slot_memory_for_test(0);
    let count = mem_i32(scene, 0, 80).clamp(0, 64) as usize;
    (0..count)
        .map(|n| {
            let record = &memory[8192 + n * 120..8192 + (n + 1) * 120];
            let i32_at = |at: usize| i32::from_le_bytes(record[at..at + 4].try_into().unwrap());
            let i64_at = |at: usize| i64::from_le_bytes(record[at..at + 8].try_into().unwrap());
            (i32_at(4), i64_at(16), i64_at(64))
        })
        .collect()
}

fn step(scene: &mut HeadlessScenario, commands: &[CommandEnvelope]) {
    scene
        .runtime
        .advance_frame(
            commands,
            crate::headless_scenario::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .expect("the frame advances");
}

/// The player's `kind` on the first cell around `around` (ring by ring)
/// that takes it and has no bridge deck.
fn spawn(scene: &mut HeadlessScenario, kind: &str, around: (u16, u16)) -> u64 {
    for radius in 0..4i32 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) != radius {
                    continue;
                }
                let cell = (
                    (i32::from(around.0) + dx) as u16,
                    (i32::from(around.1) + dy) as u16,
                );
                let (sim, rules) = sim_rules(scene);
                if read(sim, rules, cell_ref(cell.0, cell.1), "BridgeDeck") != (0, Status::Ok) {
                    continue;
                }
                if let Some(id) = sim.spawn_object(kind, OWNER, cell.0, cell.1, 0, rules) {
                    sim.resolve_type_handles(rules);
                    return id;
                }
            }
        }
    }
    panic!("no room for {kind} around {around:?}");
}

fn order(scene: &HeadlessScenario, command: Command) -> CommandEnvelope {
    let owner = scene.sim().interner().get(OWNER).expect("the units' house");
    CommandEnvelope::new(owner, scene.sim().session().tick(), command)
}

fn sim_rules(scene: &mut HeadlessScenario) -> (&mut Simulation, &RuleSet) {
    let runtime = &mut scene.runtime;
    (&mut runtime.simulation, &runtime.resources.rules)
}

fn cell_of(scene: &HeadlessScenario, id: u64) -> (u16, u16) {
    let entity = scene.sim().entities().get(id).expect("the object");
    (entity.position.rx(), entity.position.ry())
}

/// On XMP02T2's high bridge, whose middle starts collapsed, a module reads
/// what the bridge does. Its trigger is bound to every cell of the span.
/// - An engineer in the west hut repairs the middle: those cells'
///   `BridgeDeck` goes from 0 to 1, and the repair raises no event 31.
/// - A tank crossing the bridge reads `OnBridge` 1 on the deck and 0 on
///   either bank.
/// - Blasts over the middle drop it: those cells' `BridgeDeck` goes from 1
///   to 0, and the trigger gets event 31 once on each bound cell of the
///   span the collapse walks, fallen or not, each record holding its cell.
#[test]
#[ignore = "slow; CI runs it"]
fn a_module_reads_a_bridge_repair_crossing_and_fall() {
    let Some(mut scene) = scenario() else {
        return;
    };
    let span: Vec<(u16, u16)> = SPAN_Y.flat_map(|y| SPAN_X.map(move |x| (x, y))).collect();
    let standing = |scene: &mut HeadlessScenario| -> Vec<(u16, u16)> {
        let (sim, rules) = sim_rules(scene);
        span.iter()
            .copied()
            .filter(|&cell| deck(sim, rules, cell) == 1)
            .collect()
    };
    let at_start = standing(&mut scene);
    assert!(
        at_start.contains(&(102, 93)),
        "the bridge ends stand: {at_start:?}"
    );
    assert!(!at_start.contains(&GAP), "the middle starts collapsed");
    install(&mut scene, ModuleSource::Map, &bridge_module(&span));
    scene.tick();
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
    assert_eq!(
        [mem_i32(&scene, 0, 72), mem_i32(&scene, 0, 76)],
        [0, 0],
        "create and bind answer Ok"
    );
    let hut = scene
        .sim()
        .entities()
        .iter_sorted()
        .find_map(|(id, e)| {
            (scene.sim().resolve(e.type_ref()) == "CABHUT"
                && (e.position.rx(), e.position.ry()) == WEST_HUT)
                .then_some(id)
        })
        .expect("the west bridge hut");

    // An engineer repairs the middle.
    let engineer = spawn(&mut scene, "ENGINEER", (WEST_HUT.0 - 1, WEST_HUT.1));
    let repair = order(
        &scene,
        Command::CaptureBuilding {
            engineer_id: engineer,
            target_building_id: hut,
        },
    );
    step(&mut scene, &[repair]);
    let mut repaired = false;
    for _ in 0..600 {
        scene.tick();
        let (sim, rules) = sim_rules(&mut scene);
        if deck(sim, rules, GAP) == 1 {
            repaired = true;
            break;
        }
    }
    assert!(repaired, "the engineer repaired the middle");
    for _ in 0..4 {
        scene.tick();
    }
    assert_eq!(standing(&mut scene), span, "the whole span stands");
    assert_eq!(records(&scene), [], "a repair raises no event 31");

    // A tank crosses from the west bank to the east bank.
    let tank = spawn(&mut scene, "MTNK", (100, 94));
    let move_order = order(
        &scene,
        Command::Move {
            entity_id: tank,
            target_rx: 112,
            target_ry: 94,
        },
    );
    {
        let (sim, rules) = sim_rules(&mut scene);
        assert_eq!(read(sim, rules, tank as i64, "OnBridge"), (0, Status::Ok));
    }
    step(&mut scene, &[move_order]);
    let mut on_deck = 0;
    let mut crossed = false;
    for _ in 0..600 {
        let cell = cell_of(&scene, tank);
        let (sim, rules) = sim_rules(&mut scene);
        let (on_bridge, status) = read(sim, rules, tank as i64, "OnBridge");
        assert_eq!(status, Status::Ok);
        assert_eq!(on_bridge, i64::from(sim.entities().on_bridge(tank)));
        if on_bridge == 1 {
            assert_eq!(deck(sim, rules, cell), 1, "on the bridge at {cell:?}");
            on_deck += 1;
        }
        if on_deck > 0 && cell.0 > *SPAN_X.end() && on_bridge == 0 {
            crossed = true;
            break;
        }
        scene.tick();
    }
    assert!(on_deck > 0, "the tank read OnBridge 1 on the deck");
    assert!(crossed, "the tank reached the east bank, off the bridge");

    // Explosions over the middle drop the span: ApplyDamageToCell, the
    // receiver a blast over a bridge cell calls, until a cell falls.
    let mut fell = false;
    for _ in 0..16 {
        {
            let (sim, rules) = sim_rules(&mut scene);
            let mut drivers = BridgeDamageDrivers {
                sim,
                rules,
                collapsed: false,
                frame_effects: FrameEffects::default(),
            };
            drivers.apply_damage_to_cell((GAP.0 as i16, GAP.1 as i16));
        }
        if standing(&mut scene).len() < span.len() {
            fell = true;
            break;
        }
        scene.tick();
    }
    assert!(fell, "the blasts dropped the span");
    assert!(
        scene.sim().session().outcome_request().is_none(),
        "the match goes on"
    );
    // The collapse spreads over a few frames; wait until it settles. The
    // records reach `on_events` in a later module phase.
    let mut after = standing(&mut scene);
    let mut still = 0;
    for _ in 0..600 {
        scene.tick();
        let now = standing(&mut scene);
        still = if now == after { still + 1 } else { 0 };
        after = now;
        if still == 30 {
            break;
        }
    }
    assert_eq!(still, 30, "the collapse settled");
    let fallen: Vec<_> = span.iter().filter(|cell| !after.contains(cell)).collect();
    let got = records(&scene);
    assert!(
        !fallen.is_empty() && fallen.len() < span.len(),
        "the middle fell"
    );
    for &(kind, holder, cell) in &got {
        assert_eq!(kind, BRIDGE_DESTROYED);
        assert_eq!(holder, cell, "the bound cell holds the trigger");
    }
    // As for the map's CellTags, the raise follows the collapse's walk over
    // the span (575EE0, which leaves out the west end cell), so cells that
    // still stand get it too.
    let mut cells: Vec<i64> = got.iter().map(|record| record.2).collect();
    cells.sort_unstable();
    let mut walked: Vec<i64> = span
        .iter()
        .filter(|&&(x, _)| x > *SPAN_X.start())
        .map(|&(x, y)| cell_ref(x, y))
        .collect();
    walked.sort_unstable();
    assert_eq!(cells, walked, "one record on each cell of the walked span");
    for &&(x, y) in &fallen {
        assert!(
            cells.contains(&cell_ref(x, y)),
            "fallen ({x}, {y}) got event 31"
        );
    }
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
}

/// XMP03T4's low concrete bridge: the module binds every cell around it
/// that reads `BridgeDeck` 2 (retail LOBRDB pieces), and blasts drop the
/// bridge through the ordinary bridge's own collapse, whose span walk
/// raises event 31 on the bound cells beside the map's CellTags.
#[test]
#[ignore = "slow; CI runs it"]
fn a_module_reads_a_low_bridge_fall() {
    let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut scene = crate::headless_scenario::load(&retail, "XMP03T4.MAP", 0x0B21)
        .expect("retail scenario loads");
    let area: Vec<(u16, u16)> = (48..=61u16)
        .flat_map(|y| (83..=92u16).map(move |x| (x, y)))
        .collect();
    let low = |scene: &mut HeadlessScenario| -> Vec<(u16, u16)> {
        let (sim, rules) = sim_rules(scene);
        area.iter()
            .copied()
            .filter(|&cell| deck(sim, rules, cell) == 2)
            .collect()
    };
    let bridge = low(&mut scene);
    assert!(
        bridge.len() >= 4 && bridge.len() <= 64,
        "a low bridge stands: {bridge:?}"
    );
    install(&mut scene, ModuleSource::Map, &bridge_module(&bridge));
    scene.tick();
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
    assert_eq!(
        [mem_i32(&scene, 0, 72), mem_i32(&scene, 0, 76)],
        [0, 0],
        "create and bind answer Ok"
    );

    let target = bridge[bridge.len() / 2];
    let mut fell = false;
    for _ in 0..64 {
        {
            let (sim, rules) = sim_rules(&mut scene);
            let mut drivers = BridgeDamageDrivers {
                sim,
                rules,
                collapsed: false,
                frame_effects: FrameEffects::default(),
            };
            drivers.apply_damage_to_cell((target.0 as i16, target.1 as i16));
        }
        if low(&mut scene).len() < bridge.len() {
            fell = true;
            break;
        }
        scene.tick();
    }
    assert!(fell, "the blasts dropped the low bridge");
    let mut after = low(&mut scene);
    let mut still = 0;
    for _ in 0..600 {
        scene.tick();
        let now = low(&mut scene);
        still = if now == after { still + 1 } else { 0 };
        after = now;
        if still == 30 {
            break;
        }
    }
    assert_eq!(still, 30, "the collapse settled");
    assert!(
        scene.sim().session().outcome_request().is_none(),
        "the match goes on"
    );

    let fallen: Vec<_> = bridge.iter().filter(|cell| !after.contains(cell)).collect();
    let got = records(&scene);
    assert!(mem_i32(&scene, 0, 80) <= 64, "every record kept");
    assert!(!got.is_empty(), "event 31 reached the bound cells");
    let bound: Vec<i64> = bridge.iter().map(|&(x, y)| cell_ref(x, y)).collect();
    for &(kind, holder, cell) in &got {
        assert_eq!(kind, BRIDGE_DESTROYED);
        assert_eq!(holder, cell, "the bound cell holds the trigger");
        assert!(bound.contains(&cell), "{cell:#x} is a bound cell");
    }
    for &&(x, y) in &fallen {
        assert!(
            got.iter().any(|record| record.2 == cell_ref(x, y)),
            "fallen ({x}, {y}) got event 31"
        );
    }
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
}
