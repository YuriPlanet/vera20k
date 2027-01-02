//! A* pathfinding on the isometric grid.
//!
//! PathGrid stores per-cell walkability and bridge metadata (ground_walkable,
//! bridge_walkable, transition, height levels). A* reads its heights and bridge
//! flags for node heights and closed lists.
//!
//! Every search asks the Foot's Unit/Infantry `+0x1AC` receiver for each
//! neighbor; its native cost class drives expansion and edge cost here. The
//! same admitted search owns its temporary markers through reconstruction and
//! both finishing passes.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on map/ (resolved terrain for walkability).
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

#[cfg(all(test, tests_sim_pathfinding))]
use super::blockers::BlockerNeighborCounts;
use super::blockers::BlockerView;
use super::search_table::SearchTable;
use super::zone_hierarchy::{MarkedZones, ZoneLevelGraph};
use super::zone_map::ZoneId;
use super::zone_search::PathSearchFailure;
use crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::tube_facts::TubeId;
use crate::rules::terrain_rules::LandType;
use crate::sim::sim_geo::{BridgeOverlayLookup, MovementLayer, NoBridgeOverlays};
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, X87Chop53, X87Ordering, chop_sum_f32, sqrt_approx_square_bits_in,
    sqrt_approx_table_ref,
};
use std::cell::{Cell, RefCell};

#[path = "bridge_route.rs"]
mod bridge_route;
#[path = "corner.rs"]
mod corner;
#[path = "corridor.rs"]
mod corridor;
#[path = "passage.rs"]
mod passage;
pub use passage::{Approach as FileApproachKind, FileApproach, Passage};
#[path = "quad_heap.rs"]
mod quad_heap;
use quad_heap::QuadHeap;

/// Packed 4-byte closed-cell descriptor:
/// - bits `0..20`: parent cell index (`< 1 << 20`, up to 1024x1024 grids)
/// - bit `20`: parent bridge-layer flag (`CAME_FROM_BRIDGE`)
/// - bit `21`: no-parent / start sentinel (`DESCRIPTOR_NO_PARENT`)
/// - bits `22..32`: signed 10-bit path height (`-512..=511`)
///
/// Keeping each descriptor in 4 bytes instead of 12 shrinks a 500x500
/// thread-local closed table from 3 MB to 1 MB so parallel path workers stay
/// L2-resident. The closed `g` cost (only queried at the goal cell or at tube
/// exits) is stored separately.
#[derive(Clone, Copy)]
struct PathDescriptor(u32);

const DESCRIPTOR_NO_PARENT: u32 = 1 << 21;
const DESCRIPTOR_PARENT_MASK: u32 = (1 << 21) - 1;
const DESCRIPTOR_HEIGHT_SHIFT: u32 = 22;

impl PathDescriptor {
    const UNVISITED: Self = Self(DESCRIPTOR_NO_PARENT);

    #[inline(always)]
    fn new(parent_encoded: u32, height: i16) -> Self {
        debug_assert!(
            (-512..=511).contains(&height),
            "A* descriptor height {height} exceeds 10-bit signed range"
        );
        let parent_bits = if parent_encoded == u32::MAX {
            DESCRIPTOR_NO_PARENT
        } else {
            debug_assert_eq!(parent_encoded & !DESCRIPTOR_PARENT_MASK, 0);
            parent_encoded
        };
        Self(parent_bits | (((height as i32) << DESCRIPTOR_HEIGHT_SHIFT) as u32))
    }

    #[inline(always)]
    fn parent_encoded(self) -> u32 {
        if self.0 & DESCRIPTOR_NO_PARENT != 0 {
            u32::MAX
        } else {
            self.0 & DESCRIPTOR_PARENT_MASK
        }
    }

    #[inline(always)]
    fn height(self) -> i16 {
        ((self.0 as i32) >> DESCRIPTOR_HEIGHT_SHIFT) as i16
    }
}

/// One layer's closed list: a (cell, layer) is closed in the running search
/// while it holds a descriptor. Closing writes the descriptor
/// (close-on-generation), so a closed cell's parent and height are current.
type ClosedLayer = SearchTable<PathDescriptor>;

/// The open list, unbounded. Residual: `AStar_create_node` takes each node
/// from a pool of 65,536 (`PathfinderClass+0x10`, allocated at `0x0042A7E0`)
/// with no bound check (`0x0042A466..0x0042A479`), so gamemd's 65,537th node
/// lands on the pool's count and the search corrupts memory from there on.
/// The open list's native size, `0x10000` (`0x0042A760`), can only bind after
/// that. VERA creates nodes on demand and bounds neither. Trigger: a search
/// creating more than 65,536 nodes, one per reached cell and layer. Effect:
/// the search goes on where gamemd's corrupts memory. Frequency: searches
/// reaching more than about 65,000 cells, such as long routes on the 500x500
/// scale map (about 125,000 cells). Downstream risk: none within VERA.
type OpenList = crate::util::native_heap::NativeHeap<AStarNode>;
const OPEN_LIST_SIZE: usize = usize::MAX;

/// Reusable scratch for `astar_search`. Lives in a thread-local so repeated
/// repaths share one set of full-map-sized buffers instead of allocating them
/// per call (was the dominant heap pressure source during repath storms —
/// engineer micro, scatter cascades).
///
/// A search touches only the cells it reaches, so `reset` clears only the
/// closed lists' one bit per cell, not their entries (see `SearchTable`). The
/// buffers grow when a map is bigger than any before; the open list is
/// cleared but keeps capacity. Use through `with_pathfind_workspace` only; it
/// asserts non-reentrancy so a future recursive A* caller fails loudly instead
/// of silently sharing buffers.
struct PathfindWorkspace {
    ground: ClosedLayer,
    bridge: ClosedLayer,
    /// Closed-node `g` costs, resized and written only on maps with tubes
    /// (maps without tubes only ever query closed `g` at the single goal cell).
    ground_g: Vec<f32>,
    bridge_g: Vec<f32>,
    /// The stock search's open list.
    open: OpenList,
    /// The corridor search's open list, whose order between equal totals is
    /// the push order ([`QuadHeap`]).
    corridor_open: QuadHeap,
}

impl Default for PathfindWorkspace {
    fn default() -> Self {
        Self {
            ground: ClosedLayer::default(),
            bridge: ClosedLayer::default(),
            ground_g: Vec::new(),
            bridge_g: Vec::new(),
            open: OpenList::new(OPEN_LIST_SIZE),
            corridor_open: QuadHeap::default(),
        }
    }
}

impl PathfindWorkspace {
    fn reset(&mut self, total_cells: usize, need_bridge: bool, need_tube_g: bool, widen: bool) {
        self.ground.begin(total_cells, PathDescriptor::UNVISITED);
        if need_bridge {
            self.bridge.begin(total_cells, PathDescriptor::UNVISITED);
        }
        if need_tube_g {
            if self.ground_g.len() < total_cells {
                self.ground_g.resize(total_cells, 0.0);
            }
            if need_bridge && self.bridge_g.len() < total_cells {
                self.bridge_g.resize(total_cells, 0.0);
            }
        }
        if widen {
            self.corridor_open.clear();
        } else {
            self.open.clear();
        }
    }
}

thread_local! {
    /// Thread-local reusable A* scratch. Safe because:
    ///   - each thread has its own (the batched path searches,
    ///     `movement::path_batch`, run A* on worker threads),
    ///   - A* never recursively invokes A* (no reentrancy),
    ///   - the workspace holds zero hashed sim state — pure scratch.
    /// `try_borrow_mut` panics with a clear message if either invariant is
    /// ever broken by a future refactor.
    static PATHFIND_WORKSPACE: RefCell<PathfindWorkspace> =
        RefCell::new(PathfindWorkspace::default());
}

/// Run `body` with exclusive mutable access to the thread-local A* workspace,
/// reset for a search over `total_cells` cells.
fn with_pathfind_workspace<R>(
    total_cells: usize,
    need_bridge: bool,
    need_tube_g: bool,
    widen: bool,
    body: impl FnOnce(&mut PathfindWorkspace) -> R,
) -> R {
    PATHFIND_WORKSPACE.with(|cell| {
        let mut ws = cell
            .try_borrow_mut()
            .expect("PATHFIND_WORKSPACE re-entered — A* is not allowed to call A* recursively");
        ws.reset(total_cells, need_bridge, need_tube_g, widen);
        body(&mut ws)
    })
}

thread_local! {
    /// The expansions this thread's finished searches ([`astar_search`])
    /// have made, for [`search_steps`].
    static SEARCH_STEPS: Cell<u64> = const { Cell::new(0) };
}

/// The expansions this thread's finished searches have made. VERA-only: the
/// path batch measures a search's work by the difference across it. Work
/// that waits on the worker pool may run other items on this thread, whose
/// searches would count too.
pub fn search_steps() -> u64 {
    SEARCH_STEPS.with(Cell::get)
}

/// The expansions between two asks of [`SearchFootEntry::keeps_searching`].
const PROGRESS_STRIDE: u32 = 128;

/// The expansions a search may make. `AStar_main_loop` takes its limit as an
/// argument and resolves a negative one to `0xFFF7` (`0x00429D51..0x00429D59`);
/// both callers (`0x004CBC1E`, `0x00504D9B`) pass -1. The loop tests it
/// before each node's goal test (`0x00429D6D..0x00429D79`).
pub const MAX_SEARCH_NODES: u32 = 0xFFF7;

/// A stock route found after exactly this many expansions is refused (`CMP
/// ECX,0x2710` at `0x0042A3E2`), whether at the goal or at the blocked-goal
/// tail.
const REFUSED_EXPANSION_COUNT: u32 = 10_000;

/// Code-2 (friendly moving) cost multipliers of `AStar_compute_edge_cost`
/// (`0x00429830`). See [`code2_multiplier`].
const CODE2_MULT_CLEARING: i32 = 1; // the class base: the chain clears
const CODE2_MULT_JAM: i32 = 4; // a nonzero urgency, or a jammed chain
const CODE2_MULT_ROUTE_AROUND: i32 = 1000; // urgency 2: route around

/// The objects the urgency-0 chain tests before it jams: its loop counter
/// runs to 10 (`0x00429978..0x0042997E`).
pub const CODE2_CHAIN_MAX_HOPS: usize = 10;

/// The code-2 multiplier of `AStar_compute_edge_cost @ 0x00429830`
/// (`0x00429878..0x004299A6`). A nonzero urgency (`PathfinderClass+0x3C`)
/// jams (4.0), and urgency 2 routes around (1000.0); urgency 0 asks
/// `chain_jams` whether the traffic ahead jams (4.0) or clears, keeping the
/// class base (1.0).
pub fn code2_multiplier<E>(
    urgency: u8,
    chain_jams: impl FnOnce() -> Result<bool, E>,
) -> Result<i32, E> {
    Ok(match urgency {
        0 if chain_jams()? => CODE2_MULT_JAM,
        0 => CODE2_MULT_CLEARING,
        2 => CODE2_MULT_ROUTE_AROUND,
        _ => CODE2_MULT_JAM,
    })
}

/// Temporary A* marker cost multiplier for `CellClass+0x140 & 0x40000`.
/// The original toggles this bit around one search; Rust models it as a
/// search-scoped overlay instead of mutating persistent `PathGrid` cells.
const SEARCH_MARKER_COST_MULTIPLIER: i32 = 4;

/// Search-scoped destination-cell cost overlay for the gamemd.exe temporary
/// `CellClass+0x140 & 0x40000` A* marker.
///
/// Marking uses XOR parity: toggling the same cell twice cancels it, matching
/// the original bitwise lifecycle and peer-path replay behavior.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchMarkerOverlay {
    /// The marked cells as `x << 16 | y`, ascending. A* asks about most
    /// candidates it creates, so a lookup is a binary search of one small
    /// array, and a cell outside the marked range is answered at once.
    cells: Vec<u32>,
}

impl SearchMarkerOverlay {
    pub fn new() -> Self {
        Self::default()
    }

    fn key(cell: (u16, u16)) -> u32 {
        u32::from(cell.0) << 16 | u32::from(cell.1)
    }

    #[inline]
    pub fn toggle(&mut self, cell: (u16, u16)) {
        match self.cells.binary_search(&Self::key(cell)) {
            Ok(at) => {
                self.cells.remove(at);
            }
            Err(at) => self.cells.insert(at, Self::key(cell)),
        }
    }

    #[inline]
    pub fn contains(&self, cell: (u16, u16)) -> bool {
        let key = Self::key(cell);
        match (self.cells.first(), self.cells.last()) {
            (Some(&first), Some(&last)) if (first..=last).contains(&key) => {
                self.cells.binary_search(&key).is_ok()
            }
            _ => false,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}

/// The chosen zone corridor and the graph that gives each cell its zone.
#[derive(Debug, Clone, Copy)]
pub struct HierarchyGate<'a> {
    pub route_zones: &'a ZoneLevelGraph,
    pub marked_zones: &'a MarkedZones,
    pub blocker_neighbor_counts: BlockerView<'a>,
    /// The start zone comes first.
    pub zone_route: &'a [ZoneId],
}

/// Furthest zone reached in route order and the first cell visited in it.
/// A failed strict search starts its retry flood there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteProgress {
    pub index: usize,
    pub cell: (u16, u16),
}

impl<'a> HierarchyGate<'a> {
    #[inline]
    fn allows(&self, x: u16, y: u16) -> bool {
        let zone = self.route_zones.zone_at(x, y);
        self.marked_zones.contains(&zone) || self.blocker_neighbor_counts.count_at(x, y) != 0
    }

    #[inline]
    fn flat_zones_for(&self, width: u16, height: u16) -> Option<&'a [ZoneId]> {
        (self.route_zones.width() == width
            && self.route_zones.height() == height
            && self.route_zones.cell_zone_ids().len() == usize::from(width) * usize::from(height))
        .then(|| self.route_zones.cell_zone_ids())
    }

    #[inline]
    fn flat_planes_for(&self, width: u16, height: u16) -> Option<(&'a [ZoneId], BlockerView<'a>)> {
        let zones = self.flat_zones_for(width, height)?;
        (self.blocker_neighbor_counts.dimensions() == (width, height))
            .then_some((zones, self.blocker_neighbor_counts))
    }

    /// A node created at `cell` in the route's next zone moves the progress
    /// there (`0x0042A159..0x0042A178`, every created node, the Tube exit's
    /// included). One zone at a time: the furthest zone is the one reached
    /// in route order. Residual: native reads the route word past its end
    /// (`+0xBE + index * 2`), a stale word an earlier, longer precheck left
    /// on the shared Pathfinder; here the route ends there. Trigger: a
    /// corridor search that reaches the goal's zone, fails, and gives a node
    /// in the zone that stale word names. Effect: the retry floods from an
    /// earlier cell. Frequency: rare; the search must fail after reaching the
    /// goal's zone. Also native sign-extends the cell's zone word, so a zone
    /// id from `0x8000` never matches; the corridor test above reads it
    /// unsigned too, and retail maps stay far below that many zones.
    #[inline]
    fn advance(&self, progress: &mut RouteProgress, cell: (u16, u16)) {
        let next = self.zone_route.get(progress.index + 1);
        if next == Some(&self.route_zones.zone_at(cell.0, cell.1)) {
            *progress = RouteProgress {
                index: progress.index + 1,
                cell,
            };
        }
    }
}

