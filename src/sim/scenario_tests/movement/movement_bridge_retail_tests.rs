//! Retail-map high-bridge crossing check.
//!
//! The synthetic `PathGrid` fixtures elsewhere in this module answer "does the
//! resolver compute the right number". This module answers the different
//! question the bug report actually asks: on a **real retail map**, loaded
//! through the ordinary headless scenario funnel, does a ground vehicle ordered
//! across an intact high bridge stand on the deck for the whole span instead of
//! dropping to the riverbed underneath?
//!
//! The invariant asserted after every committed frame is the algebraic inverse
//! of `ObjectClass::SetHeight` @ `0x005F5FA0` recorded by
//! `ObjectClass::GetHeight` @ `0x005F5F40`:
//!
//! ```text
//! position.z == GroundHeight(own cell) + (OnBridge ? 4 levels : 0)
//! ```
//!
//! Retail assets are not in the repo, so these are `#[ignore]`d and additionally
//! skip gracefully when no retail root resolves (the `RA2_DIR` → `VERA.INI`
//! order the rest of the tree uses). Run them with:
//!
//! ```text
//! cargo test -p vera20k-core --lib sim::movement::movement_bridge_retail_tests -- --ignored --nocapture
//! ```

use std::path::PathBuf;

use crate::headless_scenario::{self, SIM_TICK_MS};
use crate::rules::locomotor_type::MovementZone;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::runtime::SimRuntime;
use crate::sim::world::TickLane;

/// Fixed seed so a failing run is reproducible.
const SEED: u32 = 0x0B21_D6E5;
/// Enough committed frames for a ~15-cell drive at stock tank speed.
const MAX_TICKS: u64 = 2000;

#[path = "hills_native_integration_tests.rs"]
mod hills_native_integration_tests;

#[path = "bridge_restamp_retail_probe.rs"]
mod bridge_restamp_retail_probe;
#[path = "bridge_tile_retail_probe.rs"]
mod bridge_tile_retail_probe;

#[path = "bridge_retail_power_fixture.rs"]
mod bridge_retail_power_fixture;

#[path = "sov01_bridge_retail_tests.rs"]
mod sov01_bridge_retail_tests;

/// Retail install root, or `None` to skip.
fn retail_dir() -> Option<PathBuf> {
    let dir = match std::env::var("RA2_DIR") {
        Ok(value) if !value.trim().is_empty() => PathBuf::from(value),
        _ => match crate::test_fixture::game_config() {
            Ok(config) => config.paths.ra2_dir,
            Err(_) => return None,
        },
    };
    dir.is_dir().then_some(dir)
}

/// One intact high-bridge crossing discovered from live path-grid facts.
#[derive(Debug, Clone)]
struct HighBridgeSpan {
    /// Off-bridge cell the drive starts on, one step before the first deck cell.
    approach_a: (u16, u16),
    /// Off-bridge cell on the far side, one step past the last deck cell.
    approach_b: (u16, u16),
    /// Every structural deck cell between them, in travel order.
    deck: Vec<(u16, u16)>,
    /// Terrain level *under* the deck (the riverbed the tank must never sit on).
    deck_terrain_level: u8,
    step: (i32, i32),
}

const STEPS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn offset(cell: (u16, u16), step: (i32, i32)) -> Option<(u16, u16)> {
    let x = i32::from(cell.0) + step.0;
    let y = i32::from(cell.1) + step.1;
    (x >= 0 && y >= 0).then_some((x as u16, y as u16))
}

/// Find the longest straight run of structural deck cells that is entered and
/// left through cells exactly four levels above the deck's own terrain — i.e.
/// the geometry the `Enter`/`Exit` predicate (`0x004B2561`-`0x004B259B`) fires on.
fn find_high_bridge_span(grid: &PathGrid) -> Option<HighBridgeSpan> {
    let mut best: Option<HighBridgeSpan> = None;
    for y in 0..grid.height() {
        for x in 0..grid.width() {
            let Some(first) = grid.cell(x, y) else {
                continue;
            };
            if !first.bridge_structural {
                continue;
            }
            let deck_terrain_level = first.ground_level;
            let Some(approach_level) = deck_terrain_level.checked_add(4) else {
                continue;
            };
            for step in STEPS {
                // The cell behind the first deck cell must be a real approach:
                // off-bridge, walkable, and exactly four levels up.
                let back = (-step.0, -step.1);
                let Some(approach_a) = offset((x, y), back) else {
                    continue;
                };
                let Some(cell_a) = grid.cell(approach_a.0, approach_a.1) else {
                    continue;
                };
                if cell_a.bridge_structural
                    || !cell_a.ground_walkable
                    || cell_a.ground_level != approach_level
                {
                    continue;
                }
                let mut deck = vec![(x, y)];
                let mut cursor = (x, y);
                while let Some(next) = offset(cursor, step) {
                    let Some(cell) = grid.cell(next.0, next.1) else {
                        break;
                    };
                    if !cell.bridge_structural || cell.ground_level != deck_terrain_level {
                        break;
                    }
                    deck.push(next);
                    cursor = next;
                }
                let Some(approach_b) = offset(cursor, step) else {
                    continue;
                };
                let Some(cell_b) = grid.cell(approach_b.0, approach_b.1) else {
                    continue;
                };
                if cell_b.bridge_structural
                    || !cell_b.ground_walkable
                    || cell_b.ground_level != approach_level
                {
                    continue;
                }
                let candidate = HighBridgeSpan {
                    approach_a,
                    approach_b,
                    deck_terrain_level,
                    step,
                    deck,
                };
                if best
                    .as_ref()
                    .is_none_or(|current| candidate.deck.len() > current.deck.len())
                {
                    best = Some(candidate);
                }
            }
        }
    }
    best
}

/// One committed frame of observed mover state.
#[derive(Debug, Clone, Copy)]
struct TickRow {
    tick: u64,
    cell: (u16, u16),
    z: u8,
    on_bridge: bool,
    terrain_level: u8,
    structural: bool,
    bridge_walkable: bool,
    /// `PathCell::low_bridge_tube_cell` — the `TubeClass` low-span marker
    /// (`tube_index` present **and** final CellClass LandType 10). Recorded on
    /// both drivers so a high-span run states the two markers are disjoint
    /// rather than leaving it assumed.
    low_tube: bool,
    stored_deck_level: u8,
    /// The mover's live A* layer — the input the pre-fix height path keyed off.
    loco_layer: crate::sim::movement::locomotor::MovementLayer,
    /// What the pre-fix code would have written into `position.z` on this frame:
    /// `dst_cell.effective_cell_z_for_layer(layer)`, i.e. the stored per-cell deck
    /// value read through the `bridge_walkable` Option with an `unwrap_or(ground)`
    /// fallback. Recorded so a passing run says whether it actually discriminates
    /// the fix or merely fails to contradict it.
    prefix_z: u8,
}

impl TickRow {
    /// `ObjectClass::GetHeight` @ `0x005F5F40` inverted: the only Z the native
    /// model can produce for this cell and this OnBridge state.
    fn expected_z(&self) -> i16 {
        i16::from(self.terrain_level as i8)
            + if self.on_bridge {
                crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16
            } else {
                0
            }
    }

    fn holds_invariant(&self) -> bool {
        i16::from(self.z as i8) == self.expected_z()
    }
}