/// The direction tiebreaks `AStar_main_loop` adds to each compass edge (`FADD`
/// at `0x00429F96`): the binary32 table at `0x0081872C`, about 0.001 to 0.008.
/// Cardinals get lower values than diagonals, which stops path oscillation
/// when several routes tie. Index order matches [`DIRECTION_DELTAS`]: N, NE, E, SE,
/// S, SW, W, NW.
const DIR_TIEBREAK: [f32; 8] = [
    f32::from_bits(0x3a83_126f), // N   ≈0.001
    f32::from_bits(0x3ba3_d70a), // NE  ≈0.005
    f32::from_bits(0x3b03_126f), // E   ≈0.002
    f32::from_bits(0x3bc4_9ba6), // SE  ≈0.006
    f32::from_bits(0x3b44_9ba6), // S   ≈0.003
    f32::from_bits(0x3be5_6042), // SW  ≈0.007
    f32::from_bits(0x3b83_126f), // W   ≈0.004
    f32::from_bits(0x3c03_126f), // NW  ≈0.008
];

/// The double the closed-candidate test adds to the current g (`FADD` at
/// `0x00429EEC`, constant `0x007E37C0`): 1.009.
const CLOSED_RETRY_MARGIN: NativeF64Bits = NativeF64Bits::from_bits(0x3ff0_24dd_2f1a_9fbe);

/// A compass edge's cost (`0x00429F8A..0x00429F9D`): the class's
/// `AStar_compute_edge_cost` (`0x00429830`) cost, an exact small integer
/// (class base, code-2 override, ×4 marker), times `PathfinderClass+0x04`
/// plus the direction's tiebreak, stored as binary32. `+0x04` is the
/// constructor's 1.0 (`0x0042A6EB`), with no other writer, so its `FMUL`
/// changes nothing. Native controls: astar_structural_height.json
/// `edge_costs`.
#[inline]
fn compass_edge_cost(cost: i32, direction: usize) -> f32 {
    chop_sum_f32(cost as f32, DIR_TIEBREAK[direction])
}

/// A node's g and f (`AStar_create_node @ 0x0042A460`): g adds the edge to
/// the parent's g (`0x0042A529..0x0042A530`) and f adds g to the heuristic
/// (`0x0042A590..0x0042A59E`), each stored as binary32. Native controls:
/// astar_structural_height.json `node_costs`.
#[inline]
fn node_costs(
    parent_g: f32,
    edge: f32,
    cell: (u16, u16),
    goal: (u16, u16),
    sqrt_table: &[u32; 16_384],
) -> (f32, f32) {
    let g = chop_sum_f32(edge, parent_g);
    (g, chop_sum_f32(heuristic_in(cell, goal, sqrt_table), g))
}

/// The open list's order: `FCOMP` of two binary32 totals. Nothing else breaks
/// a tie; equal totals keep their place in the heap.
#[inline]
fn cheaper(a: &AStarNode, b: &AStarNode) -> bool {
    a.f_cost < b.f_cost
}

/// A closed candidate is asked about again when the g its node was created
/// with is at least the current node's g plus 1.009, summed on the x87
/// (`0x00429EE2..0x00429F31`). Native controls: astar_structural_height.json
/// `closed_retries`.
fn closed_candidate_retried(stored_g: f32, current_g: f32) -> bool {
    let load = |value: f32| {
        X87Chop53::load_f32(NativeF32Bits::from_bits(value.to_bits())).expect("finite g")
    };
    let margin = X87Chop53::load_f64(CLOSED_RETRY_MARGIN).expect("finite margin");
    X87Chop53::compare(load(stored_g), X87Chop53::add(load(current_g), margin)) != X87Ordering::Less
}

/// An open list the expansion loop holds its cheapest child back from: the
/// stock search's binary heap ([`OpenList`]), whose equal totals keep their
/// place in the array, or the corridor search's [`QuadHeap`], whose equal
/// totals leave in push order. [`offer_child`] and [`next_node`] decide the
/// same way for both.
trait OpenSet {
    /// The root's total, which the next take returns.
    fn root_total(&self) -> Option<f32>;
    fn insert(&mut self, node: AStarNode);
    fn take_first(&mut self) -> Option<AStarNode>;
    /// Insert `node` and take the root, which costs no more than it.
    fn swap_first(&mut self, node: AStarNode) -> AStarNode;
}

impl OpenSet for OpenList {
    #[inline]
    fn root_total(&self) -> Option<f32> {
        self.first().map(|root| root.f_cost)
    }

    #[inline]
    fn insert(&mut self, node: AStarNode) {
        self.push(node, cheaper);
    }

    #[inline]
    fn take_first(&mut self) -> Option<AStarNode> {
        self.pop(cheaper)
    }

    #[inline]
    fn swap_first(&mut self, node: AStarNode) -> AStarNode {
        self.replace_first(node, cheaper)
    }
}

impl OpenSet for QuadHeap {
    #[inline]
    fn root_total(&self) -> Option<f32> {
        self.first_total()
    }

    #[inline]
    fn insert(&mut self, node: AStarNode) {
        self.push(node);
    }

    #[inline]
    fn take_first(&mut self) -> Option<AStarNode> {
        self.pop()
    }

    #[inline]
    fn swap_first(&mut self, node: AStarNode) -> AStarNode {
        self.replace_first(node)
    }
}

/// The node an expansion makes is held while it is the cheapest so far; a
/// cheaper one takes its place and sends it to the open list
/// (`0x0042A037..0x0042A0CB`, the held child at `[ESP+0x1C]`).
#[inline]
fn offer_child<O: OpenSet>(held: &mut Option<AStarNode>, open: &mut O, child: AStarNode) {
    match held {
        Some(best) if child.f_cost < best.f_cost => {
            open.insert(std::mem::replace(best, child));
        }
        Some(_) => {
            open.insert(child);
        }
        None => *held = Some(child),
    }
}

/// The next node to expand (`0x0042A1B3..0x0042A3B5`): the held child, unless
/// the open list's root costs no more, which then gives way to it.
#[inline]
fn next_node<O: OpenSet>(held: Option<AStarNode>, open: &mut O) -> Option<AStarNode> {
    match held {
        Some(best) => match open.root_total() {
            Some(root) if root <= best.f_cost => Some(open.swap_first(best)),
            _ => Some(best),
        },
        None => open.take_first(),
    }
}

/// Threshold for ground vs bridge closed-list selection.
/// Binary: `abs(path_height - cell.height_level) < 2`, the `CMP EAX,0x1` at
/// `0x00429E75` inside the layer-flag block that starts at `0x00429E54`.
const BRIDGE_HEIGHT_THRESHOLD: u16 = 2;

/// Encode source cell index + bridge flag into came_from value.
/// The experimental 1024-square grid still fits below bit 20 (index <= 0xFFFFF).
const CAME_FROM_BRIDGE: u32 = 1 << 20;

/// AStar429E54 selects its closed list from the candidate's raw0x100 and
/// the CURRENT signed path height, before calling Foot+1AC. Walkability is a
/// different derived field and must not turn an unflagged ramp into a deck.
fn is_at_bridge_level(path_height: i16, cell: &PathCell) -> bool {
    selects_bridge_list(
        path_height,
        (cell.has_structural_bridge(), cell.signed_level()),
    )
}

/// [`is_at_bridge_level`] from the cell's structural flag and signed level.
fn selects_bridge_list(path_height: i16, (structural, level): (bool, i16)) -> bool {
    structural && path_height.abs_diff(level) >= BRIDGE_HEIGHT_THRESHOLD
}

fn initial_search_heights(
    start: &PathCell,
    start_layer: MovementLayer,
    goal: &PathCell,
    corrected_decks: [Option<i16>; 2],
) -> (i16, i16) {
    (
        if start_layer == MovementLayer::Bridge {
            corrected_decks[0].unwrap_or_else(|| start.signed_level() + 4)
        } else {
            start.signed_level()
        },
        if goal.has_structural_bridge() {
            corrected_decks[1].unwrap_or_else(|| goal.signed_level() + 4)
        } else {
            goal.signed_level()
        },
    )
}

/// Original42A18B compares the expanded node's current height, not the
/// initial source height; negative ground levels and level127+4 stay signed.
fn blocked_goal_height_matches(current: i16, goal: i16) -> bool {
    current.abs_diff(goal) <= 1
}

/// Original42A460 carries signed Cell+11B, optionally plus four, in a dword.
/// Keep that widened value: raw127 on a deck is131, not wrapped i8(-125).
pub fn compute_node_height(
    parent_height: i16,
    parent_cell: Option<&PathCell>,
    neighbor_cell: &PathCell,
    corrected_decks: [Option<i16>; 2],
) -> i16 {
    let Some(parent_cell) = parent_cell else {
        return parent_height;
    };
    let ground = neighbor_cell.signed_level();
    if !neighbor_cell.has_structural_bridge() {
        return ground;
    }
    let deck_height = corrected_decks[1].unwrap_or(ground + 4);
    let source_is_deck = parent_cell.has_structural_bridge()
        && parent_height == corrected_decks[0].unwrap_or_else(|| parent_cell.signed_level() + 4);
    let use_deck = if corrected_decks[1].is_some() {
        parent_height == deck_height && (!parent_cell.has_structural_bridge() || source_is_deck)
    } else if parent_cell.has_structural_bridge() {
        source_is_deck
    } else {
        (2..=4).contains(&(parent_height - ground))
    };
    if use_deck { deck_height } else { ground }
}

fn encode_from(cell_idx: usize, on_bridge: bool) -> u32 {
    debug_assert!(cell_idx < CAME_FROM_BRIDGE as usize);
    cell_idx as u32 | if on_bridge { CAME_FROM_BRIDGE } else { 0 }
}

fn decode_from(value: u32) -> (usize, bool) {
    (
        (value & !CAME_FROM_BRIDGE) as usize,
        value & CAME_FROM_BRIDGE != 0,
    )
}

/// gamemd tests the actual Cell pointer (`0x00429E19..0x00429E21`) before
/// its layer, zone and +1AC tests, for compass and tube candidates alike;
/// `astar_search` asks its closed lists first. This lookup must not stamp the
/// shared Dummy. Native controls: astar_structural_height.json. A compass
/// neighbour of an interior cell ([`ResolvedTerrainGrid::interior_cells`]) is
/// allocated, so the search skips the test for it.
fn search_cell_allocated(terrain: Option<&ResolvedTerrainGrid>, coord: (u16, u16)) -> bool {
    terrain.is_none_or(|terrain| {
        terrain
            .native_fixed_cell_index(coord.0 as i16, coord.1 as i16)
            .is_some()
    })
}

/// The first test an expansion of `cell` at path `height` makes of its
/// neighbour one `direction` away: whether it asks about it at all, and
/// whether its bridge closed list is the one selected. Closed-list selection
/// (`0x00429E54`) compares the CURRENT node's height with the candidate
/// ([`PathGrid::selects_bridge_list_at`]); Foot+1AC's own `0x004D9C60` list
/// choice stays local to the class. A neighbour off the grid is passed over,
/// and so is one closed in its selected list unless it is the goal: such a
/// cell never gets a node or ends the route here (the retry below only
/// re-asks gamemd's class and edge cost, a recorded residual), and every
/// test gamemd makes before its closed test only passes a candidate over.
#[inline(always)]
fn neighbour_test(
    grid: &PathGrid,
    ground: &ClosedLayer,
    bridge: &ClosedLayer,
    cell: (u16, u16),
    direction: usize,
    height: i16,
    goal: (u16, u16),
    terrain: Option<&ResolvedTerrainGrid>,
) -> (bool, bool) {
    let (dx, dy) = DIRECTION_DELTAS[direction];
    let (x, y) = (i32::from(cell.0) + dx, i32::from(cell.1) + dy);
    let width = i32::from(grid.width());
    let inside = (x >= 0) & (y >= 0) & (x < width) & (y < i32::from(grid.height()));
    // Off the grid, the bits read are the expanded cell's, and unused.
    let index = if inside {
        y * width + x
    } else {
        i32::from(cell.1) * width + i32::from(cell.0)
    } as usize;
    // Both lists' bits are read before the choice is known, so neither read
    // waits on the planes that make it.
    if inside
        && let Some(spans) = terrain.and_then(|t| t.bridge_spans())
        && let Some(step) = spans.step(
            cell,
            (x as u16, y as u16),
            height,
            [
                grid.signed_ground_level_at_index(
                    usize::from(cell.1) * usize::from(grid.width()) + usize::from(cell.0),
                ),
                grid.signed_ground_level_at_index(index),
            ],
        )
    {
        use crate::map::bridge_spans::Step;
        return match step {
            Step::Blocked => (false, false),
            Step::Deck(_) => (true, true),
            Step::Ground => (
                !ground.contains(index) || (x as u16, y as u16) == goal,
                false,
            ),
        };
    }
    let ground_closed = ground.contains(index);
    let bridge_closed = bridge.contains(index);
    let use_bridge = grid.selects_bridge_list_at(
        index,
        height,
        if inside { terrain } else { None },
        (x as u16, y as u16),
    );
    let closed = if use_bridge {
        bridge_closed
    } else {
        ground_closed
    };
    let is_goal = (x, y) == (i32::from(goal.0), i32::from(goal.1));
    (inside & (!closed | is_goal), use_bridge)
}

/// The compass direction of each one-cell step `(dx, dy)`, at
/// `(dy + 1) * 3 + (dx + 1)`; the centre is never read.
const STEP_DIRECTION: [u8; 9] = [7, 0, 1, 6, u8::MAX, 2, 5, 4, 3];