/// The per-frame observation table both crossing drivers print.
fn print_tick_table(rows: &[TickRow]) {
    println!(
        "\ntick  cell        z  on_bridge  terrain  deck?  walkable  lowtube  stored_deck  layer   prefix_z  expect_z  ok"
    );
    for row in rows {
        println!(
            "{:5} ({:3},{:3}) {:3}  {:9}  {:7}  {:5}  {:8}  {:7}  {:11}  {:6}  {:8}  {:8}  {}",
            row.tick,
            row.cell.0,
            row.cell.1,
            row.z,
            row.on_bridge,
            row.terrain_level,
            row.structural,
            row.bridge_walkable,
            row.low_tube,
            row.stored_deck_level,
            format!("{:?}", row.loco_layer),
            row.prefix_z,
            row.expected_z(),
            if row.holds_invariant() { "ok" } else { "FAIL" },
        );
    }
}

/// Give the loaded scenario a commandable house and return its name.
///
/// A headless load is a spectatorless map load, so the roster may be empty; the
/// mover needs an owner whose name the order path can match. Every house is made
/// passive for the run: the defeat scan would otherwise resolve the match on the
/// first frame and stop committing ticks.
fn prepare_commanding_house(scenario: &mut crate::headless_scenario::HeadlessScenario) -> String {
    let sim = &mut scenario.runtime.simulation;
    let existing: Vec<String> = sim
        .test_parts().houses
        .keys()
        .map(|id| sim.test_parts().interner.resolve(*id).to_string())
        .collect();
    println!("map roster houses: {existing:?}");
    let name = existing
        .iter()
        .find(|name| !name.eq_ignore_ascii_case("Neutral") && !name.eq_ignore_ascii_case("Special"))
        .cloned()
        .unwrap_or_else(|| {
            let name = "Americans".to_string();
            let id = sim.test_parts_mut().interner.intern(&name);
            sim.test_parts_mut().houses
                .register(HouseState::new(id, 0, None, true, 10_000, 10));
            name
        });
    for house in sim.test_parts_mut().houses.values_mut() {
        house.set_multiplay_passive_for_test(true);
    }
    name
}

/// Report why the order never became a NavCom, so a harness failure is
/// distinguishable from a height defect.
fn diagnose_rejected_order(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    owner_name: &str,
    entity_id: u64,
    start_cell: (u16, u16),
    approach_a: (u16, u16),
    approach_b: (u16, u16),
    deck: &[(u16, u16)],
) {
    /// Borrowed view of the span cells the body below reads.
    struct SpanView<'a> {
        approach_a: (u16, u16),
        approach_b: (u16, u16),
        deck: &'a [(u16, u16)],
    }
    let span = SpanView {
        approach_a,
        approach_b,
        deck,
    };

    println!("--- order from {start_cell:?} rejected; diagnosing ---");
    println!(
        "owner match: {}",
        scenario.sim().entity_owned_by_id(owner_name, entity_id)
    );
    println!(
        "order_actor_admits: {}",
        scenario.sim().order_actor_admits(entity_id)
    );
    // The mover's search inputs and the zones on the span. Orders no longer
    // search; the Foot's first Process does, through its live receiver.
    {
        use crate::rules::locomotor_type::MovementZone;
        use crate::sim::movement::locomotor::MovementLayer;

        let sim = scenario.sim();
        let entity = sim.entities().get(entity_id).expect("tank present");
        let speed_type = entity.locomotor.as_ref().map(|loco| loco.speed_type());
        let movement_zone = entity.locomotor.as_ref().map(|loco| loco.movement_zone());
        println!(
            "in_playfield={} speed_type={:?} movement_zone={:?}",
            sim.entities().in_playfield(entity_id),
            speed_type,
            movement_zone
        );
        println!(
            "zone_grid: {}, resolved_terrain: {}, playfield_bounds: {:?}",
            sim.test_parts().map.zone_grid.is_some(),
            sim.test_parts().map.resolved_terrain.is_some(),
            sim.playfield_bounds().is_some(),
        );
        if let Some(zones) = sim
            .test_parts().map
            .zone_grid
            .as_ref()
            .and_then(|grid| grid.map_for(movement_zone.unwrap_or(MovementZone::Normal)))
        {
            let show = |cell: (u16, u16)| {
                format!(
                    "{cell:?} ground={:?} bridge={:?}",
                    zones.zone_at(cell.0, cell.1, MovementLayer::Ground),
                    zones.zone_at(cell.0, cell.1, MovementLayer::Bridge)
                )
            };
            println!("  zones: approach_a {}", show(span.approach_a));
            for cell in span.deck.iter().take(4) {
                println!("         deck       {}", show(*cell));
            }
            println!("         approach_b {}", show(span.approach_b));
        }
    }

    let SimRuntime {
        simulation,
        resources,
    } = &mut scenario.runtime;
    let applied = simulation.apply_command(
        owner_name,
        &Command::Move {
            entity_id,
            target_rx: span.approach_b.0,
            target_ry: span.approach_b.1,
        },
        Some(&resources.rules),
    );
    println!("direct apply_command(Move) -> {applied}");
    println!(
        "NavCom and route length after direct apply: {:?}",
        simulation.entities().get(entity_id).map(|entity| (
            entity.navigation.nav_com(),
            entity.navigation.path_replay().route_cells().len()
        ))
    );
}

/// Find_Path rewrites the Foot+5E0 words and rewinds the cursor. Head
/// acceptance and chain consumption only advance the cursor, and a head clear
/// (`FootPathQueue::clear_live_head`) only writes one -1 word at the cursor,
/// in place or appended, so neither reads as a rebuilt route.
fn route_reinstalled(
    previous: &crate::sim::components::FootPathQueue,
    current: &crate::sim::components::FootPathQueue,
) -> bool {
    if current.directions() == previous.directions() {
        return current.cursor() < previous.cursor();
    }
    let mut cleared = previous.clone();
    cleared.clear_live_head();
    current.directions() != cleared.directions() || current.cursor() < previous.cursor()
}

/// The accepted order's Foot+5E0 route still ahead: the reference cell plus
/// the cells its remaining words step through. Empty until the first Drive
/// Process installs it; `None` when the order was refused (no NavCom).
fn accepted_route(
    scenario: &crate::headless_scenario::HeadlessScenario,
    entity_id: u64,
) -> Option<Vec<(u16, u16)>> {
    let entity = scenario.sim().entities().get(entity_id)?;
    entity.navigation.nav_com()?;
    Some(entity.navigation.path_replay().route_cells())
}

/// Issue an ordinary player `Command::Move` — the same entry point a right-click
/// goes through, with nothing disabled.
///
/// Every order this harness issues, the crossing and the control alike, goes
/// through here. A control move that used a widened search could pass while the
/// crossing was refused by a gate, which would report "the mover is fine, the
/// bridge is the problem" from two different code paths and prove neither.
fn issue_ordinary_move(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    owner_name: &str,
    entity_id: u64,
    target: (u16, u16),
) -> bool {
    assert!(scenario.sim().path_grid().is_some(), "navigation published");
    let SimRuntime {
        simulation,
        resources,
    } = &mut scenario.runtime;
    simulation.apply_command(
        owner_name,
        &Command::Move {
            entity_id,
            target_rx: target.0,
            target_ry: target.1,
        },
        Some(&resources.rules),
    )
}

// ---------------------------------------------------------------------------
// Repath after a block, ON the deck — matrix row T2-03.
//
// A blocked repath is reached when a mover's next step is occupied. The row's
// question is whether the repath it produces stays on the Bridge layer or
// silently drops the remaining path to Ground — which on a high span means the
// route is re-planned against the riverbed under the mover's feet.
//
// The block has to arise after the route is planned. A Unit's path search asks
// the mover's own Can_Enter_Cell for every neighbour (`0x00429F54`), so a
// friendly already parked on the deck prices its cell at code 6 and the first
// route goes around it on another deck lane. The crosser is therefore ordered
// first, over an empty deck; the blocker then drives in from the far bank and
// parks on a deck cell of that route long before the crosser gets there.
// ---------------------------------------------------------------------------

/// Matrix row T2-03 — Drive, high intact, along, **bump / repath-after-block**.
///
/// Two tanks, one span. The crosser is ordered across while the deck is
/// empty; the blocker then drives in from the far bank and parks three cells
/// short of it, on the crosser's route, so the crosser runs into a stationary
/// mover standing on the deck in front of it.
///
/// What is asserted, in order of what each rules out:
///
/// 1. The crosser's first route runs through the park cell, and the blocker
///    parked there, on the deck at deck height, while the crosser was still
///    at least two cells short of it — otherwise there is no deck-plane
///    obstacle on the route and the rest proves nothing. This is also an
///    observation of a drive track that *terminates* on a deck cell (residual
///    R-T105's trigger).
/// 2. Every frame of the crosser obeys the native height model.
/// 3. Every frame the crosser spends on a structural cell is driven on the
///    Bridge layer. This is the row's named check: routes keep no per-cell
///    layer (the Drive layer is the OnBridge projection written at each track
///    cell crossing), so a repath that dropped to the ground plane shows up as
///    a Ground-layered frame on a stamped cell.
/// 4. Repathing actually happened — Find_Path reinstalled the crosser's
///    Foot+5E0 route at least once while it was on the deck. Without this the
///    test could pass by the two units never meeting.
/// 5. The crosser reaches the far bank. The blocker faces it and will not make
///    room, so a crosser that waits behind it loses its order.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn tank_repathing_around_a_deck_blocker_stays_on_the_bridge_layer() {
    cross_past_a_deck_blocker("MTNK", false);
}

/// The same crossing with batched path searches, as real matches run them.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn tank_repathing_in_a_batch_passes_a_deck_blocker() {
    cross_past_a_deck_blocker("MTNK", true);
}

/// A soldier facing the tank makes no more room for it than a tank does.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn tank_repathing_in_a_batch_passes_a_soldier_on_the_deck() {
    cross_past_a_deck_blocker("E1", true);
}

fn cross_past_a_deck_blocker(blocker_type: &str, batched: bool) {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide VERA.INI)");
        return;
    };
    let _ = crate::util::logging::init_stderr_logger("warn");

    let map_file = "BayOPigs.mmx";
    let mut scenario = match headless_scenario::load(&retail, map_file, SEED) {
        Ok(scenario) => scenario,
        Err(error) => panic!("load {map_file}: {error}"),
    };
    let span = {
        let grid = scenario.sim().path_grid().expect("navigation published");
        find_high_bridge_span(grid).unwrap_or_else(|| panic!("{map_file} exposes no span"))
    };
    let owner_name = prepare_commanding_house(&mut scenario);
    if batched {
        scenario.runtime.simulation.batch_path_searches();
    }
    assert!(
        span.deck.len() >= 6,
        "{map_file}: a {}-cell deck leaves no room to park ahead of the crosser",
        span.deck.len()
    );
    let park_index = span.deck.len() - 3;
    let park_cell = span.deck[park_index];
    println!(
        "span {:?}..{:?}, blocker parks at {park_cell:?}",
        span.deck.first(),
        span.deck.last(),
    );

    // --- 1. Order the crosser across the empty deck. ---
    let crosser = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation
            .spawn_object(
                "MTNK",
                &owner_name,
                span.approach_a.0,
                span.approach_a.1,
                0,
                &resources.rules,
            )
            .expect("crosser placed on the near approach")
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    assert!(
        issue_ordinary_move(&mut scenario, &owner_name, crosser, span.approach_b),
        "the crosser's ordinary Move across the span was refused"
    );
    scenario.tick();
    let crosser_blocks_landing =
        scenario.sim().entities().flight_attitude(crosser).blocks_landing();
    let planned = scenario
        .sim()
        .entities()
        .get(crosser)
        .filter(|entity| {
            crate::sim::movement::motion_query::is_moving(&entity, crosser_blocks_landing)
                == Some(true)
        })
        // The route the first Process installed from the near approach.
        .map(|entity| {
            entity
                .navigation
                .path_replay()
                .installed_cells(span.approach_a)
        })
        .unwrap_or_default();
    assert!(
        planned.contains(&park_cell),
        "the crosser's route over the empty deck misses {park_cell:?}: {planned:?}"
    );

    // --- 2. The blocker drives in from the far bank and parks on that route. ---
    let far_bank = offset(span.approach_b, span.step).expect("a cell past the far approach");
    let blocker = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation
            .spawn_object(
                blocker_type,
                &owner_name,
                far_bank.0,
                far_bank.1,
                0,
                &resources.rules,
            )
            .expect("blocker placed past the far approach")
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    assert!(
        issue_ordinary_move(&mut scenario, &owner_name, blocker, park_cell),
        "the blocker's ordinary Move onto the deck at {park_cell:?} was refused"
    );
    // (tick, blocker z, on_bridge, structural, terrain level, crosser cell)
    type BlockerParked = (u64, u8, bool, bool, u8, (u16, u16));
    let mut blocker_parked: Option<BlockerParked> = None;

    // --- 3. Record, watching the live path layers every frame. ---
    let mut rows: Vec<TickRow> = Vec::new();
    let mut path_rebuilds = 0usize;
    let mut rebuilds_while_on_deck = 0usize;
    let mut ground_layer_deck_frames: Vec<TickRow> = Vec::new();
    let mut previous_route = scenario
        .sim()
        .entities()
        .get(crosser)
        .expect("crosser present")
        .navigation
        .path_replay()
        .clone();
    let mut idle_frames = 0u32;
    for _ in 0..MAX_TICKS {
        scenario.tick();
        let sim = scenario.sim();
        let crosser_blocks_landing = sim.entities().flight_attitude(crosser).blocks_landing();
        let Some(entity) = sim.entities().get(crosser) else {
            panic!("the crosser vanished");
        };
        let cell = (entity.position.rx(), entity.position.ry());
        let Some(facts) = sim
            .path_grid()
            .and_then(|grid| grid.cell(cell.0, cell.1))
            .copied()
        else {
            panic!("the crosser left the path grid at {cell:?}");
        };
        let loco_layer = entity.movement_layer_or_ground();
        let row = TickRow {
            tick: sim.test_parts().session.tick(),
            cell,
            z: entity.position.z(),
            on_bridge: sim.entities().on_bridge(entity.stable_id()),
            terrain_level: facts.ground_level,
            structural: facts.bridge_structural,
            bridge_walkable: facts.bridge_walkable,
            low_tube: facts.low_bridge_tube_cell,
            stored_deck_level: facts.bridge_deck_level,
            loco_layer,
            prefix_z: facts.effective_cell_z_for_layer(loco_layer),
        };
        rows.push(row);
        let blocker_blocks_landing = sim.entities().flight_attitude(blocker).blocks_landing();
        if blocker_parked.is_none()
            && let Some(parked) = sim.entities().get(blocker).filter(|parked| {
                (parked.position.rx(), parked.position.ry()) == park_cell
                    && crate::sim::movement::motion_query::is_moving(&parked, blocker_blocks_landing)
                        != Some(true)
            })
        {
            let deck = sim
                .path_grid()
                .and_then(|grid| grid.cell(park_cell.0, park_cell.1))
                .copied()
                .expect("the park cell is on the path grid");
            blocker_parked = Some((
                sim.test_parts().session.tick(),
                parked.position.z(),
                sim.entities().on_bridge(blocker),
                deck.bridge_structural,
                deck.ground_level,
                cell,
            ));
        }

        // The row's named check. Routes keep no per-cell layer: the Drive
        // layer is the OnBridge projection written at each track cell
        // crossing. A repath that dropped the remaining route to the ground
        // plane shows up as a stamped-cell frame driven on the Ground layer.
        if row.structural
            && row.loco_layer != crate::sim::movement::locomotor::MovementLayer::Bridge
        {
            ground_layer_deck_frames.push(row);
        }
        if crate::sim::movement::motion_query::is_moving(&entity, crosser_blocks_landing)
            == Some(true)
        {
            let route = entity.navigation.path_replay();
            if route_reinstalled(&previous_route, route) {
                path_rebuilds += 1;
                if row.structural {
                    rebuilds_while_on_deck += 1;
                }
            }
            previous_route = route.clone();
            idle_frames = 0;
        } else {
            idle_frames += 1;
            if idle_frames >= 30 {
                break;
            }
        }
        if cell == span.approach_b {
            break;
        }
    }
    print_tick_table(&rows);

    let deck_frames: Vec<&TickRow> = rows.iter().filter(|row| row.structural).collect();
    let last = *rows.last().expect("crosser recorded frames");
    println!(
        "\ncrosser: {} frame(s), {} on the deck, last {:?}; {path_rebuilds} path rebuild(s), \
         {rebuilds_while_on_deck} of them while standing on a stamped cell",
        rows.len(),
        deck_frames.len(),
        last.cell,
    );

    let (parked_tick, parked_z, parked_on_bridge, parked_structural, parked_level, crosser_then) =
        blocker_parked.unwrap_or_else(|| panic!("the blocker never parked on {park_cell:?}"));
    println!(
        "blocker parked on {park_cell:?} at tick {parked_tick}: z={parked_z} \
         on_bridge={parked_on_bridge}; the crosser was on {crosser_then:?}"
    );
    assert!(
        parked_structural && parked_on_bridge,
        "the blocker stopped on {park_cell:?} without being on the deck"
    );
    assert_eq!(
        i16::from(parked_z as i8),
        i16::from(parked_level as i8) + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
        "a track TERMINATING on a deck cell left the mover off deck height"
    );
    assert!(
        span.deck
            .iter()
            .position(|&deck_cell| deck_cell == crosser_then)
            .is_none_or(|index| index + 2 <= park_index)
            && crosser_then != span.approach_b,
        "the blocker parked only when the crosser was already on {crosser_then:?}"
    );
    let violations: Vec<&TickRow> = rows.iter().filter(|row| !row.holds_invariant()).collect();
    assert!(
        violations.is_empty(),
        "position.z left the native model on {} frame(s); first {:?}",
        violations.len(),
        violations[0],
    );
    assert!(
        !deck_frames.is_empty(),
        "the crosser never reached the deck, so the blocker was never in front of it on the \
         bridge layer; cells visited {:?}",
        rows.iter().map(|row| row.cell).collect::<Vec<_>>()
    );
    assert!(
        ground_layer_deck_frames.is_empty(),
        "the crosser drove {} stamped-cell frame(s) on the GROUND layer — a repath \
         re-planned the route against the riverbed under the span: {:?}",
        ground_layer_deck_frames.len(),
        ground_layer_deck_frames,
    );
    assert!(
        rebuilds_while_on_deck > 0,
        "no path rebuild happened while the crosser stood on a stamped cell, so \
         a blocked repath was never exercised on a deck and this run settles nothing \
         ({path_rebuilds} rebuild(s) total)"
    );
    for row in &deck_frames {
        assert!(
            row.on_bridge,
            "deck frame without on_bridge during the blocked crossing: {row:?}"
        );
    }
    assert_eq!(
        last.cell, span.approach_b,
        "the crosser stopped short of its destination behind the parked tank"
    );
    println!(
        "T2-03: {rebuilds_while_on_deck} on-deck repath(s), 0 Ground-layered frames on stamped \
         cells, last cell {:?} (target {:?})",
        last.cell, span.approach_b
    );
}