/// [`expansion_neighbours`] when the grid has zero structural bridges:
/// reads only `ground` (never touching `bridge` or `bridge_structural`).
///
/// A cell inside the grid's border has all eight neighbours on the grid, so
/// its closed bits are three runs of three: the row above, its own row and
/// the row below, one [`SearchTable::triple_closed`] each. The goal, the one
/// neighbour asked about even when closed, is next to the cell only when
/// both offsets are at most one, which one test settles for all eight.
/// Border cells take the per-direction path.
#[inline(always)]
fn expansion_neighbours_flat(
    grid: &PathGrid,
    ground: &ClosedLayer,
    cell: (u16, u16),
    goal: (u16, u16),
) -> u8 {
    let width = usize::from(grid.width());
    let (cx, cy) = (usize::from(cell.0), usize::from(cell.1));
    if cx == 0 || cy == 0 || cx + 1 >= width || cy + 1 >= usize::from(grid.height()) {
        return expansion_neighbours_flat_scalar(grid, ground, cell, goal);
    }
    let centre = cy * width + cx;
    // Bit 0 is the west cell of each run, bit 2 the east one.
    let above = ground.triple_closed(centre - width - 1);
    let row = ground.triple_closed(centre - 1);
    let below = ground.triple_closed(centre + width - 1);
    // Bits by direction, as `DIRECTION_DELTAS` orders them.
    let closed = ((above >> 1) & 1)
        | ((above >> 2) & 1) << 1
        | ((row >> 2) & 1) << 2
        | ((below >> 2) & 1) << 3
        | ((below >> 1) & 1) << 4
        | (below & 1) << 5
        | (row & 1) << 6
        | (above & 1) << 7;
    let mut asked = !closed;
    let (gx, gy) = (goal.0.abs_diff(cell.0), goal.1.abs_diff(cell.1));
    if gx <= 1 && gy <= 1 && (gx | gy) != 0 {
        let step = (usize::from(goal.1) + 1 - cy) * 3 + (usize::from(goal.0) + 1 - cx);
        asked |= 1 << STEP_DIRECTION[step];
    }
    debug_assert_eq!(
        asked,
        expansion_neighbours_flat_scalar(grid, ground, cell, goal),
        "the closed runs of {cell:?} disagree with its per-direction tests"
    );
    asked
}

/// [`expansion_neighbours_flat`] one direction at a time, for any cell.
#[inline(always)]
fn expansion_neighbours_flat_scalar(
    grid: &PathGrid,
    ground: &ClosedLayer,
    cell: (u16, u16),
    goal: (u16, u16),
) -> u8 {
    let width = i32::from(grid.width());
    let height = i32::from(grid.height());
    let cx = i32::from(cell.0);
    let cy = i32::from(cell.1);
    let gx = i32::from(goal.0);
    let gy = i32::from(goal.1);
    let base_idx = cy * width + cx;
    let mut asked = 0u8;
    for direction in 0..DIRECTION_DELTAS.len() {
        let (dx, dy) = DIRECTION_DELTAS[direction];
        let x = cx + dx;
        let y = cy + dy;
        let inside = (x >= 0) & (y >= 0) & (x < width) & (y < height);
        let index = if inside { y * width + x } else { base_idx } as usize;
        let closed = ground.contains(index);
        let is_goal = (x == gx) & (y == gy);
        asked |= u8::from(inside & (!closed | is_goal)) << direction;
    }
    asked
}

/// [`neighbour_test`] of every direction, as bits by direction
/// ([`DIRECTION_DELTAS`]): the neighbours the expansion asks about, and those
/// whose bridge closed list is selected.
#[inline(always)]
fn expansion_neighbours(
    grid: &PathGrid,
    ground: &ClosedLayer,
    bridge: &ClosedLayer,
    cell: (u16, u16),
    height: i16,
    goal: (u16, u16),
    terrain: Option<&ResolvedTerrainGrid>,
) -> (u8, u8) {
    let mut asked = 0;
    let mut bridge_lists = 0;
    for direction in 0..DIRECTION_DELTAS.len() {
        let (ask, use_bridge) =
            neighbour_test(grid, ground, bridge, cell, direction, height, goal, terrain);
        asked |= u8::from(ask) << direction;
        bridge_lists |= u8::from(use_bridge) << direction;
    }
    (asked, bridge_lists)
}

/// Configuration for the unified A* search.
pub struct AStarOptions<'a> {
    /// The Foot's `+0x1AC` (`0x00429F54`): the only terrain and object
    /// admission verdict, and the edge's cost class.
    pub foot_entry: &'a dyn SearchFootEntry,
    /// Search-scoped temporary marker overlay equivalent to
    /// `CellClass+0x140 & 0x40000`. Destination hits multiply normal compass
    /// edge cost, but do not change walkability or persistent pathgrid state.
    /// The live Foot search prepares this through the shared
    /// UpdateBridgePassability owner (0x0042ACF0, reached at 0x00429C1A)
    /// after wrapper/zone admission. A* and both finishing passes consume
    /// the transaction before it is discarded ahead of Foot Mark1.
    pub marker_overlay: Option<&'a SearchMarkerOverlay>,
    /// Code-2 urgency escalation (0 = look-ahead chain walk, 1 = traffic penalty,
    /// 2 = route around). Matches gamemd.exe PathfinderClass+0x3C.
    pub urgency: u8,
    /// Binary-style hierarchy marker gate. Present only when blocker-neighbor
    /// counts are also available for the same search.
    pub hierarchy_gate: Option<HierarchyGate<'a>>,
    /// The map's cells, for the allocated-Cell test and Tube edges.
    pub resolved_terrain: Option<&'a ResolvedTerrainGrid>,
}

impl<'a> AStarOptions<'a> {
    /// A search asking `foot_entry`, with no hierarchy gate, markers,
    /// urgency or map cells.
    pub fn new(foot_entry: &'a dyn SearchFootEntry) -> Self {
        Self {
            foot_entry,
            marker_overlay: None,
            urgency: 0,
            hierarchy_gate: None,
            resolved_terrain: None,
        }
    }
}

/// Candidate input at the shared Foot +1AC boundary. A* expands copied Cell
/// coordinates; finishing42B5AD/42BFB3/42C0B7 forwards its retained Cell pointer.
/// Retained Dummy identity must survive nested lookups changing its coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEntryCandidate {
    CopiedCoord((u16, u16)),
    RetainedNativeCell(crate::map::cell_index::NativeCellIdentity),
}

/// Arguments supplied by AStar429F37..429F54 to Foot +1AC. Heights are native
/// signed Cell levels, not leptons. A* supplies the expanded previous Cell;
/// native path finishing (`42B5B4`, `42BE20`) supplies NULL instead.
#[derive(Debug, Clone, Copy)]
pub struct SearchEntryQuery {
    pub from: Option<(u16, u16)>,
    pub candidate: SearchEntryCandidate,
    pub direction: i32,
    pub path_height: i32,
}

/// Inputs of AStar_main_loop's train arms, sampled from the searching Foot.
#[derive(Clone, Copy)]
pub struct TrainSearchPose {
    pub facing_octant: u8,
    pub level: i32,
}

pub trait SearchFootEntry {
    /// A bridge start at a crossing must use the mover's current support.
    fn start_level(&self) -> Option<i16> {
        None
    }
    /// Only the actual ordered cell carries a level. Intermediate searches
    /// (approach, followers, partial paths) choose their own heights.
    fn goal_deck_level(&self, _cell: (u16, u16)) -> Option<i16> {
        None
    }
    /// How many directions the mover can consume before asking again.
    /// Only movers opting into partial refinement may return a window.
    fn corridor_window(&self) -> Option<u16> {
        None
    }

    /// Tracked and wheeled drivers can use approach and lane preferences.
    fn corridor_driver(&self) -> bool {
        false
    }

    /// A paced group can agree on a small side step while leaving.
    fn coordinated_departure(&self) -> bool {
        false
    }

    /// Destination of a friendly driver on this layer. A stationary
    /// driver without an order reports its own cell.
    fn corridor_peer(&self, _pos: (u16, u16), _layer: MovementLayer) -> Option<(u16, u16)> {
        None
    }

    /// On stacked bridges the bridge occupant list covers several decks.
    fn deck_peer(&self, pos: (u16, u16), _level: i16) -> Option<(u16, u16)> {
        self.corridor_peer(pos, MovementLayer::Bridge)
    }

    /// A friendly unit with no movement order on this particular deck.
    fn parked_on_deck(&self, pos: (u16, u16), level: i16) -> bool {
        self.deck_peer(pos, level) == Some(pos)
    }

    /// Where any friendly driver on this layer is heading, including an
    /// allied player's and one ordered to an object rather than a cell.
    fn corridor_traffic(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
        self.corridor_peer(pos, layer)
    }

    /// Whether a friendly vehicle or soldier is parked in this cell.
    fn corridor_parked(&self, pos: (u16, u16), layer: MovementLayer) -> bool {
        self.corridor_traffic(pos, layer) == Some(pos)
    }

    /// Vehicle groups may widen the corridor early at a shared opening.
    fn passage(&self, _grid: &PathGrid, _start: (u16, u16), _goal: (u16, u16)) -> Option<Passage> {
        None
    }

    /// A train's body facing and its signed Location.Z in height levels.
    fn train_pose(&self) -> Option<TrainSearchPose> {
        None
    }

    fn classify(&self, query: SearchEntryQuery) -> Result<u8, String>;

    /// Fast-path classification for an interior compass edge on a regular
    /// terrain where both `from` and `candidate` are pre-verified real cell
    /// indices (avoiding per-edge coordinate-to-cell lookups and backstep
    /// verification). Default delegates to [`Self::classify`].
    fn classify_interior_step(
        &self,
        _from: crate::map::cell_index::NativeCellIdentity,
        _candidate: crate::map::cell_index::NativeCellIdentity,
        from_coord: (u16, u16),
        candidate_coord: (u16, u16),
        direction: i32,
        path_height: i32,
    ) -> Result<u8, String> {
        self.classify(SearchEntryQuery {
            from: Some(from_coord),
            candidate: SearchEntryCandidate::CopiedCoord(candidate_coord),
            direction,
            path_height,
        })
    }

    /// Successful-search finishing reads Foot4DC760 and House threat state.
    /// Missing providers are explicit, never a silently assumed coefficient.
    fn finishing_threat_coefficient(
        &self,
    ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
        Err("Foot finishing coefficient is unavailable".into())
    }
    fn finishing_house_threat(&self, _coord: (i16, i16)) -> Result<i32, String> {
        Err("Foot finishing House threat state is unavailable".into())
    }
    ///585F40 reads House+57E4 directly, without a Map lookup.
    fn hierarchy_house_threat(&self, _padded_index: i32) -> Result<i32, String> {
        Err("Foot hierarchy House threat state is unavailable".into())
    }
    /// The urgency-0 code-2 chain of `AStar_compute_edge_cost`
    /// (`0x00429886..0x00429984`) from the first object of `cell`'s `layer`
    /// list: whether the traffic ahead jams. It reads live objects, so a
    /// receiver without them has no answer.
    fn code2_chain_jams(&self, _cell: (u16, u16), _layer: MovementLayer) -> Result<bool, String> {
        Err("Foot code-2 chain is unavailable".into())
    }
    ///429C1A runs after wrapper admission. One transaction is retained through
    ///A* and both finishing passes; fixtures may supply their static overlay.
    fn prepare_search_markers(&self) -> Result<Option<(u8, &SearchMarkerOverlay)>, String> {
        Ok(None)
    }
    fn prepared_search_markers(&self) -> Option<&SearchMarkerOverlay> {
        None
    }
    /// Whether the Foot is a Unit (`WhatAmI` 1) whose type is `Passive=`
    /// (`UnitType+0xE0C`), which AStar reads once (`0x00429D2F..0x00429D4C`):
    /// such a search never takes the blocked-goal tail.
    fn is_passive_unit(&self) -> bool {
        false
    }
    /// VERA-only, never native: asked after every [`PROGRESS_STRIDE`]
    /// expansions with the expansions this cell search has made. `false`
    /// stops it, and no retry follows. A bounded corridor search that has
    /// found a stretch of real progress answers with it; any other search
    /// fails with [`PathSearchFailure::Stopped`]. The path batch stops a
    /// search at its request's expansion limit, and one whose answer its
    /// turn's budget cuts whatever the search finds.
    fn keeps_searching(&self, _expanded: u32) -> bool {
        true
    }
    /// VERA-only, never native: whether [`Self::keeps_searching`] may stop
    /// this search at an expansion limit. A bounded search gives up on its
    /// zone route after fewer tries, and a bounded corridor search keeps
    /// the stretch it would answer with if it is stopped.
    fn bounded_search(&self) -> bool {
        false
    }
}

impl<T: SearchFootEntry + ?Sized> SearchFootEntry for &T {
    fn start_level(&self) -> Option<i16> {
        (**self).start_level()
    }
    fn goal_deck_level(&self, cell: (u16, u16)) -> Option<i16> {
        (**self).goal_deck_level(cell)
    }
    #[inline]
    fn corridor_window(&self) -> Option<u16> {
        (**self).corridor_window()
    }
    #[inline]
    fn corridor_driver(&self) -> bool {
        (**self).corridor_driver()
    }
    #[inline]
    fn coordinated_departure(&self) -> bool {
        (**self).coordinated_departure()
    }
    #[inline]
    fn corridor_peer(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
        (**self).corridor_peer(pos, layer)
    }
    #[inline]
    fn deck_peer(&self, pos: (u16, u16), level: i16) -> Option<(u16, u16)> {
        (**self).deck_peer(pos, level)
    }
    #[inline]
    fn parked_on_deck(&self, pos: (u16, u16), level: i16) -> bool {
        (**self).parked_on_deck(pos, level)
    }
    #[inline]
    fn corridor_traffic(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
        (**self).corridor_traffic(pos, layer)
    }
    #[inline]
    fn corridor_parked(&self, pos: (u16, u16), layer: MovementLayer) -> bool {
        (**self).corridor_parked(pos, layer)
    }
    #[inline]
    fn passage(&self, grid: &PathGrid, start: (u16, u16), goal: (u16, u16)) -> Option<Passage> {
        (**self).passage(grid, start, goal)
    }
    #[inline]
    fn train_pose(&self) -> Option<TrainSearchPose> {
        (**self).train_pose()
    }
    #[inline]
    fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
        (**self).classify(query)
    }
    #[inline]
    fn classify_interior_step(
        &self,
        from: crate::map::cell_index::NativeCellIdentity,
        candidate: crate::map::cell_index::NativeCellIdentity,
        from_coord: (u16, u16),
        candidate_coord: (u16, u16),
        direction: i32,
        path_height: i32,
    ) -> Result<u8, String> {
        (**self).classify_interior_step(
            from,
            candidate,
            from_coord,
            candidate_coord,
            direction,
            path_height,
        )
    }
    #[inline]
    fn finishing_threat_coefficient(
        &self,
    ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
        (**self).finishing_threat_coefficient()
    }
    #[inline]
    fn finishing_house_threat(&self, coord: (i16, i16)) -> Result<i32, String> {
        (**self).finishing_house_threat(coord)
    }
    #[inline]
    fn hierarchy_house_threat(&self, padded_index: i32) -> Result<i32, String> {
        (**self).hierarchy_house_threat(padded_index)
    }
    #[inline]
    fn code2_chain_jams(&self, cell: (u16, u16), layer: MovementLayer) -> Result<bool, String> {
        (**self).code2_chain_jams(cell, layer)
    }
    #[inline]
    fn prepare_search_markers(&self) -> Result<Option<(u8, &SearchMarkerOverlay)>, String> {
        (**self).prepare_search_markers()
    }
    #[inline]
    fn prepared_search_markers(&self) -> Option<&SearchMarkerOverlay> {
        (**self).prepared_search_markers()
    }
    #[inline]
    fn is_passive_unit(&self) -> bool {
        (**self).is_passive_unit()
    }
    #[inline]
    fn keeps_searching(&self, expanded: u32) -> bool {
        (**self).keeps_searching(expanded)
    }
    #[inline]
    fn bounded_search(&self) -> bool {
        (**self).bounded_search()
    }
}