// ---------------------------------------------------------------------------
// UNDER an intact high span — matrix rows T1-13 / T1-14 / T1-15.
//
// VERA models a bridge as terrain on the *same cell* as the ground beneath it.
// There is no separate "under" cell: a mover is on the deck when `on_bridge` is
// set and it carries `ground + 4`, and under the span when it occupies the same
// cell with `on_bridge` clear at `ground`. So an "under" order is an ordinary
// ground-plane move whose route crosses the structural band sideways, i.e.
// along the river the span bridges rather than along the span.
//
// The geometry below is derived, never assumed: the drive line found by
// `find_high_bridge_span` is one lane of a wider structural band, and the
// transect walks perpendicular to it to find where the band ends and open
// valley floor resumes.
// ---------------------------------------------------------------------------

/// A perpendicular cut through the structural band at one deck cell: the route
/// a mover would take to pass *under* the span rather than along it.
#[derive(Debug, Clone)]
struct UnderSpanTransect {
    /// The drive-line deck cell the cut passes through.
    through: (u16, u16),
    /// Unit step across the band (90° from the span's own travel step).
    perp: (i32, i32),
    /// Every consecutive structural cell on the cut, in `perp` travel order.
    band: Vec<(u16, u16)>,
    /// Start of the under-span order: the first non-structural cell on the
    /// `-perp` side that still sits at the deck's own terrain level, backed off
    /// by `UNDER_APPROACH_MARGIN` so the mover takes a real run at the band.
    under_a: Option<(u16, u16)>,
    /// Same on the `+perp` side; the under-span order's destination.
    under_b: Option<(u16, u16)>,
    /// Terrain level under the span — the height an under-span mover must hold.
    deck_terrain_level: u8,
}

/// How far past the structural band the under-span order's endpoints sit. One
/// cell would leave the mover starting adjacent to the band, where the A*
/// blocked-goal tail (`core.rs`, "walk as close as you can") can end a run
/// before it proves anything.
const UNDER_APPROACH_MARGIN: i32 = 2;