/// The mover facts every search entry carries: `urgency` drives the code-2
/// escalation, and `foot_entry` is the Foot's `+0x1AC` receiver.
///
/// This deliberately excludes `allow_zone_hierarchy` and `playfield_bounds`
/// (hierarchy admission, not per-neighbour cost) and both movement-zone
/// parameters: `mz` selects the zone map/hierarchy to consult, while
/// `movement_zone` is the mover's own zone, and `movement_zone.unwrap_or(mz)`
/// is the documented fallback between them.
#[derive(Clone, Copy)]
pub struct MoverSearchFacts<'a> {
    pub urgency: u8,
    pub foot_entry: &'a dyn SearchFootEntry,
}

/// Reconstruct a layered path from dual came_from arrays.
/// Walks backward from goal using `decode_from` to follow the parent chain
/// across ground/bridge transitions.
fn reconstruct_path_dual(
    ground: &ClosedLayer,
    bridge: &ClosedLayer,
    start_idx: usize,
    start_on_bridge: bool,
    goal_idx: usize,
    goal_on_bridge: bool,
    width: usize,
) -> Vec<LayeredPathStep> {
    reconstruct_with_spans(
        ground,
        bridge,
        start_idx,
        start_on_bridge,
        goal_idx,
        goal_on_bridge,
        width,
        None,
    )
}

// Only authored decks need sparse closed descriptors. A step from a deck
// keeps its exact level, including the last step onto its bank.
type SpanClosed = std::collections::BTreeMap<(usize, i16), PathDescriptor>;

#[allow(clippy::too_many_arguments)]
fn reconstruct_with_spans(
    ground: &ClosedLayer,
    bridge: &ClosedLayer,
    start_idx: usize,
    start_on_bridge: bool,
    goal_idx: usize,
    goal_on_bridge: bool,
    width: usize,
    spans: Option<(&SpanClosed, i16, i16)>,
) -> Vec<LayeredPathStep> {
    let mut height = spans.map_or(0, |(_, _, z)| z);
    let mut path = Vec::new();
    let mut current_idx = goal_idx;
    let mut current_bridge = goal_on_bridge;

    loop {
        let x = (current_idx % width) as u16;
        let y = (current_idx / width) as u16;
        let layer = if current_bridge {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let descriptor = if current_bridge {
            spans
                .and_then(|(closed, _, _)| closed.get(&(current_idx, height)).copied())
                .or_else(|| bridge.get(current_idx))
        } else {
            ground.get(current_idx)
        }
        .expect("path reconstruction reached a cell this search never closed");
        path.push(LayeredPathStep {
            rx: x,
            ry: y,
            layer,
            path_height: descriptor.height(),
        });

        height = descriptor.height();
        if current_idx == start_idx
            && current_bridge == start_on_bridge
            && spans.is_none_or(|(_, z, _)| height == z)
        {
            break;
        }

        let encoded = descriptor.parent_encoded();
        debug_assert_ne!(
            encoded,
            u32::MAX,
            "reconstruct_path_dual: hit unvisited cell at idx={} bridge={}",
            current_idx,
            current_bridge
        );
        let (parent_idx, parent_bridge) = decode_from(encoded);
        current_idx = parent_idx;
        current_bridge = parent_bridge;
    }

    path.reverse();
    path
}

/// Unified A* search with height-based bridge routing.
///
/// Matches gamemd.exe's single AStar_main_loop (0x00429a90). Uses dual closed
/// lists (ground/bridge) per cell, with closed-list selection based on the
/// CURRENT node's height vs neighbor's ground_level (not computed neighbor height).
///
/// Always returns `Vec<LayeredPathStep>` with per-cell layer info derived from
/// height comparison. Thin public wrappers extract `(u16, u16)` for callers that
/// don't need layer info.
///
/// Accepts blocked start cells: a unit standing in an impassable cell (e.g.
/// inside a building footprint) can still pathfind out via any walkable
/// neighbor. Refusal and unavailable live inputs remain distinct errors.
pub fn astar_search(
    grid: &PathGrid,
    requested_start: (u16, u16),
    start_layer: MovementLayer,
    requested_goal: (u16, u16),
    options: &AStarOptions<'_>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    astar_search_along_route_in::<_, false>(
        grid,
        requested_start,
        start_layer,
        requested_goal,
        options.foot_entry,
        options.marker_overlay,
        options.urgency,
        options.hierarchy_gate,
        options.resolved_terrain,
        None,
    )
}

/// [`astar_search`], monomorphized over the [`SearchFootEntry`] receiver so
/// production A* calls `FootSearchEntry::classify_interior_step` without
/// virtual dispatch, and writing to `progress` how far the search got along
/// the hierarchy gate's level-0 route. The runtime rule selects a separate
/// specialization so a stock search pays no per-neighbor widening checks.
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors native A* pathfinder entry signature"
)]
pub(super) fn astar_search_along_route_in<E: SearchFootEntry + ?Sized, const WIDEN: bool>(
    grid: &PathGrid,
    requested_start: (u16, u16),
    start_layer: MovementLayer,
    requested_goal: (u16, u16),
    foot_entry: &E,
    marker_overlay_opt: Option<&SearchMarkerOverlay>,
    urgency_opt: u8,
    hierarchy_gate: Option<HierarchyGate<'_>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    mut progress: Option<&mut RouteProgress>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    // AStar_main_loop (0x00429AA1..0x00429AEB) refuses a null endpoint
    // before asking the Foot about a neighbour. A packed coordinate can
    // alias a real cell; the closed list uses that cell's +0x24 coordinates
    // (0x00429C1F), while AStar_create_node (0x0042A54A) uses the raw goal
    // for its distance estimate.
    let resolve_endpoint = |coord: (u16, u16)| {
        let (x, y) = match resolved_terrain {
            Some(terrain) => {
                let index = terrain.native_fixed_cell_index(coord.0 as i16, coord.1 as i16)?;
                let (x, y) = terrain
                    .native_cell_coord(crate::map::cell_index::NativeCellIdentity::Real(index));
                (x as u16, y as u16)
            }
            None => coord,
        };
        grid.cell(x, y).map(|cell| ((x, y), cell))
    };
    let (start, start_cell) =
        resolve_endpoint(requested_start).ok_or(PathSearchFailure::CellSearchExhausted)?;
    let (goal, goal_cell) =
        resolve_endpoint(requested_goal).ok_or(PathSearchFailure::CellSearchExhausted)?;

    // Original429A90..429B5A widens signed levels before adding the bridge
    // offset. The goal's raw structural flag selects its height even when
    // its eventual Foot admission refuses it (the blocked-goal tail still runs).
    // Residual: the Aircraft (WhatAmI 2) arms at 0x00429AF9/0x00429B2A, which
    // keep the plain level at both ends, are not ported; no Aircraft reaches
    // FootClass::Find_Path, this search's one production caller.
    let corrected_deck = |coord, cell: &PathCell| {
        if !cell.has_structural_bridge() {
            return None;
        }
        resolved_terrain?.corrected_high_bridge_deck_level(coord)
    };
    let spans = resolved_terrain.and_then(|t| t.bridge_spans());
    let start_deck = spans
        .and_then(|s| s.at_level(start, foot_entry.start_level()?))
        .map(|d| d.level)
        .or_else(|| corrected_deck(start, start_cell));
    let ordered_deck = match foot_entry.goal_deck_level(goal) {
        Some(level) => Some(
            spans
                .and_then(|s| s.walkable_deck(goal, level))
                .ok_or(PathSearchFailure::CellSearchExhausted)?
                .level,
        ),
        None => None,
    };
    let (mut start_height, goal_height) = initial_search_heights(
        start_cell,
        start_layer,
        goal_cell,
        [
            start_deck,
            ordered_deck.or_else(|| {
                spans
                    .and_then(|s| {
                        let start_level = if start_layer == MovementLayer::Bridge {
                            start_deck?
                        } else {
                            start_cell.signed_level()
                        };
                        // Cell orders have no Z. Keep the current span when the goal
                        // lies on it, otherwise prefer a deck matching the approach.
                        let goal_deck = s.at_level(goal, start_level)?;
                        if start_layer == MovementLayer::Bridge {
                            s.deck(start, goal_deck.section.span)?;
                        }
                        Some(goal_deck.level)
                    })
                    .or_else(|| corrected_deck(goal, goal_cell))
            }),
        ],
    );
    // AStar_main_loop 0x00429B64..0x00429BB0: Location.Z / LevelHeight is
    // compared with the OnBridge-adjusted start; a structural rail may add
    // four more levels even when the Foot's OnBridge byte was clear. A fixed
    // deck is the level that rail stands at.
    let train = foot_entry.train_pose();
    let train_on_rail = start_cell.has_structural_bridge()
        && train.is_some_and(|pose| pose.level.abs_diff(i32::from(start_height)) > 2);
    if train_on_rail {
        start_height = start_deck.unwrap_or(start_height + 4);
    }
    if hierarchy_gate.is_some()
        && let Some(progress) = progress.as_deref_mut()
    {
        *progress = RouteProgress {
            index: 0,
            cell: requested_start,
        };
    }

    // 0x00429BF3..0x00429C0A: a start cell and height that are the goal's
    // skip the search, and AStar returns no route (0x0042A451).
    if requested_start == requested_goal && start_height == goal_height {
        return Err(PathSearchFailure::CellSearchExhausted);
    }

    // 0x00429C1A prepares the markers after endpoint admission. The Foot
    // retains the transaction for corridor retries and path finishing.
    let prepared = foot_entry
        .prepare_search_markers()
        .map_err(PathSearchFailure::CellEntryUnavailable)?;
    let (urgency, marker_overlay) = match prepared {
        Some((urgency, overlay)) => (urgency, (!overlay.is_empty()).then_some(overlay)),
        None => (
            urgency_opt,
            marker_overlay_opt.filter(|overlay| !overlay.is_empty()),
        ),
    };
    // --- Arrays ---
    let w = grid.width() as usize;
    let h = grid.height() as usize;
    let total_cells = w * h;
    // The start stamp compares just the two levels (0x00429C3B). A fixed
    // deck can sit at the ground's level, so there the layer decides.
    let start_on_bridge = if start_deck.is_some() {
        start_layer == MovementLayer::Bridge || train_on_rail
    } else {
        start_height > start_cell.signed_level()
    };
    let has_tubes = resolved_terrain.is_some_and(ResolvedTerrainGrid::has_tubes);
    let has_bridges = grid.has_structural_bridges();
    let need_bridge = has_bridges || start_on_bridge || train.is_some();
    let flat_mode = !need_bridge && !has_tubes;

    let mut expanded: u32 = 0;
    let found = with_pathfind_workspace(total_cells, need_bridge, has_tubes, WIDEN, |ws| {
        if flat_mode {
            astar_search_in_workspace::<E, WIDEN, true>(
                ws,
                grid,
                start,
                start_cell,
                start_layer,
                start_height,
                start_on_bridge,
                goal,
                goal_cell,
                goal_height,
                requested_goal,
                foot_entry,
                marker_overlay,
                urgency,
                hierarchy_gate,
                resolved_terrain,
                train,
                progress.as_deref_mut(),
                &mut expanded,
            )
        } else {
            astar_search_in_workspace::<E, WIDEN, false>(
                ws,
                grid,
                start,
                start_cell,
                start_layer,
                start_height,
                start_on_bridge,
                goal,
                goal_cell,
                goal_height,
                requested_goal,
                foot_entry,
                marker_overlay,
                urgency,
                hierarchy_gate,
                resolved_terrain,
                train,
                progress.as_deref_mut(),
                &mut expanded,
            )
        }
    });
    SEARCH_STEPS.with(|steps| steps.set(steps.get() + u64::from(expanded)));
    found
}