/// Walk perpendicular to the span at `through` and record the structural band
/// plus the valley-floor cells either side of it.
fn build_under_span_transect(
    grid: &PathGrid,
    span: &HighBridgeSpan,
    through: (u16, u16),
) -> UnderSpanTransect {
    // The span travels along `span.step`; the cut is the 90° rotation of it.
    let perp = (span.step.1, span.step.0);
    let level = span.deck_terrain_level;

    let mut band = vec![through];
    // Extend backwards along `-perp` first so `band` reads in `perp` order.
    let mut back = Vec::new();
    let mut cursor = through;
    while let Some(next) = offset(cursor, (-perp.0, -perp.1)) {
        match grid.cell(next.0, next.1) {
            Some(cell) if cell.bridge_structural => {
                back.push(next);
                cursor = next;
            }
            _ => break,
        }
    }
    let band_start = cursor;
    back.reverse();
    back.append(&mut band);
    band = back;
    let mut cursor = through;
    while let Some(next) = offset(cursor, perp) {
        match grid.cell(next.0, next.1) {
            Some(cell) if cell.bridge_structural => {
                band.push(next);
                cursor = next;
            }
            _ => break,
        }
    }
    let band_end = cursor;

    // The order's endpoints: `UNDER_APPROACH_MARGIN` cells beyond each end of
    // the band, accepted only when they are off the band, on the path grid, and
    // still at the deck's own terrain level — anything higher is the river bank,
    // not the space under the span.
    let endpoint = |from: (u16, u16), dir: (i32, i32)| -> Option<(u16, u16)> {
        let cell = offset(
            from,
            (dir.0 * UNDER_APPROACH_MARGIN, dir.1 * UNDER_APPROACH_MARGIN),
        )?;
        let facts = grid.cell(cell.0, cell.1)?;
        (!facts.bridge_structural && facts.ground_level == level).then_some(cell)
    };

    UnderSpanTransect {
        through,
        perp,
        band,
        under_a: endpoint(band_start, (-perp.0, -perp.1)),
        under_b: endpoint(band_end, perp),
        deck_terrain_level: level,
    }
}

/// One recorded under-span run.
struct UnderSpanRun {
    span: HighBridgeSpan,
    cut: UnderSpanTransect,
    start_cell: (u16, u16),
    order_accepted: bool,
    rows: Vec<TickRow>,
}

impl UnderSpanRun {
    /// Frames on a stamped bridge cell at deck height — the mover went *over*.
    fn deck_frames(&self) -> Vec<&TickRow> {
        self.rows
            .iter()
            .filter(|row| row.structural && row.on_bridge)
            .collect()
    }

    /// Frames on a stamped bridge cell with `on_bridge` clear — the mover is
    /// standing on the ground plane of a cell a span passes over, which is what
    /// "under the span" means in VERA's same-cell bridge model.
    fn under_frames(&self) -> Vec<&TickRow> {
        self.rows
            .iter()
            .filter(|row| row.structural && !row.on_bridge)
            .collect()
    }
}

/// The under-span invariant: `ObjectClass::GetHeight` @ `0x005F5F40` with
/// OnBridge clear, plus the two other places the deck term is stored.
///
/// A mover under a span occupies the same cell as the deck above it, so the only
/// thing separating the two states is this pair: no `on_bridge` flag and
/// `position.z` at the cell's own ground level rather than `ground + 4`. Both
/// are asserted, because either one alone would
/// pass an implementation that got the other two wrong.
fn assert_under_span_invariant(frames: &[&TickRow]) {
    for row in frames {
        assert!(
            !row.on_bridge,
            "under-span frame on {:?} carries on_bridge: {row:?}",
            row.cell
        );
        assert_eq!(
            i16::from(row.z as i8),
            i16::from(row.terrain_level as i8),
            "under-span frame on {:?} is not at the cell's own ground level: {row:?}",
            row.cell
        );
        assert_ne!(
            i16::from(row.z as i8),
            i16::from(row.terrain_level as i8)
                + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
            "under-span frame on {:?} sits at deck height: {row:?}",
            row.cell
        );
    }
}

/// Record every committed frame until the mover reaches `goal`, goes idle, or
/// `MAX_TICKS` elapses. Shared by the under-span drivers.
fn record_until(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    entity_id: u64,
    goal: (u16, u16),
) -> Vec<TickRow> {
    let mut rows: Vec<TickRow> = Vec::new();
    let mut idle_frames = 0u32;
    for _ in 0..MAX_TICKS {
        scenario.tick();
        let sim = scenario.sim();
        let blocks_landing = sim.entities().flight_attitude(entity_id).blocks_landing();
        let Some(entity) = sim.entities().get(entity_id) else {
            panic!("the mover vanished mid-run");
        };
        let cell = (entity.position.rx(), entity.position.ry());
        let Some(facts) = sim
            .path_grid()
            .and_then(|grid| grid.cell(cell.0, cell.1))
            .copied()
        else {
            panic!("the mover left the path grid at {cell:?}");
        };
        let loco_layer = entity.movement_layer_or_ground();
        if entity.category().is_infantry()
            && facts.bridge_structural
            && !sim.entities().on_bridge(entity_id)
        {
            use crate::sim::movement::locomotor::MovementLayer;
            let occupation = sim
                .occupancy()
                .get(cell.0, cell.1)
                .expect("infantry has a live cell list");
            let slot = occupation
                .infantry(MovementLayer::Ground)
                .find_map(|(id, slot)| (id == entity_id).then_some(slot))
                .expect("under-span infantry must occupy a ground subcell");
            assert!(super::bump_crush::FUNCTIONAL_SUB_CELLS.contains(&slot));
            assert!(
                !occupation
                    .infantry(MovementLayer::Bridge)
                    .any(|(id, _)| id == entity_id)
            );
            assert_eq!(loco_layer, MovementLayer::Ground);
            let world_xy = super::ground_pose::position_world_xy(&entity.position);
            assert_eq!(
                entity.position.exact_z_leptons(),
                Some(
                    crate::util::lepton::ground_height_leptons(
                        facts.ground_level,
                        facts.slope_type,
                        world_xy[0],
                        world_xy[1]
                    )
                    .expect("retail ground slope")
                ),
                "Walk must keep the ground surface Z under the span"
            );
        }
        rows.push(TickRow {
            tick: sim.test_parts().session.tick(),
            cell,
            z: entity.position.z(),
            on_bridge: sim.entities().on_bridge(entity.stable_id()),
            terrain_level: facts.ground_level,
            structural: facts.bridge_structural,
            bridge_walkable: facts.bridge_walkable,
            low_tube: facts.low_bridge_tube_cell,
            stored_deck_level: facts.bridge_deck_level,
            loco_layer,
            prefix_z: facts.effective_cell_z_for_layer(loco_layer),
        });
        if crate::sim::movement::motion_query::is_moving(&entity, blocks_landing) != Some(true) {
            idle_frames += 1;
            if idle_frames >= 30 {
                break;
            }
        } else {
            idle_frames = 0;
        }
        if cell == goal {
            break;
        }
    }
    rows
}