/// Inner A* expansion loop specialized for `WIDEN` (corridor vs stock) and
/// `FLAT` (no structural bridges, no tubes, ground start, no train).
#[allow(clippy::too_many_arguments)]
fn astar_search_in_workspace<E: SearchFootEntry + ?Sized, const WIDEN: bool, const FLAT: bool>(
    ws: &mut PathfindWorkspace,
    grid: &PathGrid,
    start: (u16, u16),
    start_cell: &PathCell,
    start_layer: MovementLayer,
    start_height: i16,
    start_on_bridge: bool,
    goal: (u16, u16),
    goal_cell: &PathCell,
    goal_height: i16,
    requested_goal: (u16, u16),
    foot_entry: &E,
    marker_overlay: Option<&SearchMarkerOverlay>,
    urgency: u8,
    hierarchy_gate: Option<HierarchyGate<'_>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    train: Option<TrainSearchPose>,
    mut progress: Option<&mut RouteProgress>,
    expanded: &mut u32,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    let w = grid.width() as usize;
    let sqrt_table = sqrt_approx_table_ref();
    let has_tubes = !FLAT && resolved_terrain.is_some_and(ResolvedTerrainGrid::has_tubes);
    let has_bridges = !FLAT && grid.has_structural_bridges();
    let corrected_deck = |coord, cell: &PathCell| {
        if !cell.has_structural_bridge() {
            return None;
        }
        resolved_terrain?.corrected_high_bridge_deck_level(coord)
    };
    let resolve_endpoint = |coord: (u16, u16)| {
        let (x, y) = match resolved_terrain {
            Some(terrain) => {
                let index = terrain.native_fixed_cell_index(coord.0 as i16, coord.1 as i16)?;
                let (x, y) = terrain
                    .native_cell_coord(crate::map::cell_index::NativeCellIdentity::Real(index));
                (x as u16, y as u16)
            }
            None => coord,
        };
        grid.cell(x, y).map(|cell| ((x, y), cell))
    };

    let bend = if WIDEN && (FLAT || !start_on_bridge) && foot_entry.corridor_driver() {
        corner::Bend::find(grid, resolved_terrain, foot_entry, start, goal)
    } else {
        None
    };
    // A gap scan can see an alley on the far side of the very wall
    // we need to round. Prefer a continuous lane along the visible face
    // until the corner. Keep real openings and bridges in charge elsewhere.
    let passage = if WIDEN && !bend.is_some_and(|bend| bend.open_turn()) {
        foot_entry.passage(grid, start, goal)
    } else {
        None
    };
    let bend = bend.filter(|_| passage.is_none());
    let shift = if WIDEN
        && foot_entry.coordinated_departure()
        && passage.is_none()
        && bend.is_none()
        && (FLAT || !start_on_bridge)
    {
        corner::Shift::find(foot_entry, grid, resolved_terrain, start, goal)
    } else {
        None
    };
    let mut gate = hierarchy_gate.filter(|_| passage.is_none() && bend.is_none());
    let flat_gate_zones =
        hierarchy_gate.and_then(|g| g.flat_zones_for(grid.width(), grid.height()));
    let mut flat_gate_planes = gate.and_then(|g| g.flat_planes_for(grid.width(), grid.height()));
    let favor_straight = WIDEN && corridor::distance(start, goal) > corridor::POSITIONING_RADIUS;
    let direct_steps = favor_straight
        && (FLAT
            || (start_layer == MovementLayer::Ground
                && !start_cell.has_structural_bridge()
                && !goal_cell.has_structural_bridge()));
    let follow_line = direct_steps
        && passage.is_none()
        && bend.is_none()
        && shift.is_none()
        && start.0 != goal.0
        && start.1 != goal.1
        && start.0.abs_diff(goal.0) != start.1.abs_diff(goal.1);
    let unit_edges: [f32; 8] = std::array::from_fn(|direction| compass_edge_cost(1, direction));
    let unit_turn_edges: [f32; 8] = if WIDEN {
        std::array::from_fn(|direction| chop_sum_f32(unit_edges[direction], corridor::TURN_COST))
    } else {
        [0.0; 8]
    };
    let mut traffic = None;
    let mut local_traffic =
        || *traffic.get_or_insert_with(|| corridor::traffic(foot_entry, grid, start, goal));
    let mut opposing = None;
    let mut opposing_ahead =
        || *opposing.get_or_insert_with(|| corridor::opposing_ahead(foot_entry, start, goal));
    let mut beside = None;
    let mut oncoming_beside =
        || *beside.get_or_insert_with(|| corridor::oncoming_beside(foot_entry, start, goal));
    let mut refine = if WIDEN {
        hierarchy_gate
            .zip(foot_entry.corridor_window())
            .and_then(|(gate, window)| corridor::Refinement::new(gate, start, goal, window))
    } else {
        None
    };
    let far_queue =
        WIDEN && urgency != 0 && favor_straight && foot_entry.corridor_window().is_some();
    let mut partial = if WIDEN && foot_entry.bounded_search() {
        hierarchy_gate
            .zip(foot_entry.corridor_window().filter(|&window| window > 0))
            .map(|(gate, window)| corridor::Partial::new(gate, start, goal, window))
    } else {
        None
    };

    let PathfindWorkspace {
        ref mut ground,
        ref mut bridge,
        ref mut ground_g,
        ref mut bridge_g,
        ref mut open,
        ref mut corridor_open,
    } = *ws;

    let start_idx = start.1 as usize * w + start.0 as usize;
    let goal_idx = goal.1 as usize * w + goal.0 as usize;
    let mut goal_closed_g = [0.0f32; 2];

    let start_desc_height = compute_node_height(start_height, None, start_cell, [None; 2]);
    let start_descriptor = PathDescriptor::new(u32::MAX, start_desc_height);
    let spans = resolved_terrain.and_then(|t| t.bridge_spans());
    let mut span_closed = SpanClosed::new();
    if start_on_bridge && spans.is_some_and(|s| s.at_level(start, start_height).is_some()) {
        span_closed.insert((start_idx, start_height), start_descriptor);
    }
    if !FLAT && start_on_bridge {
        bridge.set(start_idx, start_descriptor);
        if has_tubes {
            bridge_g[start_idx] = 0.0;
        } else if start_idx == goal_idx {
            goal_closed_g[1] = 0.0;
        }
    } else {
        ground.set(start_idx, start_descriptor);
        if has_tubes {
            ground_g[start_idx] = 0.0;
        } else if start_idx == goal_idx {
            goal_closed_g[0] = 0.0;
        }
    }

    if !FLAT && let Some(train) = train {
        for (direction, (dx, dy)) in DIRECTION_DELTAS.iter().enumerate() {
            if !(3..=5).contains(&train.facing_octant.abs_diff(direction as u8)) {
                continue;
            }
            let neighbour = (
                start.0.wrapping_add_signed(*dx as i16),
                start.1.wrapping_add_signed(*dy as i16),
            );
            if let Some(((x, y), cell)) = resolve_endpoint(neighbour) {
                let rear_idx = usize::from(y) * w + usize::from(x);
                if start_height > cell.signed_level() + 1 {
                    bridge.set(rear_idx, PathDescriptor::UNVISITED);
                    if has_tubes {
                        bridge_g[rear_idx] = 0.0;
                    } else if rear_idx == goal_idx {
                        goal_closed_g[1] = 0.0;
                    }
                } else {
                    ground.set(rear_idx, PathDescriptor::UNVISITED);
                    if has_tubes {
                        ground_g[rear_idx] = 0.0;
                    } else if rear_idx == goal_idx {
                        goal_closed_g[0] = 0.0;
                    }
                }
            }
        }
    }

    let mut current = AStarNode {
        f_cost: if WIDEN {
            corridor::priority(0.0, start, goal, None)
        } else {
            heuristic_in(start, requested_goal, sqrt_table)
        },
        g_cost: 0.0,
        x: start.0,
        y: start.1,
        height: start_desc_height,
        layer_and_dir: AStarNode::pack_layer_and_dir(!FLAT && start_on_bridge, IN_DIR_NONE),
        deferred: 0,
    };
    let passive_unit = foot_entry.is_passive_unit();
    let interior_cells = resolved_terrain
        .filter(|terrain| terrain.width() == grid.width() && terrain.height() == grid.height())
        .and_then(ResolvedTerrainGrid::interior_cells);
    let mut approaching_bridge = None;
    let mut bridge_guide = if !FLAT {
        resolved_terrain
            .filter(|_| {
                has_bridges && foot_entry.corridor_driver() && !goal_cell.has_structural_bridge()
            })
            .map(|terrain| bridge_route::Guide::new(grid, terrain, foot_entry, goal))
    } else {
        None
    };
    let has_modifiers =
        bridge_guide.is_some() || shift.is_some() || bend.is_some() || passage.is_some();
    let wi = w as isize;
    let dir_idx_deltas: [isize; 8] = std::array::from_fn(|dir| {
        let (dx, dy) = DIRECTION_DELTAS[dir];
        dy as isize * wi + dx as isize
    });
    let reconstruct =
        |ground: &ClosedLayer, bridge: &ClosedLayer, tail: AStarNode, closed: &SpanClosed| {
            if spans.is_some() {
                return reconstruct_with_spans(
                    ground,
                    bridge,
                    start_idx,
                    start_on_bridge,
                    tail.y as usize * w + tail.x as usize,
                    tail.on_bridge(),
                    w,
                    Some((closed, start_height, tail.height)),
                );
            }
            reconstruct_path_dual(
                ground,
                bridge,
                start_idx,
                !FLAT && start_on_bridge,
                tail.y as usize * w + tail.x as usize,
                !FLAT && tail.on_bridge(),
                w,
            )
        };

    // --- Main loop ---
    let tail = 'search: loop {
        let cx = current.x;
        let cy = current.y;
        let c_idx = cy as usize * w + cx as usize;
        let (cur_cell, cur_deck) = if !FLAT && has_bridges {
            let cell = grid.cell(cx, cy).unwrap_or(&DEFAULT_BLOCKED_CELL);
            (cell, corrected_deck((cx, cy), cell))
        } else {
            (&DEFAULT_BLOCKED_CELL, None)
        };
        let on_bridge = !FLAT && current.on_bridge();

        if *expanded >= MAX_SEARCH_NODES {
            log::warn!(
                "A* search exhausted {} nodes without finding path from ({},{}) to ({},{})",
                MAX_SEARCH_NODES,
                start.0,
                start.1,
                goal.0,
                goal.1,
            );
            return Err(PathSearchFailure::CellSearchExhausted);
        }

        if (cx, cy) == goal && current.height == goal_height {
            break 'search current;
        }
        if WIDEN
            && let Some(plan) =
                refine.take_if(|plan| plan.reached_at(&current, c_idx, flat_gate_zones))
        {
            let path = reconstruct(ground, bridge, current, &span_closed);
            if plan.advances(&path) {
                return Ok(path);
            }
        }
        if WIDEN && let Some(partial) = &mut partial {
            partial.settle_at(&current, c_idx, flat_gate_zones);
        }

        let mut held = None;
        let mut deferred = 0;
        let prev_dir = current.in_dir();
        let preferred = (follow_line && !on_bridge).then(|| {
            let incoming = DIRECTION_DELTAS.get(usize::from(prev_dir)).copied();
            corridor::line_step(start, (cx, cy), goal, incoming)
        });
        let fallback_previous = if favor_straight && (w < 3 || prev_dir == IN_DIR_TUBE) {
            let layer = if on_bridge { &*bridge } else { &*ground };
            span_closed
                .get(&(c_idx, current.height))
                .copied()
                .or_else(|| layer.get(c_idx))
                .map(PathDescriptor::parent_encoded)
                .filter(|&parent| parent != u32::MAX)
                .map(|parent| decode_from(parent).0)
        } else {
            None
        };

        // --- Neighbor expansion ---
        let (mut asked, bridge_lists) = if !FLAT && has_bridges {
            expansion_neighbours(
                grid,
                ground,
                bridge,
                (cx, cy),
                current.height,
                goal,
                resolved_terrain,
            )
        } else {
            (expansion_neighbours_flat(grid, ground, (cx, cy), goal), 0)
        };
        if WIDEN && current.deferred != 0 {
            asked &= current.deferred;
            gate = None;
            flat_gate_planes = None;
        }
        let interior = interior_cells.is_some_and(|cells| cells.contains_index(c_idx));
        let mut tube = if has_tubes && (!WIDEN || current.deferred == 0) {
            resolved_terrain
                .and_then(|terrain| terrain.tube_at_cell(cx, cy))
                .and_then(|tube| resolve_endpoint(tube.exit))
                .map(|(coord, cell)| (coord, is_at_bridge_level(current.height, cell)))
        } else {
            None
        };
        loop {
            let (dir_index, (nx, ny), n_idx, neighbor_use_bridge) = if asked != 0 {
                let dir = asked.trailing_zeros() as usize;
                asked &= asked - 1;
                let (dx, dy) = DIRECTION_DELTAS[dir];
                let coord = ((i32::from(cx) + dx) as u16, (i32::from(cy) + dy) as u16);
                let n_idx = (c_idx as isize + dir_idx_deltas[dir]) as usize;
                debug_assert_eq!(n_idx, usize::from(coord.1) * w + usize::from(coord.0));
                (dir, coord, n_idx, !FLAT && (bridge_lists >> dir & 1 != 0))
            } else if !FLAT && let Some((coord, use_bridge)) = tube.take() {
                (
                    8,
                    coord,
                    usize::from(coord.1) * w + usize::from(coord.0),
                    use_bridge,
                )
            } else {
                break;
            };
            debug_assert!(
                dir_index == 8
                    || if !FLAT && has_bridges {
                        neighbour_test(
                            grid,
                            ground,
                            bridge,
                            (cx, cy),
                            dir_index,
                            current.height,
                            goal,
                            resolved_terrain,
                        ) == (true, neighbor_use_bridge)
                    } else {
                        !neighbor_use_bridge && (!ground.contains(n_idx) || n_idx == goal_idx)
                    },
                "an earlier neighbour changed the test of direction {dir_index}"
            );
            let span_step = if !FLAT && dir_index < 8 {
                spans.and_then(|s| {
                    s.step(
                        (cx, cy),
                        (nx, ny),
                        current.height,
                        [
                            cur_cell.signed_level(),
                            grid.signed_ground_level_at_index(n_idx),
                        ],
                    )
                })
            } else {
                None
            };
            let explicit_deck = matches!(span_step, Some(crate::map::bridge_spans::Step::Deck(_)));
            if explicit_deck && span_closed.contains_key(&(n_idx, current.height)) {
                continue;
            }
            let is_goal = n_idx == goal_idx;
            let closed_g = if !explicit_deck && (is_goal || (!FLAT && dir_index == 8)) {
                let closed = if !FLAT && neighbor_use_bridge {
                    bridge.contains(n_idx)
                } else {
                    ground.contains(n_idx)
                };
                if closed {
                    Some(if has_tubes {
                        if neighbor_use_bridge {
                            bridge_g[n_idx]
                        } else {
                            ground_g[n_idx]
                        }
                    } else {
                        goal_closed_g[usize::from(!FLAT && neighbor_use_bridge)]
                    })
                } else {
                    None
                }
            } else {
                None
            };
            debug_assert!(
                !interior || search_cell_allocated(resolved_terrain, (nx, ny)),
                "an interior cell's neighbour ({nx},{ny}) is allocated"
            );
            if !interior && !search_cell_allocated(resolved_terrain, (nx, ny)) {
                continue;
            }

            if let Some(gate) = gate
                && !neighbor_use_bridge
                && !match flat_gate_planes {
                    Some((zones, blockers)) => {
                        gate.marked_zones.contains(&zones[n_idx]) || blockers.at_index(n_idx) != 0
                    }
                    None => gate.allows(nx, ny),
                }
            {
                if !WIDEN {
                    continue;
                }
                if (FLAT || dir_index < 8) && !is_goal {
                    let direct = direct_steps
                        && !on_bridge
                        && preferred.map_or_else(
                            || corridor::direct_step((cx, cy), (nx, ny), goal),
                            |step| step == (nx, ny),
                        )
                        && local_traffic() != corridor::Traffic::Other;
                    if !direct {
                        deferred |= 1 << dir_index;
                        continue;
                    }
                }
            }

            if closed_g.is_some_and(|stored_g| !closed_candidate_retried(stored_g, current.g_cost))
            {
                continue;
            }

            let cost_class = if interior && (FLAT || dir_index < 8) {
                use crate::map::cell_index::NativeCellIdentity::Real;
                debug_assert_eq!(
                    resolved_terrain.and_then(|t| t.native_fixed_cell_index(nx as i16, ny as i16)),
                    Some(n_idx),
                    "interior compass neighbor index matches regular grid"
                );
                foot_entry
                    .classify_interior_step(
                        Real(c_idx),
                        Real(n_idx),
                        (cx, cy),
                        (nx, ny),
                        dir_index as i32,
                        i32::from(current.height),
                    )
                    .map_err(PathSearchFailure::CellEntryUnavailable)?
            } else {
                foot_entry
                    .classify(SearchEntryQuery {
                        from: Some((cx, cy)),
                        candidate: SearchEntryCandidate::CopiedCoord((nx, ny)),
                        direction: dir_index as i32,
                        path_height: i32::from(current.height),
                    })
                    .map_err(PathSearchFailure::CellEntryUnavailable)?
            };
            if cost_class >= 7 {
                if is_goal
                    && !passive_unit
                    && blocked_goal_height_matches(current.height, goal_height)
                {
                    if c_idx == start_idx && on_bridge == (!FLAT && start_on_bridge) {
                        return Err(PathSearchFailure::CellSearchExhausted);
                    }
                    break 'search current;
                }
                continue;
            }
            if closed_g.is_some() {
                continue;
            }

            let neighbor_height = if explicit_deck {
                current.height
            } else if FLAT || !has_bridges || span_step.is_some() {
                grid.signed_ground_level_at_index(n_idx)
            } else {
                let neighbor_cell = grid.cell(nx, ny).unwrap_or(&DEFAULT_BLOCKED_CELL);
                compute_node_height(
                    current.height,
                    Some(cur_cell),
                    neighbor_cell,
                    [cur_deck, corrected_deck((nx, ny), neighbor_cell)],
                )
            };

            let mut via = None;
            let edge = if !FLAT && dir_index == 8 {
                f32::from(cx.abs_diff(nx).max(cy.abs_diff(ny)))
            } else {
                let cost_class = if !FLAT && train.is_some() {
                    0
                } else {
                    cost_class
                };
                let turn = if !favor_straight {
                    false
                } else if prev_dir < 8 && w >= 3 {
                    dir_index != usize::from(prev_dir)
                } else if prev_dir == IN_DIR_NONE {
                    false
                } else {
                    fallback_previous.is_some_and(|prev| prev + n_idx != 2 * c_idx)
                };
                debug_assert_eq!(
                    turn,
                    favor_straight
                        && span_closed
                            .get(&(c_idx, current.height))
                            .copied()
                            .or_else(|| (if on_bridge { &*bridge } else { &*ground }).get(c_idx))
                            .map(PathDescriptor::parent_encoded)
                            .filter(|&parent| parent != u32::MAX)
                            .map(|parent| decode_from(parent).0)
                            .is_some_and(|prev| prev + n_idx != 2 * c_idx),
                    "packed incoming direction turn check diverged"
                );
                if cost_class == 0 && marker_overlay.is_none() && !has_modifiers {
                    if turn {
                        unit_turn_edges[dir_index]
                    } else {
                        unit_edges[dir_index]
                    }
                } else {
                    let approach = passage.as_ref().filter(|_| !neighbor_use_bridge);
                    let advancing = cost_class == 2
                        && favor_straight
                        && passage.is_none()
                        && !on_bridge
                        && !neighbor_use_bridge
                        && corridor::distance((nx, ny), goal) < corridor::distance((cx, cy), goal);
                    let in_step = advancing
                        && (shift.is_some() || local_traffic() == corridor::Traffic::Formation);
                    let nearby_slot = || {
                        foot_entry
                            .corridor_peer((nx, ny), MovementLayer::Ground)
                            .is_some_and(|p| {
                                p != (nx, ny)
                                    && p != goal
                                    && corridor::distance(p, goal) <= corridor::POSITIONING_RADIUS
                            })
                    };
                    let converging = advancing
                        && !in_step
                        && urgency == 2
                        && corridor::distance(start, (nx, ny)) > 2
                        && nearby_slot();
                    let deck =
                        !FLAT && (on_bridge || neighbor_use_bridge) && bridge_guide.is_some();
                    let queued = cost_class == 2
                        && (deck
                            || in_step
                            || converging
                            || (bend.is_some()
                                && foot_entry
                                    .corridor_peer((nx, ny), MovementLayer::Ground)
                                    .is_some_and(|dest| {
                                        dest != (nx, ny) && corridor::distance(dest, goal) <= 12
                                    }))
                            || ((approach.is_some() || bend.is_some())
                                && passage::wait_for_traffic(urgency, c_idx == start_idx))
                            || (far_queue
                                && corridor::distance(start, (nx, ny))
                                    > corridor::POSITIONING_RADIUS));
                    let mut cost = CLASS_BASE[usize::from(cost_class)];
                    if queued {
                        if !in_step
                            && !deck
                            && bend.is_none()
                            && !approach.is_some_and(|p| p.files().is_some())
                        {
                            cost += 1;
                        }
                    } else if cost_class == 2 {
                        let list = if neighbor_use_bridge {
                            MovementLayer::Bridge
                        } else {
                            MovementLayer::Ground
                        };
                        cost *= code2_multiplier(urgency, || {
                            foot_entry.code2_chain_jams((nx, ny), list)
                        })
                        .map_err(PathSearchFailure::CellEntryUnavailable)?;
                    }

                    if !queued {
                        cost = apply_search_marker_cost(cost, marker_overlay, (nx, ny));
                        if WIDEN
                            && cost_class == 2
                            && urgency == 2
                            && (FLAT || (!start_on_bridge && !on_bridge && !neighbor_use_bridge))
                        {
                            if !FLAT
                                && has_bridges
                                && *approaching_bridge.get_or_insert_with(|| {
                                    foot_entry.corridor_driver()
                                        && Passage::bridge_ahead(grid, start, goal, passage::RADIUS)
                                })
                            {
                                if nearby_slot() {
                                    cost = cost.min(CODE2_MULT_JAM * SEARCH_MARKER_COST_MULTIPLIER);
                                }
                            } else if favor_straight
                                && corridor::moving_column(foot_entry, start, goal, (nx, ny))
                                && !oncoming_beside()
                                && !(foot_entry
                                    .code2_chain_jams((nx, ny), MovementLayer::Ground)
                                    .map_err(PathSearchFailure::CellEntryUnavailable)?
                                    && opposing_ahead())
                            {
                                cost = cost.min(2 * CODE2_MULT_JAM);
                            }
                        }
                    }
                    let mut edge = match (cost, turn) {
                        (1, false) => unit_edges[dir_index],
                        (1, true) => unit_turn_edges[dir_index],
                        (_, false) => compass_edge_cost(cost, dir_index),
                        (_, true) => {
                            chop_sum_f32(compass_edge_cost(cost, dir_index), corridor::TURN_COST)
                        }
                    };
                    if !FLAT
                        && (on_bridge || neighbor_use_bridge)
                        && let Some(guide) = &mut bridge_guide
                    {
                        let level = if on_bridge {
                            current.height
                        } else {
                            neighbor_height
                        };
                        edge +=
                            guide.cost((cx, cy), (nx, ny), on_bridge, neighbor_use_bridge, level);
                    }
                    if let Some(shift) = &shift {
                        edge += shift.cost((nx, ny));
                    }
                    if let Some(bend) = &bend
                        && !neighbor_use_bridge
                    {
                        let (turn_cost, estimate) = bend.cost((nx, ny), goal);
                        via = estimate;
                        edge += turn_cost as f32;
                    }
                    if let Some(passage) = approach {
                        let (lane_cost, estimate) = passage.approach((nx, ny));
                        via = estimate;
                        edge += lane_cost as f32;
                    }
                    edge
                }
            };
            let (g_cost, f_cost) = if WIDEN {
                let g = chop_sum_f32(edge, current.g_cost);
                let mut priority = corridor::priority(g, (nx, ny), goal, via);
                // Break equal-distance ties even across a turn. Keep the
                // paid costs, traffic penalties and approach lanes intact.
                if preferred == Some((nx, ny)) && !neighbor_use_bridge && dir_index < 8 {
                    priority -= 2.0 * corridor::TURN_COST;
                }
                (g, priority)
            } else {
                node_costs(current.g_cost, edge, (nx, ny), requested_goal, sqrt_table)
            };

            let packed = PathDescriptor::new(encode_from(c_idx, on_bridge), neighbor_height);
            if explicit_deck {
                span_closed.insert((n_idx, neighbor_height), packed);
            } else if !FLAT && neighbor_use_bridge {
                bridge.set(n_idx, packed);
                if has_tubes {
                    bridge_g[n_idx] = g_cost;
                } else if is_goal {
                    goal_closed_g[1] = g_cost;
                }
            } else {
                ground.set(n_idx, packed);
                if has_tubes {
                    ground_g[n_idx] = g_cost;
                } else if is_goal {
                    goal_closed_g[0] = g_cost;
                }
            }
            let child_in_dir = if !FLAT && dir_index == 8 {
                IN_DIR_TUBE
            } else {
                dir_index as u8
            };
            let child = AStarNode {
                f_cost,
                g_cost,
                x: nx,
                y: ny,
                height: neighbor_height,
                layer_and_dir: AStarNode::pack_layer_and_dir(neighbor_use_bridge, child_in_dir),
                deferred: 0,
            };
            if WIDEN {
                offer_child(&mut held, corridor_open, child);
            } else {
                offer_child(&mut held, open, child);
            }
            if let (Some(gate), Some(progress)) = (hierarchy_gate, progress.as_deref_mut()) {
                gate.advance(progress, (nx, ny));
            }
        }

        if WIDEN && deferred != 0 {
            corridor_open.push(corridor::boundary(current, deferred));
        }
        *expanded += 1;
        if (*expanded).is_multiple_of(PROGRESS_STRIDE) && !foot_entry.keeps_searching(*expanded) {
            if let Some(partial) = &partial
                && let Some(end) = partial.end()
            {
                let path = reconstruct(ground, bridge, end, &span_closed);
                if partial.advances(&path) {
                    return Ok(path);
                }
            }
            return Err(PathSearchFailure::Stopped);
        }
        let next = if WIDEN {
            next_node(held, corridor_open)
        } else {
            next_node(held, open)
        };
        current = next.ok_or(PathSearchFailure::CellSearchExhausted)?;
    };

    if (!WIDEN && *expanded == REFUSED_EXPANSION_COUNT) || *expanded == 0 {
        return Err(PathSearchFailure::CellSearchExhausted);
    }
    Ok(reconstruct(ground, bridge, tail, &span_closed))
}

/// `AStar_compute_edge_cost`'s class bases, the binary32 table at `0x0081870C`
/// (read at `0x00429848`, its only reader), as the integers they are.
const CLASS_BASE: [i32; 8] = [1, 1000, 1, 1, 60, 20, 8, 10_000];

/// Per-cell walkability and bridge metadata for pathfinding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathCell {
    pub ground_walkable: bool,
    pub bridge_walkable: bool,
    /// True only for cells stamped with the authoritative high-bridge structural flag.
    /// Ramp/transition cells may be bridge-walkable for A* without being structural.
    pub bridge_structural: bool,
    pub bridge_marker_0x80: bool,
    pub transition: bool,
    pub ground_level: u8,
    pub bridge_deck_level: u8,
    /// Per-cell ramp/slope index (1-20 = canonical ramp direction; 0 = cliff or no ramp).
    /// Sourced from the TMP tile `ramp_type` byte via `ResolvedTerrainCell.slope_type`.
    /// Read by the A* height-diff legality gate for diff-1 transitions.
    pub slope_type: u8,
    /// CellClass+0x116 equivalent for low bridge/tube cells.
    pub tube_index: Option<TubeId>,
    /// True when this cell has a valid tube index and final YR CellClass LandType 10.
    pub low_bridge_tube_cell: bool,
}

/// Sub-cell bits an infantryman can actually stand in.
///
/// Retail terrain objects write only sub-cells 2/3/4 into the ground occupation
/// plane, and the infantry cell-entry gate refuses the cell only when **all
/// three** are set. Any partial pattern leaves the cell enterable and the
/// sub-cell allocator picks a free slot. Stock `rulesmd.ini` gives 56 of 60
/// temperate terrain types `TemperateOccupationBits=4` (a single bit), so most
/// tree cells hold two infantry; only `=7` closes the cell.
#[cfg(any(test, feature = "test-support"))]
pub const INFANTRY_SUBCELL_MASK: u8 = 0x1C;

/// Whether a terrain object with these cell-plane bits closes the cell to infantry.
#[cfg(any(test, feature = "test-support"))]
fn terrain_object_blocks_infantry(cell_bits: u8) -> bool {
    cell_bits & INFANTRY_SUBCELL_MASK == INFANTRY_SUBCELL_MASK
}

impl PathCell {
    #[inline]
    pub fn bridge_deck_level_if_any(&self) -> Option<u8> {
        self.bridge_walkable.then_some(self.bridge_deck_level)
    }

    #[inline]
    pub fn has_structural_bridge(&self) -> bool {
        self.bridge_structural
    }