/// Spawn `unit_type` on the valley floor beside a high span and order it, with
/// an ordinary undisabled `Command::Move`, to the matching cell on the other
/// side — a route whose straight line passes beneath the deck.
///
/// Returns `None` when the mover cannot be placed on the valley floor at all,
/// which is itself the answer for that locomotor on that fixture.
fn order_under_high_span(map_file: &str, unit_type: &str) -> Option<UnderSpanRun> {
    let retail = retail_dir()?;
    let _ = crate::util::logging::init_stderr_logger("warn");

    let mut scenario = match headless_scenario::load(&retail, map_file, SEED) {
        Ok(scenario) => scenario,
        Err(error) => panic!("load {map_file}: {error}"),
    };

    let (span, cut) = {
        let grid = scenario.sim().path_grid().expect("navigation published");
        let span = find_high_bridge_span(grid)
            .unwrap_or_else(|| panic!("{map_file} exposes no high-bridge span"));
        let through = span.deck[span.deck.len() / 2];
        let cut = build_under_span_transect(grid, &span, through);
        (span, cut)
    };
    println!(
        "{map_file}: span {:?}..{:?} (terrain level {}), band {:?}..{:?}, under_a={:?} under_b={:?}",
        span.deck.first(),
        span.deck.last(),
        cut.deck_terrain_level,
        cut.band.first(),
        cut.band.last(),
        cut.under_a,
        cut.under_b,
    );
    let (Some(under_a), Some(under_b)) = (cut.under_a, cut.under_b) else {
        println!(
            "{map_file}: no valley-floor cell at terrain level {} on both sides of the band; \
             an under-span order is not expressible on this geometry",
            cut.deck_terrain_level
        );
        return None;
    };

    let owner_name = prepare_commanding_house(&mut scenario);
    bridge_retail_power_fixture::prepare_powered_mover(
        &mut scenario,
        &owner_name,
        unit_type,
        under_a,
    );
    let mut entity_id = None;
    let mut start_cell = under_a;
    for candidate in [
        under_a,
        offset(under_a, (-cut.perp.0, -cut.perp.1)).unwrap_or(under_a),
    ] {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        if let Some(id) = simulation.spawn_object(
            unit_type,
            &owner_name,
            candidate.0,
            candidate.1,
            0,
            &resources.rules,
        ) {
            entity_id = Some(id);
            start_cell = candidate;
            break;
        }
    }
    let Some(entity_id) = entity_id else {
        println!(
            "{map_file}: a {unit_type} cannot be placed on the valley floor at {under_a:?}; \
             this locomotor cannot reach the underside of this span at all"
        );
        return None;
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    {
        let entity = scenario
            .sim()
            .entities()
            .get(entity_id)
            .expect("spawned mover present");
        println!(
            "spawned {unit_type} id={entity_id} at {start_cell:?} z={} on_bridge={}",
            entity.position.z(),
            scenario.sim().entities().on_bridge(entity_id)
        );
    }

    // Same order entry as the crossing drivers: a `Command::Move` envelope
    // through the ordinary tick lane, nothing disabled.
    let owner_id = scenario
        .sim()
        .test_parts().interner
        .get(&owner_name)
        .expect("owner interned");
    let execute_tick = scenario.sim().test_parts().session.tick() + 1;
    scenario
        .runtime
        .advance_frame(
            &[CommandEnvelope::new(
                owner_id,
                execute_tick,
                Command::Move {
                    entity_id,
                    target_rx: under_b.0,
                    target_ry: under_b.1,
                },
            )],
            SIM_TICK_MS,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    let path = accepted_route(&scenario, entity_id).map(|path| path.len());
    println!("ordinary Command::Move {start_cell:?} -> {under_b:?}: path={path:?}");
    if path.is_none() {
        diagnose_rejected_order(
            &mut scenario,
            &owner_name,
            entity_id,
            start_cell,
            under_a,
            under_b,
            &cut.band,
        );
    }

    let rows = if path.is_some() {
        record_until(&mut scenario, entity_id, under_b)
    } else {
        Vec::new()
    };
    print_tick_table(&rows);
    Some(UnderSpanRun {
        span,
        cut,
        start_cell,
        order_accepted: path.is_some(),
        rows,
    })
}

/// Report an under-span run and hold it to whichever outcome it produced.
///
/// The assertion set is deliberately two-sided. If a run ever *does* put the
/// mover on the ground plane of a stamped cell, the under-span invariant is
/// checked on those frames — a positive result must still be correct, not just
/// present. The characterization below only fires when it does not.
fn judge_under_span_run(run: &UnderSpanRun, unit_type: &str, map_file: &str) {
    let under = run.under_frames();
    let deck = run.deck_frames();
    // A positive result is checked before it is counted.
    assert_under_span_invariant(&under);
    let visited: std::collections::BTreeSet<(u16, u16)> =
        run.rows.iter().map(|row| row.cell).collect();
    println!(
        "\n{map_file}/{unit_type}: span {:?}..{:?} at terrain level {}, band {} cell(s) wide; \
         {} frame(s) from {:?}; {} under-span frame(s), {} deck frame(s); \
         visited {} distinct cell(s), last {:?}",
        run.span.deck.first(),
        run.span.deck.last(),
        run.span.deck_terrain_level,
        run.cut.band.len(),
        run.rows.len(),
        run.start_cell,
        under.len(),
        deck.len(),
        visited.len(),
        run.rows.last().map(|row| row.cell),
    );
    if !under.is_empty() {
        println!(
            "UNDER-SPAN OBSERVED on {:?}",
            under
                .iter()
                .map(|row| row.cell)
                .collect::<std::collections::BTreeSet<_>>()
        );
    }
    // Every frame, under or over, still obeys the native height model.
    let violations: Vec<&TickRow> = run
        .rows
        .iter()
        .filter(|row| !row.holds_invariant())
        .collect();
    assert!(
        violations.is_empty(),
        "position.z left the native model on {} frame(s); first: {:?}",
        violations.len(),
        violations.first(),
    );
}

/// Matrix row T1-13 — Drive **under** an intact high span, `Hills.mmx`.
///
/// Order `(87,71)` → `(87,78)`: the valley floor beneath the span (terrain
/// level 2, deck at 6) is ordinary passable land in the same Normal ground
/// zone as both ends, and the structural band is four cells wide
/// (`y = 73..76`). Until 2026-09-15 an ordinary Move here was refused: with a
/// movement zone supplied, the cell-entry leaf answered
/// `has_bridge && !is_bridge → LevelMismatch` (`CellClass::CheckCellPassability`
/// @ `0x004834A0`) for every under-span step, and the zone hierarchy then
/// removed even the detour over the deck.
///
/// Ordering *to* a cell under the span is separately impossible: `astar_search`
/// resolves the goal height of any bridge-passable goal cell to
/// `bridge_deck_level`, so a Move naming a stamped cell always aims at the deck.
/// `deck_and_ground_under_one_high_bridge_cell_are_separate_occupancy_planes`
/// shows that arm working as designed.
///
/// **Settled 2026-09-15 as a positive crossing.** `UnitClass::Can_Enter_Cell`
/// @ `0x0073F0A0` never calls `CheckCellPassability` @ `0x004834A0` (its callers
/// are CellRect, threat scans, placement, paradrop, overlay Mark and Jumpjet
/// touchdown); it clears its deck flag for a path height within one of the cell
/// level (`0x0073F0B7..F0E8`), defers height legality to `CheckBridgeTraversal`
/// @ `0x004D9C60` whose equal-level arm admits, walks the ground list `+0xE4`
/// (`0x0073F51A`) and reads the terrain's own land row at `0x0073FAB5`. The
/// Rust class (`world::object_entry`) answers every ground-layer mover.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn tank_ordered_under_hills_high_bridge_crosses_all_four_ground_lanes() {
    let Some(run) = order_under_high_span("Hills.mmx", "MTNK") else {
        return;
    };
    judge_under_span_run(&run, "MTNK", "Hills.mmx");
    assert_eq!(run.start_cell, (87, 71));
    assert_eq!(run.cut.under_b, Some((87, 78)));
    assert_eq!(run.cut.band, vec![(87, 73), (87, 74), (87, 75), (87, 76)]);
    assert!(
        run.order_accepted,
        "ordinary Move beneath the span must be accepted"
    );
    assert_eq!(run.rows.last().map(|row| row.cell), run.cut.under_b);
    assert!(
        run.deck_frames().is_empty(),
        "the route must stay beneath the deck"
    );
    let under_cells: std::collections::BTreeSet<_> =
        run.under_frames().iter().map(|row| row.cell).collect();
    for cell in &run.cut.band {
        assert!(
            under_cells.contains(cell),
            "under-span route skipped lane {cell:?}"
        );
    }
}

/// Matrix row T1-14 — Walk under an intact high span, `Hills.mmx`.
///
/// Ordinary Move uses the production hierarchy, terrain and occupation inputs.
/// Native Infantry +0x1AC @ 0x0051BF90 admits ground beneath structural cells
/// after +0x1B0 @ 0x004D9C60; it never applies the unrelated 0x004834A0 level
/// rejection. The user also observed this crossing in original YR. This is a
/// Rust movement regression, not a native pixel or full path-sequence golden.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn infantry_ordered_under_hills_high_bridge_crosses_all_four_ground_lanes() {
    if retail_dir().is_none() {
        return;
    }
    let run =
        order_under_high_span("Hills.mmx", "E1").expect("E1 must spawn beside the Hills span");
    judge_under_span_run(&run, "E1", "Hills.mmx");
    assert_eq!(run.start_cell, (87, 71));
    assert_eq!(run.cut.under_b, Some((87, 78)));
    assert_eq!(run.cut.band, vec![(87, 73), (87, 74), (87, 75), (87, 76)]);
    assert!(
        run.order_accepted,
        "ordinary Move beneath the span must be accepted"
    );
    assert_eq!(run.rows.last().map(|row| row.cell), run.cut.under_b);
    assert!(
        run.deck_frames().is_empty(),
        "the route must stay beneath the deck"
    );
    let under_cells: std::collections::BTreeSet<_> =
        run.under_frames().iter().map(|row| row.cell).collect();
    for cell in &run.cut.band {
        assert!(
            under_cells.contains(cell),
            "under-span route skipped lane {cell:?}"
        );
    }
}

/// Matrix row T1-15 — Hover under an intact high span, `BayOPigs.mmx`.
///
/// `ROBO` is `AmphibiousDestroyer`, so the riverbed either side of this span is
/// water it can swim; this is the one fixture/locomotor pair where the valley
/// floor beside a water-backed span is reachable at all. Measured on the
/// `x = 111` span at `y = 143`:
///
/// * The riverbed beside the band **is** passable to it — `(106..109, 143)` and
///   `(114..117, 143)` are water at terrain level 1, `Hover` cost 100, ground
///   zone 2, and the cell-entry probe returns Ground=true for `ROBO` on every
///   one. It returns Ground=false for `MTNK` and `E1` there, which is why
///   T1-13/T1-14 have no BayOPigs arm — see
///   `tank_cannot_reach_the_riverbed_beside_bay_of_pigs_high_bridge`.
/// * **This corrects a recorded VERIFIED claim.** The reachability diagnosis's
///   residual R5 says an under-span route is "impossible on Bay of Pigs, whose
///   riverbed is zone 0". The riverbed is zone_type 4 (Water) and its Normal
///   ground zone is 0, but its `AmphibiousDestroyer` ground zone is 2 — a real,
///   connected zone. Zone 0 is a per-`MovementZone` answer, not a property of
///   the cell.
/// * The band is again four cells wide, `x = 110..113`, and the ordinary Move
///   across it is refused for the same reason as Hills.
///
/// **Settled 2026-09-15 as a positive crossing** on the same evidence as the
/// Hills tank run: the Unit entry contract admits the riverbed beneath the span
/// for a mover whose own land row is open there.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn hover_tank_ordered_under_bay_of_pigs_high_bridge_crosses_all_four_ground_lanes() {
    let Some(run) = order_under_high_span("BayOPigs.mmx", "ROBO") else {
        return;
    };
    judge_under_span_run(&run, "ROBO", "BayOPigs.mmx");
    assert_eq!(run.start_cell, (108, 143));
    assert_eq!(run.cut.under_b, Some((115, 143)));
    assert_eq!(
        run.cut.band,
        vec![(110, 143), (111, 143), (112, 143), (113, 143)]
    );
    assert!(
        run.order_accepted,
        "ordinary Move beneath the span must be accepted"
    );
    assert_eq!(run.rows.last().map(|row| row.cell), run.cut.under_b);
    assert!(
        run.deck_frames().is_empty(),
        "the route must stay beneath the deck"
    );
    let under_cells: std::collections::BTreeSet<_> =
        run.under_frames().iter().map(|row| row.cell).collect();
    for cell in &run.cut.band {
        assert!(
            under_cells.contains(cell),
            "under-span route skipped lane {cell:?}"
        );
    }
}

/// A Ship under the same `BayOPigs.mmx` span. `DEST` is `MovementZone=Water`,
/// a row `AStar_pathfind_search` (`0x0042C900`) gates like any other: raw
/// labels (`0x0042CB22`), then `Zone_precheck` (`0x0042C290`) and its
/// corridor. The river is one Water zone beneath the deck, so the ordinary
/// Move is admitted and the route crosses every lane at the riverbed's height.
/// A Rust movement regression on retail data, not a native capture.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn ship_ordered_under_bay_of_pigs_high_bridge_crosses_all_four_lanes() {
    if retail_dir().is_none() {
        return;
    }
    let run = order_under_high_span("BayOPigs.mmx", "DEST")
        .expect("DEST must spawn on the riverbed beside the BayOPigs span");
    judge_under_span_run(&run, "DEST", "BayOPigs.mmx");
    assert_eq!(run.start_cell, (108, 143));
    assert_eq!(run.cut.under_b, Some((115, 143)));
    assert_eq!(
        run.cut.band,
        vec![(110, 143), (111, 143), (112, 143), (113, 143)]
    );
    assert!(
        run.order_accepted,
        "ordinary Move beneath the span must be accepted"
    );
    assert_eq!(run.rows.last().map(|row| row.cell), run.cut.under_b);
    assert!(
        run.deck_frames().is_empty(),
        "the route must stay beneath the deck"
    );
    let under_cells: std::collections::BTreeSet<_> =
        run.under_frames().iter().map(|row| row.cell).collect();
    for cell in &run.cut.band {
        assert!(
            under_cells.contains(cell),
            "under-span route skipped lane {cell:?}"
        );
    }
}

/// The T1-13 arm on `BayOPigs.mmx`: an `MTNK` cannot be placed on, or ordered
/// along, the riverbed beside this span at all.
///
/// Kept separate from the Hills arm because it answers a different question. On
/// Hills the terrain under and beside the span is ordinary land and only the
/// bridge stamp stops the mover; here the riverbed is water with `Track` cost 0,
/// so a Drive mover is excluded by terrain before the bridge is reached. Both
/// are NOT-APPLICABLE for the row, for different reasons, and the distinction is
/// what stops a later reader concluding that water is why under-span movement
/// never works.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn tank_cannot_reach_the_riverbed_beside_bay_of_pigs_high_bridge() {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide VERA.INI)");
        return;
    };
    use crate::rules::locomotor_type::SpeedType;

    let scenario =
        headless_scenario::load(&retail, "BayOPigs.mmx", SEED).expect("BayOPigs.mmx loads");
    let sim = scenario.sim();
    let grid = sim.path_grid().expect("navigation published");
    let span = find_high_bridge_span(grid).expect("BayOPigs exposes a high span");
    let cut = build_under_span_transect(grid, &span, span.deck[span.deck.len() / 2]);
    let (under_a, under_b) = (
        cut.under_a.expect("west riverbed cell"),
        cut.under_b.expect("east riverbed cell"),
    );
    for cell in [under_a, under_b] {
        let rt = sim
            .test_parts().map
            .resolved_terrain
            .as_ref()
            .and_then(|t| t.cell(cell.0, cell.1))
            .expect("riverbed cell resolved");
        // `UnitClass::Can_Enter_Cell` answers 7 for a zero land row
        // (`0x0073FAB5`, `world::object_entry`).
        let track_row = rt.speed_costs.cost_for_speed_type(SpeedType::Track);
        println!(
            "riverbed {cell:?}: Track row {track_row:?} water={} zone_type={}",
            rt.land_type == crate::rules::terrain_rules::LandType::Water.as_index(),
            rt.zone_type,
        );
        assert_eq!(
            track_row,
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            "the riverbed at {cell:?} has a nonzero Track row; T1-13 now has a BayOPigs arm \
             and this test must be replaced by a real run"
        );
    }
}