    #[inline]
    pub fn signed_level(&self) -> i16 {
        self.ground_level as i8 as i16
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn effective_cell_z_for_layer(&self, layer: MovementLayer) -> u8 {
        match layer {
            MovementLayer::Bridge => self.bridge_deck_level_if_any().unwrap_or(self.ground_level),
            MovementLayer::Ground | MovementLayer::Air | MovementLayer::Underground => {
                self.ground_level
            }
        }
    }
}

/// Default ground-only cell: walkable, no bridges, level 0.
#[cfg(any(test, feature = "test-support"))]
const DEFAULT_WALKABLE_CELL: PathCell = PathCell {
    ground_walkable: true,
    bridge_walkable: false,
    bridge_structural: false,
    bridge_marker_0x80: false,
    transition: false,
    ground_level: 0,
    bridge_deck_level: 0,
    slope_type: 0,
    tube_index: None,
    low_bridge_tube_cell: false,
};

/// Default blocked cell: not walkable, no bridges, level 0.
const DEFAULT_BLOCKED_CELL: PathCell = PathCell {
    ground_walkable: false,
    bridge_walkable: false,
    bridge_structural: false,
    bridge_marker_0x80: false,
    transition: false,
    ground_level: 0,
    bridge_deck_level: 0,
    slope_type: 0,
    tube_index: None,
    low_bridge_tube_cell: false,
};

/// Unified walkability grid for pathfinding.
///
/// Each cell stores ground walkability, bridge walkability, transition flags,
/// and height levels. A* reads only the heights and bridge flags, for its node
/// heights and closed lists; whether a cell may be entered is the Foot's
/// `+0x1AC` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathGrid {
    cells: Vec<PathCell>,
    width: u16,
    height: u16,
    /// Per-cell terrain-object sub-cell occupation, already shifted into
    /// cell-plane bits (`0x04|0x08|0x10`). Retail terrain occupation is a
    /// sub-cell mask, not a whole-cell block, and only infantry read it.
    /// Empty when the grid was not built from resolved terrain; every cell then
    /// reads 0 and infantry fall back to `ground_walkable`.
    terrain_object_cell_bits: Vec<u8>,
    /// `ground_walkable` recomputed as if the cell held no terrain object.
    /// Same emptiness rule as `terrain_object_cell_bits`.
    ground_walkable_without_terrain_object: Vec<bool>,
    /// Every cell's `ground_level` in cell order, kept by each cell writer,
    /// so sight's line of sight borrows the plane
    /// ([`Self::ground_height_grid`]) instead of copying it per reveal.
    ground_levels: Vec<u8>,
    /// Every cell's `bridge_structural`, one bit per cell in cell order (bit
    /// `index % 64` of word `index / 64`), kept beside `ground_levels`, so
    /// A* chooses a candidate's closed list from a plane that stays in the
    /// fastest caches, reading the level only for a structural cell
    /// ([`Self::selects_bridge_list_at`]).
    bridge_structural: Vec<u64>,
    /// Number of cells with `bridge_structural == true`; when 0, A* skips the
    /// bridge closed layer and structural-bridge plane completely.
    structural_bridge_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayeredPathStep {
    pub rx: u16,
    pub ry: u16,
    pub layer: MovementLayer,
    /// Accepted descriptor height, preserved through reconstruction. This is
    /// not necessarily the cell ground level or a resampled bridge layer.
    path_height: i16,
}

impl LayeredPathStep {
    /// Native `42AA90` copies this descriptor's height to its outgoing edge.
    /// Both finishing passes preserve that array even when directions compact.
    #[inline]
    pub fn path_height(self) -> i16 {
        self.path_height
    }
}

/// Shared scalar projection used during map construction and synchronous Recalc.
/// Derived path state is separate from structure occupancy and zone history.
/// `overlays` supplies the live bridge sprite a deck without bit0x100 needs.
fn project_terrain_path_cell<O: BridgeOverlayLookup>(
    cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
    overlays: Option<&O>,
) -> (PathCell, u8, bool) {
    let bridge_structural = cell.bridge_facts.has_structural_bridge()
        || (cell.has_bridge_deck
            && !cell.bridge_layer.as_ref().is_some_and(|layer| {
                layer.direction == crate::map::resolved_terrain::BridgeDirection::Low
            })
            && cell.bridge_facts.family == crate::map::bridge_facts::BridgeStampFamily::None);
    // Original47E470 stamps structural side cells without giving each its own
    // overlay (bridge_constructor success25: flags0x11300, overlay-1). Raw100
    // already admits that deck; a live bridge sprite is only a legacy fallback
    // for decks that carry no bit0x100.
    let bridge_intact = cell.bridge_facts.has_structural_bridge()
        || !bridge_structural
        || overlays.is_some_and(|grid| {
            grid.has_intact_bridge_sprite(cell.rx, cell.ry, cell.bridge_facts.raw_flags)
        });
    // PathGrid is VERA's own walkability plane, with no native counterpart, so
    // it asks the cell's one land attribute (`CellClass+0xEC`) directly.
    let land = cell.land_type;
    let rock = land == LandType::Rock.as_index();
    let water = land == LandType::Water.as_index();
    let path_cell = PathCell {
        // Walkability rules (matching old PathGrid::from_resolved_terrain):
        // - Overlay blocks / terrain object blocks → blocked
        // - Intact bridge deck → walkable (overrides underlying terrain)
        // - Destroyed bridge deck → revert to underlying terrain
        // - Rock land → blocked, even on a ramp tile
        // - Water land → walkable (the mover's Can_Enter_Cell reads the land row)
        // - Everything else → use ground_walk_blocked
        ground_walkable: if cell.overlay_blocks || cell.terrain_object_blocks {
            false
        } else if bridge_structural {
            if bridge_intact {
                true
            } else {
                // Destroyed bridge: revert to underlying terrain walkability.
                !rock && !cell.ground_walk_blocked
            }
        } else if cell.bridge_walkable && cell.bridge_transition {
            // Bridgehead ramp: walkable on the ground layer regardless
            // of the TMP ramp tile's ground_walk_blocked flag. gamemd
            // gates ground entry through the mover's SpeedType/LandType
            // row and its bridge entry through Foot `0x004D9C60`, both
            // inside the class's Can_Enter_Cell.
            true
        } else if rock {
            false
        } else {
            !cell.ground_walk_blocked || water
        },
        bridge_walkable: if bridge_structural {
            cell.bridge_walkable && bridge_intact
        } else {
            cell.bridge_walkable
        },
        bridge_structural,
        bridge_marker_0x80: cell.bridge_facts.has_flag(BRIDGE_FLAG_ANCHOR_SELF),
        transition: if bridge_structural {
            cell.bridge_transition && bridge_intact
        } else {
            cell.bridge_transition
        },
        ground_level: cell.level,
        bridge_deck_level: cell.bridge_deck_level,
        slope_type: cell.slope_type,
        tube_index: cell.tube_index,
        low_bridge_tube_cell: cell.is_low_bridge_tube_cell(),
    };
    // Infantry overlay: recompute the same walkability decision with the
    // terrain object removed, so only the sub-cell mask decides.
    let walkable_without_terrain_object = if cell.overlay_blocks {
        false
    } else if bridge_structural {
        if bridge_intact {
            true
        } else {
            !rock && !(cell.base_ground_walk_blocked || cell.overlay_blocks)
        }
    } else if cell.bridge_walkable && cell.bridge_transition {
        true
    } else if rock {
        false
    } else {
        !(cell.base_ground_walk_blocked || cell.overlay_blocks) || water
    };
    (
        path_cell,
        cell.terrain_object_occupation
            .map_or(0, crate::sim::sim_geo::terrain_raw_occupation_mask),
        walkable_without_terrain_object,
    )
}

impl PathGrid {
    /// Create a new grid where all cells are ground-walkable with no bridges.
    #[cfg(any(test, feature = "test-support"))]
    pub fn new(width: u16, height: u16) -> Self {
        let size = width as usize * height as usize;
        Self::with_cells(
            vec![DEFAULT_WALKABLE_CELL; size],
            width,
            height,
            Vec::new(),
            Vec::new(),
        )
    }

    /// A grid of `cells` with the planes each cell writer keeps derived from
    /// them.
    fn with_cells(
        cells: Vec<PathCell>,
        width: u16,
        height: u16,
        terrain_object_cell_bits: Vec<u8>,
        ground_walkable_without_terrain_object: Vec<bool>,
    ) -> Self {
        let ground_levels = cells.iter().map(|cell| cell.ground_level).collect();
        let mut bridge_structural = vec![0u64; cells.len().div_ceil(64)];
        let mut structural_bridge_count = 0u32;
        for (index, cell) in cells.iter().enumerate() {
            if cell.bridge_structural {
                bridge_structural[index / 64] |= 1u64 << (index % 64);
                structural_bridge_count += 1;
            }
        }
        Self {
            cells,
            width,
            height,
            terrain_object_cell_bits,
            ground_walkable_without_terrain_object,
            ground_levels,
            bridge_structural,
            structural_bridge_count,
        }
    }

    #[inline]
    pub fn has_structural_bridges(&self) -> bool {
        debug_assert_eq!(
            self.structural_bridge_count != 0,
            self.bridge_structural.iter().any(|&w| w != 0)
        );
        self.structural_bridge_count != 0
    }

    #[inline]
    pub fn signed_ground_level_at_index(&self, index: usize) -> i16 {
        let level = self
            .ground_levels
            .get(index)
            .copied()
            .map_or(0, |byte| byte as i8 as i16);
        debug_assert_eq!(
            level,
            self.cells.get(index).map_or(0, PathCell::signed_level),
            "ground_levels plane matches PathCell"
        );
        level
    }

    /// Write the cell at `index` and the planes kept from it.
    fn store_cell(&mut self, index: usize, cell: PathCell) {
        self.ground_levels[index] = cell.ground_level;
        let bit = 1u64 << (index % 64);
        let word = &mut self.bridge_structural[index / 64];
        let was_structural = *word & bit != 0;
        if cell.bridge_structural {
            if !was_structural {
                *word |= bit;
                self.structural_bridge_count += 1;
            }
        } else if was_structural {
            *word &= !bit;
            self.structural_bridge_count -= 1;
        }
        self.cells[index] = cell;
    }

    /// Whether A* selects the bridge closed list for the cell at `index`
    /// from `path_height` ([`is_at_bridge_level`]), from the kept planes:
    /// the level is read only for a structural cell. A cell past the grid
    /// reads as the default blocked cell does.
    fn selects_bridge_list_at(
        &self,
        index: usize,
        path_height: i16,
        terrain: Option<&ResolvedTerrainGrid>,
        coord: (u16, u16),
    ) -> bool {
        let structural = self
            .bridge_structural
            .get(index / 64)
            .is_some_and(|word| word >> (index % 64) & 1 != 0);
        if structural
            && let Some(deck) = terrain.and_then(|t| t.corrected_high_bridge_deck_level(coord))
        {
            return path_height == deck;
        }
        let selected = structural
            && selects_bridge_list(path_height, (true, self.ground_levels[index] as i8 as i16));
        debug_assert_eq!(
            selected,
            self.cells
                .get(index)
                .is_some_and(|cell| is_at_bridge_level(path_height, cell)),
            "the kept planes match the cell"
        );
        selected
    }

    /// Terrain-object sub-cell occupation bits at a cell, in cell-plane form
    /// (`0x04|0x08|0x10`). Zero when the cell holds no terrain object or the
    /// grid carries no terrain-object overlay.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn terrain_object_cell_bits_at(&self, x: u16, y: u16) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let idx = y as usize * self.width as usize + x as usize;
        self.terrain_object_cell_bits.get(idx).copied().unwrap_or(0)
    }