/// Questions 2 and 3 together: what the under-span state actually looks like,
/// and whether the deck and the ground under it can be occupied at once.
///
/// The ordinary-order tests above show no *order* can put a mover beneath a
/// span. This one puts one there directly and then drives it out with an
/// ordinary undisabled `Command::Move`, which is the only way currently
/// available to observe the state at all.
///
/// **What it rides on, stated rather than hidden:** the mover reaches the
/// under-span position through `spawn_object`, which the ledger records as
/// KNOWN-BROKEN (`N-01`: no bridge-deck term, so a spawn on a stamped cell
/// lands at the riverbed height). That defect is exactly what makes the
/// observation possible, so this test **cannot** settle T1-13/14/15 under the
/// program's rule 2 — the order is ordinary but the starting position is not
/// something a player can produce. It is recorded because it answers the two
/// sub-questions the rows ask, and because it pins the layered-occupancy
/// behaviour that nothing else in the tree exercises.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn deck_and_ground_under_one_high_bridge_cell_are_separate_occupancy_planes() {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide VERA.INI)");
        return;
    };
    let _ = crate::util::logging::init_stderr_logger("warn");

    let mut scenario =
        headless_scenario::load(&retail, "Hills.mmx", SEED).expect("Hills.mmx loads");
    let (span, cut) = {
        let grid = scenario.sim().path_grid().expect("navigation published");
        let span = find_high_bridge_span(grid).expect("Hills exposes a high span");
        let through = span.deck[span.deck.len() / 2];
        let cut = build_under_span_transect(grid, &span, through);
        (span, cut)
    };
    // The drive line cell the deck mover will stop on, and the same cell's
    // ground plane for the under mover.
    let shared = cut.through;
    let exit = cut.under_b.expect("south valley cell");
    println!(
        "shared cell {shared:?} (terrain level {}, deck level {}); deck mover enters from {:?}, \
         under mover leaves to {exit:?}",
        cut.deck_terrain_level,
        cut.deck_terrain_level + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as u8,
        span.approach_a,
    );

    let owner_name = prepare_commanding_house(&mut scenario);

    // 1. Deck mover: ordinary Move from the west approach to the mid-span cell.
    //    `astar_search` resolves a bridge-passable goal to `bridge_deck_level`,
    //    so this is the order that parks a unit on the deck.
    let deck_id = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation
            .spawn_object(
                "MTNK",
                &owner_name,
                span.approach_a.0,
                span.approach_a.1,
                0,
                &resources.rules,
            )
            .expect("MTNK placed on the west approach")
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    assert!(
        issue_ordinary_move(&mut scenario, &owner_name, deck_id, shared),
        "the ordinary Move onto the deck was refused"
    );
    let deck_rows = record_until(&mut scenario, deck_id, shared);
    let deck_last = *deck_rows.last().expect("deck mover recorded frames");
    println!(
        "deck mover finished at {:?} z={} on_bridge={}",
        deck_last.cell, deck_last.z, deck_last.on_bridge
    );
    assert_eq!(
        deck_last.cell, shared,
        "the deck mover did not reach the shared cell"
    );
    assert!(deck_last.on_bridge, "the deck mover is not on the deck");
    assert_eq!(
        i16::from(deck_last.z as i8),
        i16::from(deck_last.terrain_level as i8)
            + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
        "the deck mover is not at deck height: {deck_last:?}"
    );

    // 2. Under mover: placed on the ground plane of the same cell.
    let under_id = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.spawn_object("MTNK", &owner_name, shared.0, shared.1, 0, &resources.rules)
    };
    let Some(under_id) = under_id else {
        println!(
            "a second MTNK could NOT be placed on {shared:?} while the deck above it is \
             occupied — the two planes are not independently occupiable through spawn"
        );
        return;
    };
    let (under_z, under_on_bridge) = {
        let (entity, status) = scenario
            .sim()
            .entities()
            .get_with_status(under_id)
            .expect("under mover present");
        (entity.position.z(), status.on_bridge())
    };
    println!("under mover placed on {shared:?}: z={under_z} on_bridge={under_on_bridge}");

    // Both entities exist, on one cell, at two heights.
    let (deck_still, deck_still_status) = scenario
        .sim()
        .entities()
        .get_with_status(deck_id)
        .expect("deck mover still present");
    assert_eq!(
        (deck_still.position.rx(), deck_still.position.ry()),
        shared,
        "placing a mover under the deck displaced the mover on it"
    );
    assert!(
        deck_still_status.on_bridge(),
        "placing a mover under the deck cleared the deck mover's on_bridge flag"
    );
    assert_eq!(
        i16::from(under_z as i8),
        i16::from(cut.deck_terrain_level as i8),
        "the under mover is not at the cell's own ground level"
    );
    assert!(!under_on_bridge, "the under mover carries on_bridge");
    assert_ne!(
        under_z,
        deck_still.position.z(),
        "the two movers share one height on one cell"
    );

    // 3. Drive the under mover out with an ordinary undisabled order and hold
    //    every stamped frame to the under-span invariant.
    assert!(
        issue_ordinary_move(&mut scenario, &owner_name, under_id, exit),
        "the ordinary Move out from under the span was refused"
    );
    let rows = record_until(&mut scenario, under_id, exit);
    print_tick_table(&rows);
    let under_frames: Vec<&TickRow> = rows.iter().filter(|row| row.structural).collect();
    println!(
        "{} frame(s) leaving the underside, {} of them on a stamped cell; last {:?}",
        rows.len(),
        under_frames.len(),
        rows.last().map(|row| row.cell),
    );
    assert!(
        !under_frames.is_empty(),
        "the under mover never occupied a stamped cell, so nothing about the under-span state \
         was observed"
    );
    assert_under_span_invariant(&under_frames);
    let violations: Vec<&TickRow> = rows.iter().filter(|row| !row.holds_invariant()).collect();
    assert!(
        violations.is_empty(),
        "position.z left the native model on {} frame(s); first: {:?}",
        violations.len(),
        violations.first(),
    );

    // The deck mover is untouched by all of it.
    let (deck_end, deck_end_status) = scenario
        .sim()
        .entities()
        .get_with_status(deck_id)
        .expect("deck mover survived the under mover's drive");
    println!(
        "deck mover after the under drive: cell ({},{}) z={} on_bridge={}",
        deck_end.position.rx(),
        deck_end.position.ry(),
        deck_end.position.z(),
        deck_end_status.on_bridge()
    );
    assert_eq!(
        (deck_end.position.rx(), deck_end.position.ry()),
        shared,
        "the deck mover moved while a unit drove out from underneath it"
    );
    assert!(
        deck_end_status.on_bridge(),
        "the deck mover lost on_bridge while a unit drove out from underneath it"
    );
}