    /// Ground walkability for an infantry mover.
    ///
    /// Identical to `is_walkable` except for the terrain-object clause: retail
    /// terrain objects occupy sub-cells, so a tree or rock only closes the cell
    /// to infantry when its mask fills every functional sub-cell. Any other
    /// blocking clause (cliff, overlay, `ground_walk_blocked`, destroyed bridge)
    /// still blocks.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn is_walkable_for_infantry(&self, x: u16, y: u16) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let idx = y as usize * self.width as usize + x as usize;
        let bits = self.terrain_object_cell_bits.get(idx).copied().unwrap_or(0);
        if bits == 0 {
            return self.cells[idx].ground_walkable;
        }
        if terrain_object_blocks_infantry(bits) {
            return false;
        }
        self.ground_walkable_without_terrain_object
            .get(idx)
            .copied()
            .unwrap_or(self.cells[idx].ground_walkable)
    }

    /// Grid width accessor.
    #[inline]
    pub fn width(&self) -> u16 {
        self.width
    }

    /// Grid height accessor.
    #[inline]
    pub fn height(&self) -> u16 {
        self.height
    }

    /// Every cell's ground level in cell order (`y * width + x`).
    ///
    /// A derived value, not persisted simulation state:
    /// `ResolvedTerrainGrid` is the terrain-level owner and `PathGrid` is the
    /// current path/cache projection.
    pub fn ground_height_grid(&self) -> &[u8] {
        debug_assert!(
            self.cells
                .iter()
                .map(|cell| cell.ground_level)
                .eq(self.ground_levels.iter().copied()),
            "the level table matches the cells"
        );
        &self.ground_levels
    }

    /// Mark a cell as blocked (ground layer) or unblocked.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_blocked(&mut self, x: u16, y: u16, blocked: bool) {
        if x < self.width && y < self.height {
            let idx = y as usize * self.width as usize + x as usize;
            self.cells[idx].ground_walkable = !blocked;
        }
    }

    /// Check if a cell is ground-walkable. Out-of-bounds = impassable.
    #[inline]
    pub fn is_walkable(&self, x: u16, y: u16) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let idx = y as usize * self.width as usize + x as usize;
        self.cells[idx].ground_walkable
    }

    /// Check if a cell is walkable on a specific movement layer.
    #[inline]
    pub fn is_walkable_on_layer(&self, x: u16, y: u16, layer: MovementLayer) -> bool {
        let Some(cell) = self.cell(x, y) else {
            return false;
        };
        match layer {
            MovementLayer::Ground => cell.ground_walkable,
            MovementLayer::Bridge => cell.bridge_walkable,
            MovementLayer::Air | MovementLayer::Underground => false,
        }
    }

    /// Check if a cell is walkable on either ground or bridge layer.
    #[inline]
    pub fn is_any_layer_walkable(&self, x: u16, y: u16) -> bool {
        if self.is_walkable(x, y) {
            return true;
        }
        self.is_walkable_on_layer(x, y, MovementLayer::Bridge)
    }

    /// Access full cell data. Returns `None` for out-of-bounds.
    #[inline]
    pub fn cell(&self, x: u16, y: u16) -> Option<&PathCell> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.cells
            .get(y as usize * self.width as usize + x as usize)
    }

    /// Build from resolved terrain without a live overlay surface: a bridge
    /// deck without bit0x100 projects as collapsed.
    pub fn from_resolved_terrain(terrain: &ResolvedTerrainGrid) -> Self {
        Self::from_resolved_terrain_with_bridges(terrain, None::<&NoBridgeOverlays>)
    }

    /// Build from resolved terrain with bridge metadata.
    ///
    /// Ground walkability: water cells and bridge deck cells are kept walkable
    /// even when `ground_walk_blocked` is true; SpeedType-dependent blocking
    /// belongs to the readers' land rows (a search's Foot `+0x1AC` reads its
    /// own).
    pub fn from_resolved_terrain_with_bridges<O: BridgeOverlayLookup>(
        terrain: &ResolvedTerrainGrid,
        overlays: Option<&O>,
    ) -> Self {
        let size = terrain.width() as usize * terrain.height() as usize;
        let mut cells = vec![DEFAULT_BLOCKED_CELL; size];
        // Retail terrain occupation is a per-cell *sub-cell* mask that only the
        // infantry entry gate reads; vehicles keep the whole-cell block. These
        // two side tables carry the infantry view without changing
        // `PathCell::ground_walkable`, which every non-infantry consumer reads.
        let mut terrain_object_cell_bits = vec![0u8; size];
        let mut ground_walkable_without_terrain_object = vec![false; size];
        for cell in terrain.iter() {
            let (path_cell, bits, walkable_without_terrain_object) =
                project_terrain_path_cell(cell, overlays);
            let index = cell.ry as usize * terrain.width() as usize + cell.rx as usize;
            if let Some(slot) = cells.get_mut(index) {
                *slot = path_cell;
            }
            if let Some(slot) = terrain_object_cell_bits.get_mut(index) {
                *slot = bits;
            }
            if let Some(slot) = ground_walkable_without_terrain_object.get_mut(index) {
                *slot = walkable_without_terrain_object;
            }
        }
        Self::with_cells(
            cells,
            terrain.width(),
            terrain.height(),
            terrain_object_cell_bits,
            ground_walkable_without_terrain_object,
        )
    }

    /// Publish just one recalculated terrain cell. Existing structure presence
    /// is supplied by the world owner; unrelated cells and zone graphs stay intact.
    /// Tableless headless grids retain their documented PathCell-only fallback.
    pub fn refresh_resolved_cell<O: BridgeOverlayLookup>(
        &mut self,
        cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
        overlays: Option<&O>,
        structure_blocked: bool,
    ) -> bool {
        if cell.rx >= self.width || cell.ry >= self.height {
            return false;
        }
        let index = usize::from(cell.ry) * usize::from(self.width) + usize::from(cell.rx);
        let (path_cell, bits, without_terrain) = project_terrain_path_cell(cell, overlays);
        self.store_cell(index, path_cell);
        if let Some(slot) = self.terrain_object_cell_bits.get_mut(index) {
            *slot = bits;
        }
        if let Some(slot) = self.ground_walkable_without_terrain_object.get_mut(index) {
            *slot = without_terrain;
        }
        if structure_blocked {
            self.block_structure_cell(cell.rx, cell.ry);
        }
        true
    }

    /// Read-only counterpart of the one-cell publisher. Ordinary Enter/Exit
    /// usually recomputes unchanged terrain; retain the shared grid Arc then.
    pub fn resolved_cell_is_current<O: BridgeOverlayLookup>(
        &self,
        cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
        overlays: Option<&O>,
        structure_blocked: bool,
    ) -> bool {
        if cell.rx >= self.width || cell.ry >= self.height {
            return false;
        }
        let index = usize::from(cell.ry) * usize::from(self.width) + usize::from(cell.rx);
        let (mut projected, bits, mut without_terrain) = project_terrain_path_cell(cell, overlays);
        if structure_blocked {
            projected.ground_walkable = false;
            without_terrain = false;
        }
        self.cells[index] == projected
            && self
                .terrain_object_cell_bits
                .get(index)
                .is_none_or(|old| *old == bits)
            && self
                .ground_walkable_without_terrain_object
                .get(index)
                .is_none_or(|old| *old == without_terrain)
    }

    /// A marked structure closes ground movement even where terrain occupation
    /// leaves an infantry sub-cell free. Deck movement above it is independent.
    pub fn block_structure_cell(&mut self, x: u16, y: u16) {
        if x >= self.width || y >= self.height {
            return;
        }
        let index = usize::from(y) * usize::from(self.width) + usize::from(x);
        self.cells[index].ground_walkable = false;
        if let Some(slot) = self.ground_walkable_without_terrain_object.get_mut(index) {
            *slot = false;
        }
    }

    /// Compute cells whose path-relevant walkability differs between two grids.
    /// Returns `None` if grids have different dimensions (full rebuild needed).
    pub fn diff_cells(&self, other: &PathGrid) -> Option<Vec<(u16, u16)>> {
        if self.width != other.width || self.height != other.height {
            return None;
        }
        let w = self.width as usize;
        let mut changed = Vec::new();
        for (idx, (a, b)) in self.cells.iter().zip(other.cells.iter()).enumerate() {
            if a.ground_walkable != b.ground_walkable
                || a.bridge_walkable != b.bridge_walkable
                || a.bridge_structural != b.bridge_structural
                || a.bridge_marker_0x80 != b.bridge_marker_0x80
                || a.transition != b.transition
                || a.ground_level != b.ground_level
                || a.bridge_deck_level != b.bridge_deck_level
                || a.slope_type != b.slope_type
                || a.tube_index != b.tube_index
                || a.low_bridge_tube_cell != b.low_bridge_tube_cell
                || self.terrain_object_cell_bits.get(idx) != other.terrain_object_cell_bits.get(idx)
                || self.ground_walkable_without_terrain_object.get(idx)
                    != other.ground_walkable_without_terrain_object.get(idx)
            {
                changed.push(((idx % w) as u16, (idx / w) as u16));
            }
        }
        Some(changed)
    }

    /// Mark cells occupied by a building footprint as blocked (ground layer).
    /// Buildings only block the ground layer — bridge decks above are unaffected.
    /// AddOccupy/RemoveOccupy art.ini overrides are intentionally ignored here:
    /// they affect hidden occupancy counters, not the real foundation. When
    /// `has_bib` is true, the east-edge column of the foundation is left unblocked so units
    /// can drive across the bib strip — matches the original engine's HasBib
    /// relaxation in the per-cell occupant chain check (probes east neighbor;
    /// skips blocking when that neighbor isn't the same building).
    /// NumberImpassableRows is live `Can_Enter_Cell` state, not static grid data.
    pub fn block_building_movement_cells(
        &mut self,
        cell_rx: u16,
        cell_ry: u16,
        foundation: &crate::rules::foundation::Foundation,
        has_bib: bool,
    ) {
        let blocking = crate::sim::sim_geo::building_movement_blocking_cells(
            (cell_rx, cell_ry),
            foundation,
            has_bib,
        );
        for (rx, ry) in blocking {
            self.block_structure_cell(rx, ry);
        }
    }

    /// Construct from raw cell data (test helper).
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_cells(cells: Vec<PathCell>, width: u16, height: u16) -> Self {
        Self::with_cells(cells, width, height, Vec::new(), Vec::new())
    }

    /// Test-only helper: directly write a cell's bridge fields.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cell_for_test(
        &mut self,
        x: u16,
        y: u16,
        ground_level: u8,
        bridge_walkable: bool,
        transition: bool,
    ) {
        if x < self.width && y < self.height {
            let idx = y as usize * self.width as usize + x as usize;
            let bridge_deck_level = if bridge_walkable {
                ground_level.saturating_add(4)
            } else {
                0
            };
            self.store_cell(
                idx,
                PathCell {
                    ground_walkable: true,
                    bridge_walkable,
                    bridge_structural: bridge_walkable,
                    bridge_marker_0x80: false,
                    transition,
                    ground_level,
                    bridge_deck_level,
                    slope_type: 0,
                    tube_index: None,
                    low_bridge_tube_cell: false,
                },
            );
        }
    }

    /// Set a bridge cell with `bridge_structural`, `bridge_walkable` and
    /// `bridge_deck_level` chosen independently.
    ///
    /// `set_cell_for_test` derives `bridge_structural` from `bridge_walkable` and
    /// `bridge_deck_level` from `ground_level`, so it cannot express a cell that
    /// is structurally part of a span while its walkability permission or its
    /// stored deck value says otherwise. gamemd has no such coupling — the deck
    /// height there is terrain plus a constant gated only on the mover's own
    /// OnBridge byte (`ObjectClass::SetHeight` 0x005F5FA0) — so tests
    /// need to be able to build the decoupled state to prove the mover's height
    /// is immune to it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bridge_cell_decoupled_for_test(
        &mut self,
        x: u16,
        y: u16,
        ground_level: u8,
        bridge_structural: bool,
        bridge_walkable: bool,
        bridge_deck_level: u8,
        transition: bool,
    ) {
        if x < self.width && y < self.height {
            let idx = y as usize * self.width as usize + x as usize;
            self.store_cell(
                idx,
                PathCell {
                    ground_walkable: true,
                    bridge_walkable,
                    bridge_structural,
                    bridge_marker_0x80: false,
                    transition,
                    ground_level,
                    bridge_deck_level,
                    slope_type: 0,
                    tube_index: None,
                    low_bridge_tube_cell: false,
                },
            );
        }
    }
}

const IN_DIR_NONE: u8 = 8;
const IN_DIR_TUBE: u8 = 9;

/// An A* search node: being expanded, held as an expansion's cheapest child,
/// or in the open list.
#[derive(Debug, Clone, Copy)]
struct AStarNode {
    /// Binary32 total: g plus the heuristic. The open list orders by it alone.
    f_cost: f32,
    /// Binary32 cost from the start.
    g_cost: f32,
    /// Cell coordinates.
    x: u16,
    y: u16,
    /// Path height at this node — used for bridge-aware routing.
    /// Ground-only searches carry ground_level throughout.
    height: i16,
    /// Bit 0: push-time bridge layer flag.
    /// Bits 1..5: incoming compass direction (`0..8`), `IN_DIR_NONE` (8) for
    /// start, or `IN_DIR_TUBE` (9) for a tube exit. Packing this avoids
    /// reading the closed descriptor table on every expansion just for turn
    /// detection.
    layer_and_dir: u8,
    /// Untried compass directions of a corridor boundary expansion.
    /// Zero for every fresh node. Fits the spare byte after `layer_and_dir`.
    deferred: u8,
}

impl AStarNode {
    #[inline(always)]
    fn pack_layer_and_dir(on_bridge: bool, in_dir: u8) -> u8 {
        u8::from(on_bridge) | (in_dir << 1)
    }

    #[inline(always)]
    pub(super) fn on_bridge(self) -> bool {
        self.layer_and_dir & 1 != 0
    }

    #[inline(always)]
    fn in_dir(self) -> u8 {
        self.layer_and_dir >> 1
    }
}

/// The heuristic `AStar_create_node` adds: `Sqrt_Approx` (`0x004CAC40`) of
/// the cell's whole-cell offset to the goal squared and summed in 32-bit
/// integers (`0x0042A54A..0x0042A590`).
///
/// Intentionally **inadmissible** under uniform edge cost: when both dx and
/// dy are nonzero, Euclidean overestimates the true minimum path cost
/// (which is `max(dx, dy)` steps since one diagonal step covers both axes for
/// the same price). The original engine accepts this inadmissibility — A*
/// trades optimality for shorter expansion, and the resulting path geometry
/// is part of the engine's character. The table root never exceeds the exact
/// one.
///
/// The square is an integer, and `Sqrt_Approx`'s binary32 store truncates to
/// 24 significant bits while the mantissa table reads only the top 14 of
/// them, so the root comes out of the integer alone:
/// [`sqrt_approx_square_bits`](crate::util::native_x87::sqrt_approx_square_bits)
/// skips the x87 load and store the helper used to pay for every node.
#[inline]
fn heuristic_in(cell: (u16, u16), goal: (u16, u16), sqrt_table: &[u32; 16_384]) -> f32 {
    let dx = i32::from(cell.0 as i16) - i32::from(goal.0 as i16);
    let dy = i32::from(cell.1 as i16) - i32::from(goal.1 as i16);
    let squares = dy.wrapping_mul(dy).wrapping_add(dx.wrapping_mul(dx));
    f32::from_bits(sqrt_approx_square_bits_in(squares, sqrt_table))
}

#[cfg(test)]
fn heuristic(cell: (u16, u16), goal: (u16, u16)) -> f32 {
    heuristic_in(cell, goal, sqrt_approx_table_ref())
}

fn apply_search_marker_cost(
    step_cost: i32,
    marker_overlay: Option<&SearchMarkerOverlay>,
    destination: (u16, u16),
) -> i32 {
    if marker_overlay.is_some_and(|overlay| overlay.contains(destination)) {
        step_cost * SEARCH_MARKER_COST_MULTIPLIER
    } else {
        step_cost
    }
}

/// Test receiver over a bare `PathGrid`: class 0 where the ground plane is
/// walkable, 7 elsewhere, and no threat. A* behaviour tests ask it in place of
/// a Foot; it ports no `Can_Enter_Cell`, which `world::object_entry` owns.
#[cfg(any(test, feature = "test-support"))]
pub struct WalkableEntry<'a> {
    grid: &'a PathGrid,
    cells: Option<&'a ResolvedTerrainGrid>,
}

#[cfg(any(test, feature = "test-support"))]
impl<'a> WalkableEntry<'a> {
    pub fn new(grid: &'a PathGrid) -> Self {
        Self { grid, cells: None }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SearchFootEntry for WalkableEntry<'_> {
    fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
        let (x, y) = match query.candidate {
            SearchEntryCandidate::CopiedCoord(coord) => coord,
            SearchEntryCandidate::RetainedNativeCell(cell) => {
                let cells = self
                    .cells
                    .ok_or("WalkableEntry without cells answers copied coordinates only")?;
                let (x, y) = cells.native_cell_coord(cell);
                (x as u16, y as u16)
            }
        };
        Ok(if self.grid.is_walkable(x, y) { 0 } else { 7 })
    }
    fn finishing_threat_coefficient(
        &self,
    ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
        Ok(crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO)
    }
    fn finishing_house_threat(&self, _coord: (i16, i16)) -> Result<i32, String> {
        Ok(0)
    }
    fn hierarchy_house_threat(&self, _padded_index: i32) -> Result<i32, String> {
        Ok(0)
    }
}

/// A ground search over `grid` asking [`WalkableEntry`]: the cells from
/// start to goal, both inclusive, or `None`.
#[cfg(any(test, feature = "test-support"))]
pub fn find_path(grid: &PathGrid, start: (u16, u16), goal: (u16, u16)) -> Option<Vec<(u16, u16)>> {
    let steps = astar_search(
        grid,
        start,
        MovementLayer::Ground,
        goal,
        &AStarOptions::new(&WalkableEntry::new(grid)),
    )
    .ok()?;
    Some(steps.into_iter().map(|s| (s.rx, s.ry)).collect())
}

/// A path's cells and the movement layer of each cell, index-aligned.
pub type LayeredPath = (Vec<(u16, u16)>, Vec<MovementLayer>);

#[allow(
    clippy::too_many_arguments,
    reason = "mirrors native A* pathfinder entry signature"
)]
pub fn find_layered_path_marker_with<E: SearchFootEntry + ?Sized>(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    hierarchy: Option<(HierarchyGate<'_>, &mut RouteProgress)>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    urgency: u8,
    foot_entry: &E,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    if !matches!(start_layer, MovementLayer::Ground | MovementLayer::Bridge) {
        return Err(PathSearchFailure::CellSearchExhausted);
    }
    let (hierarchy_gate, progress) = hierarchy.unzip();
    astar_search_along_route_in::<_, false>(
        grid,
        start,
        start_layer,
        goal,
        foot_entry,
        marker_overlay,
        urgency,
        hierarchy_gate,
        resolved_terrain,
        progress,
    )
}

#[cfg(any(test, feature = "test-support"))]
pub fn find_layered_path_marker(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    hierarchy: Option<(HierarchyGate<'_>, &mut RouteProgress)>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    facts: MoverSearchFacts<'_>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    find_layered_path_marker_with(
        grid,
        start,
        start_layer,
        goal,
        hierarchy,
        resolved_terrain,
        marker_overlay,
        facts.urgency,
        facts.foot_entry,
    )
}

// Tests extracted to core_tests.rs to stay under 400 lines.
#[cfg(all(test, tests_sim_pathfinding))]
#[path = "core_tests.rs"]
mod core_tests;

#[cfg(all(test, tests_sim_pathfinding))]
#[path = "corridor_tests.rs"]
mod corridor_tests;

#[cfg(all(test, tests_sim_pathfinding))]
#[path = "astar_entry_tests.rs"]
mod astar_entry_tests;

#[cfg(any(test, feature = "test-support"))]
impl PathGrid {
    /// Test helper: build a grid with every cell ground-walkable.
    pub fn test_all_passable(width: u16, height: u16) -> Self {
        Self::new(width, height)
    }

    /// Test helper: build a grid with every cell blocked.
    pub fn test_all_blocked(width: u16, height: u16) -> Self {
        let size = width as usize * height as usize;
        Self::with_cells(
            vec![DEFAULT_BLOCKED_CELL; size],
            width,
            height,
            Vec::new(),
            Vec::new(),
        )
    }
}
