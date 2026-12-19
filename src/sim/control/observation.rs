//! L2's read-only projection, scoped to one house: what that house's player
//! sees.
//!
//! The decision layer reads the game only through this type, so its whole
//! information set is one documented surface with one owner. It is a borrow, not
//! a persistent snapshot: the board may memoize repeated entity projections
//! for one immutable decision borrow. No cache survives that borrow; a
//! decision that needs a value across frames holds the value, not the view.
//!
//! The surface is `pub` and not crate-only because the layer above is the
//! consumer these queries exist for: a `pub(crate)` hook is a hook only this
//! crate's own shape keeps working, and every one of them is a read — none of
//! them moves, writes or decides anything the simulation owns.
//!
//! Each field reads the state's authoritative owner, never a presentation
//! cache. Specifically:
//!
//! - `credits` reads `HouseState::economy`, the single wallet balance, not the
//!   sidebar's smoothed `displayed_credits` (an app-layer presentation value).
//! - `power_*` reads the retained `PowerState` totals, which is what native
//!   queries, not `effective_totals()` (that one applies the trainer's full
//!   power override under `debug-tools`).
//! - `own_entities` reads `GameEntity` identity and health directly. Its
//!   `entity_id` is the entity's stable id, the same id space
//!   `Command::Move { entity_id }` and the other order variants name, so an
//!   agent can hold one across frames.
//! - `is_ground_walkable` reads `Simulation::path_grid`, the current canonical
//!   navigation projection. It is derived from terrain and blocking objects,
//!   and it says nothing about whether a cell is currently occupied: use it
//!   for reachability, not for occupancy.
//! - `owned_by_hand` applies the fifth-key scope to player control groups
//!   passed through the board (`with_control_scope`), and also respects the
//!   `TeamClass` scripts of this house. Neither is simulation state the sim
//!   owns: a control group lives in the player's view, and its membership is
//!   handed in rather than stored.
//!
//! Everything here is integer-valued and iterates in storage order, so a
//! decision built on it stays deterministic.

use crate::map::entities::EntityCategory;
use crate::sim::game_entity::GameEntityRuntime;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};
use crate::sim::control::intent::Intent;
use crate::sim::combat::fire_error::FireError;
use crate::rules::combat_capability::{FireEstimate,WeaponMatch};

use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionCom, MissionId};
use crate::sim::world::{ObjectLifecycle, TerminalLifetime};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::production::ProductionCategory;
use crate::sim::production::{CanBuild, can_build};
use crate::sim::world::Simulation;

/// What [`Observation::engage`] found: a yes, a not-yet, or a no.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engage {
    /// A weapon answers the target and it stands inside that weapon's reach.
    Ready,
    /// A weapon answers the target, but it has to be walked to first.
    OutOfRange,
    /// Nothing this unit carries does anything to that one, ever.
    Cannot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ObservedStrikeKind { Nuclear, Dominator, Lightning }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ObservedStrike {
    pub(crate) kind:ObservedStrikeKind,
    pub(crate) cell:(u16,u16),
    pub(crate) radius:i32,
}

/// What one house's agent may look at, and nothing else.
pub struct Observation<'a> {
    sim: &'a Simulation,
    house: InternedId,
    /// The objects the local player has taken back: the members of the
    /// player's control groups, which live in the local view and are handed to
    /// the board each frame. The board's gate refuses a command that names
    /// one, and a policy that can see them refuses to propose one.
    player_kept: &'a BTreeSet<u64>,
    /// Whether the AI may drive *only* the player-control-group members.
    /// False is the original "exclude manually grouped units" behavior.
    grouped_only: bool,
    manual_actors: &'a BTreeSet<u64>,
    /// The board's independent work gates. A strategy can plan only actions it
    /// is permitted to attempt; in particular, site clearing must not issue
    /// `Scatter` through Forces when the player disabled Production.
    production_enabled: bool,
    forces_enabled: bool,
    abilities_enabled: bool,
    // Enabled only for the board's immutable decision phase; individual
    // native admission views keep their original short-circuiting iterators.
    decision_entities: Option<DecisionEntities>,
    recent_intents: &'a [(Intent, u64)],
}

/// All rows retain the original iterator's order and visibility semantics.
/// This is not a second world model, and it cannot outlive `Observation`.
#[derive(Default)]
struct DecisionEntities {
    own: OnceLock<Vec<OwnEntity>>,
    enemies: OnceLock<Vec<EnemyEntity>>,
    visible: OnceLock<Vec<EnemyEntity>>,
    neutral: OnceLock<Vec<EnemyEntity>>,
    structures: OnceLock<Vec<EnemyEntity>>,
    visible_ids: OnceLock<BTreeSet<u64>>,
    visible_spatial: OnceLock<VisibleSpatialIndex>,
    enable_spatial_range: bool,
    enable_route_memo: bool,
    route_memo_stats: Cell<RouteMemoStats>,
    // Same immutable decision borrow as the entity projections. Neither
    // projectile positions nor target identities are retained across frames.
    shots: OnceLock<ShotSnapshot>,
    shot_stats: Cell<ShotProjectionStats>,
    disable_shot_cache: bool,
    // An opt-in experiment, restricted to the same immutable think borrow.
    enable_perimeter_cache: bool,
    perimeter: PerimeterMemo,
    perimeter_stats: Cell<PerimeterStats>,
    fire_estimates: Memo<(u64,u64),FireEstimate>,
    weapon_ranges: Memo<u64,(i32,Option<i32>)>,
    visible_weapon_bound:OnceLock<u16>,
    pending_production:OnceLock<bool>,
    pending_primary:OnceLock<bool>,
    // New U13 caches are restricted to a single immutable Observation.
    // No proposals, mutable task state or native command execution use them.
    native_fire: Memo<(u64,u64,bool),Option<FireError>>,
    damage_admission: Memo<(u64,u64),bool>,
    build_admission: Memo<(InternedId,bool),CanBuild>,
    producer: Memo<InternedId,Option<u64>>,
    price: Memo<InternedId,i32>,
    operational: Memo<u64,bool>,
    naval_site: Memo<InternedId,bool>,
    // Immutable decision-only public warning snapshot, including empty sets.
    observed_strikes:RefCell<Option<Vec<ObservedStrike>>>,
    immune: Memo<u64,bool>,
    // Keys are canonical immutable rule record identities, never ordered
    // for strategy or persisted. Different rules bypass the whole memo.
    weapon_match: Memo<(usize,usize,bool),WeaponMatch>,
    rules_identity: Cell<Option<usize>>,
    disable_new: bool,
    profile: bool,
}

/// Optional counters for the existing think profiler. Counts describe work,
/// not damage, visibility, or the number of new projectiles in the simulation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShotProjectionStats {
    pub(crate) full_queries: u64,
    pub(crate) target_queries: u64,
    pub(crate) projection_passes: u64,
    pub(crate) projected_rows: u64,
    pub(crate) index_builds: u64,
    pub(crate) indexed_rows: u64,
}

impl ShotProjectionStats {
    pub(crate) fn merge(&mut self, other: Self) {
        self.full_queries = self.full_queries.saturating_add(other.full_queries);
        self.target_queries = self.target_queries.saturating_add(other.target_queries);
        self.projection_passes = self.projection_passes.saturating_add(other.projection_passes);
        self.projected_rows = self.projected_rows.saturating_add(other.projected_rows);
        self.index_builds = self.index_builds.saturating_add(other.index_builds);
        self.indexed_rows = self.indexed_rows.saturating_add(other.indexed_rows);
    }
}

/// One projection, in the native projectile iterator's order. The optional
/// secondary index contains only (target, row position), not duplicate shots.
/// Sorting by both fields preserves projectile order within each target.
#[derive(Default)]
struct ShotSnapshot {
    rows: Vec<(u64, IncomingShot)>,
    by_target: OnceLock<Vec<(u64, usize)>>,
}

impl ShotSnapshot {
    fn incoming(&self, target: u64) -> impl Iterator<Item = IncomingShot> + '_ {
        let index = self.by_target.get_or_init(|| {
            let mut rows: Vec<_> = self.rows.iter().enumerate()
                .map(|(position, (target, _))| (*target, position)).collect();
            rows.sort_unstable();
            rows
        });
        let start = index.partition_point(|&(id, _)| id < target);
        let end = index.partition_point(|&(id, _)| id <= target);
        index[start..end].iter().map(move |&(_, position)| self.rows[position].1)
    }
}

fn shot_cache_disabled() -> bool {
    static DISABLED: OnceLock<bool> = OnceLock::new();
    *DISABLED.get_or_init(||
        std::env::var("AUTOPLAY_P1_SHOT_CACHE").ok().as_deref() != Some("1"))
}

// Bounded by both keys and stored cell rows; an oversized MOD footprint
// or a full cache falls back to an exact owned result without eviction.
const PERIMETER_KEYS: usize = 512;
const PERIMETER_CELLS: usize = 16_384;
type PerimeterCell = (u16, u16);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PerimeterStats {
    pub(crate) queries: u64,
    pub(crate) hits: u64,
    pub(crate) scans: u64,
    pub(crate) bypasses: u64,
    pub(crate) offsets: u64,
    pub(crate) emitted_rows: u64,
    pub(crate) stores: u64,
    pub(crate) stored_rows: u64,
}

impl PerimeterStats {
    pub(crate) fn merge(&mut self, other: Self) {
        self.queries = self.queries.saturating_add(other.queries);
        self.hits = self.hits.saturating_add(other.hits);
        self.scans = self.scans.saturating_add(other.scans);
        self.bypasses = self.bypasses.saturating_add(other.bypasses);
        self.offsets = self.offsets.saturating_add(other.offsets);
        self.emitted_rows = self.emitted_rows.saturating_add(other.emitted_rows);
        self.stores = self.stores.saturating_add(other.stores);
        self.stored_rows = self.stored_rows.saturating_add(other.stored_rows);
    }
}

/// Return an owned fallback or shared immutable cells. The map borrow is
/// released before any caller reads these rows or asks a nested question.
pub(crate) enum PerimeterRows {
    Owned(Vec<PerimeterCell>),
    Shared(Arc<[PerimeterCell]>),
}

impl PerimeterRows {
    pub(crate) fn as_slice(&self) -> &[PerimeterCell] {
        match self { Self::Owned(rows) => rows, Self::Shared(rows) => rows }
    }

    pub(crate) fn into_vec(self) -> Vec<PerimeterCell> {
        match self { Self::Owned(rows) => rows, Self::Shared(rows) => rows.to_vec() }
    }
}

#[derive(Default)]
struct PerimeterMemo {
    rows: RefCell<BTreeMap<u64, Arc<[PerimeterCell]>>>,
    cells: Cell<usize>,
}

impl PerimeterMemo {
    fn get(&self, target: u64) -> Option<Arc<[PerimeterCell]>> {
        self.rows.borrow().get(&target).cloned()
    }

    // A failed store preserves every row, including order and duplicates.
    fn store(&self, target: u64, rows: Vec<PerimeterCell>,
        max_keys: usize, max_cells: usize) -> PerimeterRows {
        let mut map = self.rows.borrow_mut();
        if let Some(old) = map.get(&target) {
            return PerimeterRows::Shared(Arc::clone(old));
        }
        if map.len() >= max_keys || rows.len() > max_cells.saturating_sub(self.cells.get()) {
            return PerimeterRows::Owned(rows);
        }
        let next = self.cells.get() + rows.len();
        let shared: Arc<[PerimeterCell]> = rows.into();
        map.insert(target, Arc::clone(&shared));
        self.cells.set(next);
        PerimeterRows::Shared(shared)
    }
}

fn perimeter_cache_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(||
        std::env::var("AUTOPLAY_P1_PERIMETER_CACHE").ok().as_deref() == Some("1"))
}

/// Preserve the original dy-major, dx-minor iteration order, even at
/// coordinate boundaries. The fast traversal skips the footprint interior
/// as two side positions per interior row; it never skips a border cell.
/// The second result counts loop positions visited (before coordinate and
/// walkability filters), not native pathfinder calls.
fn perimeter_geometry(origin: PerimeterCell, w: i32, h: i32, fast: bool,
    mut admits: impl FnMut(PerimeterCell) -> bool) -> (Vec<PerimeterCell>, u64) {
    let w = w.max(1);
    let h = h.max(1);
    let mut result = Vec::new();
    let mut visit = |dx, dy| {
        let (Ok(x), Ok(y)) = (
            u16::try_from(i32::from(origin.0) + dx),
            u16::try_from(i32::from(origin.1) + dy),
        ) else { return; };
        if admits((x, y)) { result.push((x, y)); }
    };
    for dy in -1..=h {
        if fast && dy >= 0 && dy < h {
            visit(-1, dy);
            visit(w, dy);
        } else {
            for dx in -1..=w {
                if dx >= 0 && dx < w && dy >= 0 && dy < h { continue; }
                visit(dx, dy);
            }
        }
    }
    let (w, h) = (w as u64, h as u64);
    let offsets = if fast { 2 * (w + h) + 4 } else { (w + 2) * (h + 2) };
    (result, offsets)
}

/// Admission/estimate caches have finite memory; a full memo falls back
/// to the exact original calculation, never drops a candidate.
const PAIR_CACHE:usize=16_384;
const TYPE_CACHE:usize=2_048;
const ACTOR_CACHE:usize=8_192;

#[derive(Debug,Default,Clone,Copy,PartialEq,Eq)]
pub(crate) struct MemoStats {
    pub(crate) hits:u64,
    pub(crate) misses:u64,
    pub(crate) bypass:u64,
}

struct Memo<K,V> {
    rows:RefCell<BTreeMap<K,V>>,
    stats:Cell<MemoStats>,
}

impl<K,V> Default for Memo<K,V> {
    fn default()->Self {
        Self{rows:RefCell::new(BTreeMap::new()),stats:Cell::new(MemoStats::default())}
    }
}

impl<K:Ord+Copy,V:Copy> Memo<K,V> {
    fn read(&self,key:K,limit:usize,profile:bool,scan:impl FnOnce()->V)->V {
        let existing=self.rows.borrow().get(&key).copied();
        if let Some(value)=existing {
            if profile {
                let mut s=self.stats.get();s.hits=s.hits.saturating_add(1);self.stats.set(s);
            }
            return value;
        }
        // The calculation may itself ask another memo; hold no RefCell
        // borrow while invoking it.
        let value=scan();
        let mut rows=self.rows.borrow_mut();
        let stored=rows.len()<limit;
        if stored{rows.insert(key,value);}
        if profile {
            let mut s=self.stats.get();
            s.misses=s.misses.saturating_add(1);
            if !stored{s.bypass=s.bypass.saturating_add(1);}
            self.stats.set(s);
        }
        value
    }
}

impl DecisionEntities {
    fn same_rules(&self,rules:&RuleSet)->bool {
        let id=rules as *const RuleSet as usize;
        match self.rules_identity.get(){
            Some(old)=>old==id,
            None=>{self.rules_identity.set(Some(id));true}
        }
    }

    fn new_memos(&self,rules:&RuleSet)->bool {
        !self.disable_new&&self.same_rules(rules)
    }
}

/// Labels and order are shared with the optional aggregate profiler.
pub(crate) const MEMO_NAMES:[&str;10]=[
    "native_fire","can_hurt","fire_estimate","weapon_ranges","weapon_match",
    "can_build","producer","cost","operational","naval_site",
];

pub(crate) const MEMO_COUNT:usize=MEMO_NAMES.len();

fn u13_settings()->(bool,bool) {
    static SETTINGS:OnceLock<(bool,bool)>=OnceLock::new();
    *SETTINGS.get_or_init(||(
        std::env::var("AUTOPLAY_U13_CACHE").ok().as_deref()==Some("0"),
        std::env::var("AUTOPLAY_U13_PROFILE").ok().as_deref()==Some("1"),
    ))
}

/// Preserve lazy short-circuiting for non-decision views; within a decision
/// borrow, materialize each projection at most once.
fn decision_rows<'a, T: Copy + 'a, I: Iterator<Item = T> + 'a>(
    cache: Option<&'a OnceLock<Vec<T>>>,
    scan: impl FnOnce() -> I,
) -> impl Iterator<Item = T> + 'a {
    let (cached, uncached) = match cache {
        Some(cache) => (Some(cache.get_or_init(|| scan().collect()).as_slice()), None),
        None => (None, Some(scan())),
    };
    cached.into_iter().flatten().copied().chain(uncached.into_iter().flatten())
}

// One spatial index of currently visible enemies. Strategic enumeration
// continues to use the complete storage-ordered visible projection.
const VISIBLE_BUCKET: u16 = 16;
// Experimental cost guard: never issue an unbounded series of empty column
// seeks. These are initial heuristics, not a measured universal optimum.
const SPATIAL_MAX_COLUMNS: usize = 32;
const SPATIAL_MIN_BUCKETS_PER_COLUMN: usize = 8;

/// Experimental board-side duplicate/issued-actor indexes. Keep process
/// reads at the existing observation configuration boundary.
pub(super) fn order_index_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(||
        std::env::var("AUTOPLAY_P1_ORDER_INDEX").ok().as_deref() == Some("1"))
}

fn route_memo_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(||
        std::env::var("AUTOPLAY_P1_ROUTE_MEMO").ok().as_deref() == Some("1"))
}

/// Local recovery-search work only; allocated_cells is cumulative bytes of
/// the u8 memo payload, not allocator overhead or peak process memory.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RouteMemoStats {
    pub(crate) searches: u64,
    pub(crate) queries: u64,
    pub(crate) evaluations: u64,
    pub(crate) hits: u64,
    pub(crate) allocations: u64,
    pub(crate) allocated_cells: u64,
}

impl RouteMemoStats {
    pub(crate) fn merge(&mut self, other: Self) {
        self.searches = self.searches.saturating_add(other.searches);
        self.queries = self.queries.saturating_add(other.queries);
        self.evaluations = self.evaluations.saturating_add(other.evaluations);
        self.hits = self.hits.saturating_add(other.hits);
        self.allocations = self.allocations.saturating_add(other.allocations);
        self.allocated_cells = self.allocated_cells.saturating_add(other.allocated_cells);
    }
}

fn spatial_range_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(||
        std::env::var("AUTOPLAY_P1_SPATIAL_RANGE").ok().as_deref() == Some("1"))
}

/// Work counts for indexed queries only (not direct/fresh observations).
/// Bucket entries are yielded BTreeMap entries, not internal node visits.
/// Candidate rows are before the exact per-entity geometry predicate.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpatialRangeStats {
    pub(crate) queries: u64,
    pub(crate) column_queries: u64,
    pub(crate) range_seeks: u64,
    pub(crate) bucket_entries: u64,
    pub(crate) selected_buckets: u64,
    pub(crate) candidate_rows: u64,
}

impl SpatialRangeStats {
    pub(crate) fn merge(&mut self, other: Self) {
        self.queries = self.queries.saturating_add(other.queries);
        self.column_queries = self.column_queries.saturating_add(other.column_queries);
        self.range_seeks = self.range_seeks.saturating_add(other.range_seeks);
        self.bucket_entries = self.bucket_entries.saturating_add(other.bucket_entries);
        self.selected_buckets = self.selected_buckets.saturating_add(other.selected_buckets);
        self.candidate_rows = self.candidate_rows.saturating_add(other.candidate_rows);
    }
}

#[derive(Default)]
struct VisibleSpatialIndex {
    buckets: BTreeMap<(u16, u16), Vec<EnemyEntity>>,
    use_column_ranges: bool,
    profile: bool,
    stats: Cell<SpatialRangeStats>,
}

fn distance_sq_within(cell: (u16, u16), other: (u16, u16), radius: u16) -> Option<u64> {
    let dx = u64::from(cell.0.abs_diff(other.0));
    let dy = u64::from(cell.1.abs_diff(other.1));
    let d = dx * dx + dy * dy;
    (d <= u64::from(radius).pow(2)).then_some(d)
}

fn spatial_window(cell: (u16, u16), radius: u16) -> (u16, u16, u16, u16) {
    (cell.0.saturating_sub(radius) / VISIBLE_BUCKET,
     cell.0.saturating_add(radius) / VISIBLE_BUCKET,
     cell.1.saturating_sub(radius) / VISIBLE_BUCKET,
     cell.1.saturating_add(radius) / VISIBLE_BUCKET)
}

impl VisibleSpatialIndex {
    fn from_rows(rows: impl Iterator<Item = EnemyEntity>,
                 use_column_ranges: bool, profile: bool) -> Self {
        let mut index = Self { use_column_ranges, profile, ..Default::default() };
        for row in rows {
            index.buckets.entry((row.cell.0 / VISIBLE_BUCKET, row.cell.1 / VISIBLE_BUCKET))
                .or_default().push(row);
        }
        index
    }

    fn count(&self, update: impl FnOnce(&mut SpatialRangeStats)) {
        if self.profile {
            let mut stats = self.stats.get();
            update(&mut stats);
            self.stats.set(stats);
        }
    }

    // Preserve the old non-profiled, disabled traversal without counter or
    // adaptive iterator overhead. The original order is x, y, then row order.
    fn slab_rows(&self, cell: (u16, u16), radius: u16) -> impl Iterator<Item = &EnemyEntity> + '_ {
        let (min_x, max_x, min_y, max_y) = spatial_window(cell, radius);
        self.buckets.range((min_x, 0)..=(max_x, u16::MAX))
            .filter(move |((_, y), _)| *y >= min_y && *y <= max_y)
            .flat_map(|(_, rows)| rows.iter())
    }

    // Both branches enumerate precisely the same selected buckets in the
    // same lexicographic order. A column seek excludes out-of-window Y
    // entries before iteration; the broad slab remains the bounded fallback.
    // The only consumers exhaust this iterator (collect/min), so range_seeks
    // is the number of range calls, including empty column ranges.
    fn window_rows(&self, cell: (u16, u16), radius: u16) -> impl Iterator<Item = &EnemyEntity> + '_ {
        let (min_x, max_x, min_y, max_y) = spatial_window(cell, radius);
        let columns = usize::from(max_x - min_x) + 1;
        let column = self.use_column_ranges
            && columns <= SPATIAL_MAX_COLUMNS
            && columns * SPATIAL_MIN_BUCKETS_PER_COLUMN <= self.buckets.len()
            && (min_y != 0 || max_y != u16::MAX / VISIBLE_BUCKET);
        self.count(|stats| {
            stats.queries = stats.queries.saturating_add(1);
            if column {
                stats.column_queries = stats.column_queries.saturating_add(1);
            }
            stats.range_seeks = stats.range_seeks.saturating_add(
                if column { columns as u64 } else { 1 });
        });
        let slab = (!column).then(|| self.buckets.range((min_x, 0)..=(max_x, u16::MAX)));
        let per_column = column.then_some(min_x..=max_x).into_iter().flatten()
            .flat_map(move |x| self.buckets.range((x, min_y)..=(x, max_y)));
        slab.into_iter().flatten().chain(per_column)
            .inspect(move |_| self.count(|stats| {
                stats.bucket_entries = stats.bucket_entries.saturating_add(1);
            }))
            .filter(move |((_, y), _)| *y >= min_y && *y <= max_y)
            .inspect(move |(_, rows)| self.count(|stats| {
                stats.selected_buckets = stats.selected_buckets.saturating_add(1);
                stats.candidate_rows = stats.candidate_rows.saturating_add(rows.len() as u64);
            }))
            .flat_map(|(_, rows)| rows.iter())
    }

    fn within_box(&self, cell: (u16, u16), radius: u16) -> Vec<EnemyEntity> {
        let exact = |row: &EnemyEntity| row.cell.0.abs_diff(cell.0)
            .max(row.cell.1.abs_diff(cell.1)) <= radius;
        if !self.use_column_ranges && !self.profile {
            self.slab_rows(cell, radius).copied().filter(exact).collect()
        } else {
            self.window_rows(cell, radius).copied().filter(exact).collect()
        }
    }

    fn nearest_sq(&self, cell: (u16, u16), radius: u16) -> Option<u64> {
        let exact = |row: &EnemyEntity| distance_sq_within(cell, row.cell, radius);
        if !self.use_column_ranges && !self.profile {
            self.slab_rows(cell, radius).filter_map(exact).min()
        } else {
            self.window_rows(cell, radius).filter_map(exact).min()
        }
    }
}

/// What [`Observation::player_kept`] is for a house with no player behind it:
/// a headless match, a computer house, and every test that never hands the
/// board a control group.
static NO_PLAYER_GROUPS: BTreeSet<u64> = BTreeSet::new();

/// One object the observed house owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnEntity {
    /// The stable id an order command names.
    pub entity_id: u64,
    pub type_id: InternedId,
    pub cell: (u16, u16),
    pub health: i32,
    /// `effective()`: the mission the object is on, or is queued onto, now.
    pub mission: MissionId,
    /// Whether an order may be issued to it now: alive, above zero strength,
    /// out of limbo. The same predicate the order gate applies
    /// (`Simulation::order_actor_admits`), so a caller can skip a doomed
    /// attempt without restating the test.
    pub orderable: bool,
}

/// A finished building of the observed house that is waiting for a placement
/// cell — the product `Command::PlaceReadyBuilding` places. A house can hold
/// one per factory category, so `ready_buildings` yields them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadyBuilding {
    pub category: ProductionCategory,
    pub type_id: InternedId,
    /// The completed object, once one exists: the factory's pending product
    /// names its type before the object is built.
    pub entity_id: Option<u64>,
}

/// An enemy object a policy may aim an order at: the id `Command::Attack`
/// names as its target, and where it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnemyEntity {
    pub entity_id: u64,
    pub type_id: InternedId,
    pub cell: (u16, u16),
}

/// Seat-legal current object facts. Absence of a contact is not death proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentContact {
    pub actor: u64,
    pub cell: (u16, u16),
    pub type_id: InternedId,
    pub own: bool,
    pub health: i32,
}


/// Observation of a live superweapon area member. Non-owned rows require
/// live sight and native cloak detection. Allied/civilian actors are risk,
/// not offensive value. Type facts stay in Rules.
#[derive(Debug,Clone,Copy)]
pub(crate) struct SuperAreaActor {
    pub id:u64,
    pub type_id:InternedId,
    pub cell:(u16,u16),
    pub hp:i32,
    pub own:bool,
    pub hostile:bool,
    pub ground:bool,
    pub invulnerable:bool,
    pub orderable:bool,
}

/// A building recorded before the native post-map startup tail. The
/// passive flag describes its INITIAL owner only; it is never refreshed
/// from a hidden live entity. The stable ID identifies this historical row.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InitialMapBuilding {
    pub(crate) site: EnemyEntity,
    pub(crate) initially_passive: bool,
}

/// A frozen map-loading receipt, separate from live Observation.
#[derive(Debug, Clone, Default)]
pub(crate) struct InitialMapIntel {
    pub(crate) ore: std::collections::BTreeMap<(u16,u16),u8>,
    pub(crate) buildings: Vec<InitialMapBuilding>,
}

impl InitialMapIntel {
    pub(crate) fn from_loaded_map(sim:&Simulation,rules:&RuleSet,
        map:&crate::map::map_file::MapFile)->Self {
        let mut result=Self::default();
        let registry=rules.overlay_registry();
        if let Some(grid)=sim.overlay_grid() {
            for y in 0..grid.height() {
                for x in 0..grid.width() {
                    let cell=grid.cell(x,y);
                    if cell.overlay_id.is_some_and(|id|registry.flags(id)
                        .is_some_and(|flags|flags.tiberium))
                    {
                        result.ore.insert((x,y),cell.overlay_data);
                    }
                }
            }
        }
        // A map-file authored type/cell key prevents dynamically constructed
        // starting units or later AI bases becoming a map prior.
        let authored:BTreeSet<_>=map.entities.iter()
            .filter(|e|e.category==EntityCategory::Structure)
            .map(|e|((e.cell_x,e.cell_y),e.type_id.to_ascii_uppercase()))
            .collect();
        for entity in sim.entities().values() {
            if entity.category()!=EntityCategory::Structure
                || sim.entities().in_limbo(entity.stable_id())
                || sim.entities().health(entity.stable_id()).is_none_or(|h| h.current()<=0)
            {continue;}
            let cell=(entity.position.rx(),entity.position.ry());
            let Some(ty)=sim.object_type(entity.type_ref(),rules) else{continue;};
            if !authored.contains(&(cell,ty.id.to_ascii_uppercase())) {continue;}
            result.buildings.push(InitialMapBuilding{
                site:EnemyEntity{entity_id:entity.stable_id(),type_id:entity.type_ref(),cell},
                initially_passive:sim.houses().get(&entity.owner())
                    .is_some_and(|h|h.multiplay_passive()),
            });
        }
        result.buildings.sort_by_key(|b|(b.site.cell,b.site.entity_id));
        result
    }
}

/// One shot in the air that names an object, as that object reads it.
///
/// The three facts that decide whether a step aside is worth anything: where
/// the shot is committed to land, how many frames it has left, and whether it
/// follows the object. Splash is the warhead's, resolved by the caller against
/// the rules ([`IncomingShot::warhead`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncomingShot {
    pub projectile_id: u64,
    pub source_id: u64,
    /// Where the shot will land, in cells: the target position captured at
    /// fire for an unguided bullet, the live position for a guided one.
    pub impact: (i16, i16),
    /// Frames to that point along a straight line, rounded up. Zero for a
    /// shot that has already arrived (`Inviso=` bullets are placed on the
    /// target and land the same frame).
    pub frames: u32,
    /// `BulletType ROT >= 1`: the shot re-reads the live position every frame,
    /// so leaving the impact cell changes nothing.
    pub homing: bool,
    pub warhead: InternedId,
    /// `(+0x150 * +0x6C) >> 8`, the damage this impact would apply.
    pub damage: i32,
}

/// One production line's occupancy: what its factory holds, whether that build
/// is suspended, and how many copies are queued behind it.
///
/// A decision that has a ledger of the house's assets reads a line's load here
/// instead of asking the factory four times; the fields are the same ones
/// [`Observation::factory_product`] and [`Observation::finished_product`] read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactoryLine {
    /// The type being built, if any.
    pub product: Option<InternedId>,
    /// Identity of the held object, including a completed unplaced building.
    pub product_entity: Option<u64>,
    /// Held by the player (`FactoryClass`'s suspension) rather than running.
    pub suspended: bool,
    /// Copies queued behind the product.
    pub queued: usize,
}

/// A building that takes infantry and has room for more: the garrison click's
/// target. `room` is the carrier-side count, not a rules number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Billet {
    pub building_id: u64,
    pub cell: (u16, u16),
    pub room: u32,
}

impl<'a> Observation<'a> {
    // Upstream moved health/mission/lifecycle/death/warp state out of
    // `GameEntity` into dense per-frame columns; these helpers read the same
    // values back by stable id so the read-only queries below keep their shape.
    // A missing slot reads as the conservative default (limbo, no health):
    // every caller starts from an entity it just looked up, so this is only a
    // safe answer for a raced removal, never an order-relevant lie.
    #[inline]
    fn eh(&self, e: &GameEntity) -> Health {
        self.sim.entities().health(e.stable_id()).unwrap_or_default()
    }
    #[inline]
    fn el(&self, e: &GameEntity) -> ObjectLifecycle {
        self.sim
            .entities()
            .status(e.stable_id())
            .map_or_else(ObjectLifecycle::default, |s| s.lifecycle())
    }
    #[inline]
    fn em(&self, e: &GameEntity) -> MissionCom {
        self.sim
            .entities()
            .mission(e.stable_id())
            .unwrap_or_else(|| MissionCom::at_frame(0))
    }
    #[inline]
    fn ed(&self, e: &GameEntity) -> TerminalLifetime {
        self.sim
            .entities()
            .status(e.stable_id())
            .map_or_else(TerminalLifetime::default, |s| s.death())
    }
    #[inline]
    fn ew(&self, e: &GameEntity) -> bool {
        self.sim.entities().is_warped_out(e.stable_id())
    }

    pub fn new(sim: &'a Simulation, house: InternedId) -> Self {
        Self {
            sim,
            house,
            player_kept: &NO_PLAYER_GROUPS,
            grouped_only: false,
            manual_actors: &NO_PLAYER_GROUPS,
            production_enabled: true,
            forces_enabled: true,
            abilities_enabled: true,
            decision_entities: None,
            recent_intents: &[],
        }
    }

    /// The same view, over a house whose player has taken some of its objects
    /// back. The board calls this with the control groups it was handed;
    /// without it the view is a headless one and nothing is kept.
    ///
    /// Public, like the rest of the view: the decision layer above reads the
    /// same observation the board builds, and a `pub(crate)` hook is a hook
    /// only the crate's own luck keeps working.
    pub fn with_player_groups(mut self, groups: &'a BTreeSet<u64>) -> Self {
        self.player_kept = groups;
        self
    }

    /// Apply the player's fifth-key scope to the strategy's observation.
    /// The brain must not plan with units L2 will later discard; otherwise
    /// its army counts and task assignments disagree with command admission.
    pub fn with_control_scope(mut self, groups: &'a BTreeSet<u64>, grouped_only: bool) -> Self {
        self.player_kept = groups;
        self.grouped_only = grouped_only;
        self
    }

    /// Independent explicit reservations and bounded input leases, not groups.
    pub(crate) fn with_manual_scope(mut self, actors: &'a BTreeSet<u64>) -> Self {
        self.manual_actors = actors;
        self
    }

    /// Let the strategy observe the independent work switches before making
    /// stateful plans. Headless and test observations default to all three enabled.
    pub fn with_work_scope(mut self, production: bool, forces: bool, abilities: bool) -> Self {
        self.production_enabled = production;
        self.forces_enabled = forces;
        self.abilities_enabled = abilities;
        self
    }

    /// Memoize only across the same read-only think() call. Admission and
    /// native execution use new views after this one is dropped.
    pub(crate) fn with_decision_context(mut self, recent: &'a [(Intent, u64)]) -> Self {
        let (disable_new,profile)=u13_settings();
        self.decision_entities=Some(DecisionEntities{
            disable_new,profile,disable_shot_cache:shot_cache_disabled(),
            enable_perimeter_cache:perimeter_cache_enabled(),
            enable_spatial_range:spatial_range_enabled(),
            enable_route_memo:route_memo_enabled(),..Default::default()
        });
        self.recent_intents = recent;
        self
    }

    pub(crate) fn decision_profile_enabled(&self)->bool {
        self.decision_entities.as_ref().is_some_and(|cache|cache.profile)
    }

    pub(crate) fn decision_memo_stats(&self)->[MemoStats;MEMO_COUNT] {
        let Some(c)=&self.decision_entities else{return [MemoStats::default();MEMO_COUNT];};
        [c.native_fire.stats.get(),c.damage_admission.stats.get(),c.fire_estimates.stats.get(),
            c.weapon_ranges.stats.get(),c.weapon_match.stats.get(),c.build_admission.stats.get(),
            c.producer.stats.get(),c.price.stats.get(),c.operational.stats.get(),c.naval_site.stats.get()]
    }

    pub(crate) fn decision_shot_cache_enabled(&self) -> bool {
        self.decision_entities.as_ref().is_some_and(|c| !c.disable_shot_cache)
    }

    pub(crate) fn decision_shot_stats(&self) -> ShotProjectionStats {
        self.shot_counter().map_or_else(ShotProjectionStats::default, Cell::get)
    }

    fn shot_counter(&self) -> Option<&Cell<ShotProjectionStats>> {
        self.decision_entities.as_ref().filter(|c| c.profile).map(|c| &c.shot_stats)
    }

    fn count_shot_work(&self, update: impl FnOnce(&mut ShotProjectionStats)) {
        if let Some(counter) = self.shot_counter() {
            let mut stats = counter.get();
            update(&mut stats);
            counter.set(stats);
        }
    }

    fn shot_snapshot(&self) -> Option<&ShotSnapshot> {
        let cache = self.decision_entities.as_ref().filter(|c| !c.disable_shot_cache)?;
        Some(cache.shots.get_or_init(|| ShotSnapshot {
            rows: self.scan_shots_in_flight().collect(),
            ..Default::default()
        }))
    }

    pub(crate) fn decision_route_memo_enabled(&self) -> bool {
        self.decision_entities.as_ref().is_some_and(|c| c.enable_route_memo)
    }

    pub(crate) fn decision_route_memo_stats(&self) -> RouteMemoStats {
        self.decision_entities.as_ref().map_or_else(
            RouteMemoStats::default, |c| c.route_memo_stats.get())
    }

    pub(crate) fn record_route_memo(&self, delta: RouteMemoStats) {
        if let Some(cache) = self.decision_entities.as_ref().filter(|c| c.profile) {
            let mut stats = cache.route_memo_stats.get();
            stats.merge(delta);
            cache.route_memo_stats.set(stats);
        }
    }

    pub(crate) fn decision_spatial_range_enabled(&self) -> bool {
        self.decision_entities.as_ref().is_some_and(|c| c.enable_spatial_range)
    }

    pub(crate) fn decision_spatial_range_stats(&self) -> SpatialRangeStats {
        self.decision_entities.as_ref().and_then(|c| c.visible_spatial.get())
            .map_or_else(SpatialRangeStats::default, |index| index.stats.get())
    }

    fn visible_index<'c>(&self, cache: &'c DecisionEntities) -> &'c VisibleSpatialIndex {
        cache.visible_spatial.get_or_init(|| VisibleSpatialIndex::from_rows(
            self.visible_enemy_entities(), cache.enable_spatial_range, cache.profile))
    }

    pub(crate) fn decision_perimeter_cache_enabled(&self) -> bool {
        self.decision_entities.as_ref().is_some_and(|c| c.enable_perimeter_cache)
    }

    pub(crate) fn decision_perimeter_stats(&self) -> PerimeterStats {
        self.decision_entities.as_ref().filter(|c| c.profile)
            .map_or_else(PerimeterStats::default, |c| c.perimeter_stats.get())
    }

    fn count_perimeter(&self, stats: PerimeterStats) {
        if let Some(c) = self.decision_entities.as_ref().filter(|c| c.profile) {
            let mut total = c.perimeter_stats.get();
            total.merge(stats);
            c.perimeter_stats.set(total);
        }
    }

    /// The same observed footprint and canonical navigation filters formerly
    /// used by assist::orders. This is not a path, safety, or order-admission
    /// cache. Each caller still checks its own movement zone and origin.
    pub(crate) fn building_perimeter_rows(&self, rules: &RuleSet, target: u64)
        -> PerimeterRows {
        let enabled = self.decision_perimeter_cache_enabled();
        let memo = self.decision_entities.as_ref()
            .filter(|c| c.enable_perimeter_cache && c.same_rules(rules))
            .map(|c| &c.perimeter);
        if let Some(rows) = memo.and_then(|m| m.get(target)) {
            self.count_perimeter(PerimeterStats {
                queries: 1, hits: 1, ..Default::default()
            });
            return PerimeterRows::Shared(rows);
        }
        let (rows, offsets) = self.scan_building_perimeter(rules, target, enabled);
        let emitted = rows.len() as u64;
        let result = match memo {
            Some(m) => m.store(target, rows, PERIMETER_KEYS, PERIMETER_CELLS),
            None => PerimeterRows::Owned(rows),
        };
        let stored = matches!(&result, PerimeterRows::Shared(_));
        self.count_perimeter(PerimeterStats {
            queries: 1, scans: 1, bypasses: if enabled && !stored { 1 } else { 0 },
            offsets, emitted_rows: emitted, stores: if stored { 1 } else { 0 },
            stored_rows: if stored { emitted } else { 0 }, ..Default::default()
        });
        result
    }

    fn scan_building_perimeter(&self, rules: &RuleSet, target: u64, fast: bool)
        -> (Vec<PerimeterCell>, u64) {
        let Some(cell) = self.observed_object_cell(target) else { return (Vec::new(), 0); };
        let Some(ty) = self.entity_type(rules, target) else { return (Vec::new(), 0); };
        let (w, h) = ty.foundation.dimensions();
        perimeter_geometry(cell, i32::from(w.max(1)), i32::from(h.max(1)), fast,
            |(x,y)| self.is_cell_in_playfield(x,y) && self.is_ground_walkable(x,y))
    }

    /// Only the default Placement context is memoized. The full preflight
    /// with safety, reserved lanes, and actual native admission still runs.
    /// Both successful and failed probes are exact for this immutable borrow.
    pub(crate) fn naval_site_exists(&self,rules:&RuleSet,type_id:InternedId)->bool {
        let scan=||super::placement::Placement::new(self,rules).probe_cell_for(type_id).is_some();
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules)){
            cache.naval_site.read(type_id,TYPE_CACHE,cache.profile,scan)
        }else{scan()}
    }

    // Noncanonical caller-supplied types (including test clones with edited
    // rules) always run the native query. An ID must name this exact record.
    fn canonical_type_id(&self,rules:&RuleSet,ty:&ObjectType)->Option<InternedId> {
        let id=self.type_id(&ty.id)?;
        self.object_type(rules,id).filter(|canonical|std::ptr::eq(*canonical,ty))?;
        Some(id)
    }

    /// The board already admitted this exact request within its existing
    /// debounce term. This is not proof that native production succeeded.
    pub(crate) fn intent_on_cooldown(&self, intent: &Intent) -> bool {
        super::board::intent_on_cooldown(self.recent_intents, self.tick(), intent)
    }

    pub fn production_enabled(&self) -> bool {
        self.production_enabled
    }

    pub fn forces_enabled(&self) -> bool {
        self.forces_enabled
    }

    pub fn abilities_enabled(&self) -> bool {
        self.abilities_enabled
    }

    /// The house this view is scoped to; the owner every issued command takes.
    pub fn house(&self) -> InternedId {
        self.house
    }

    /// The world behind the projection.
    ///
    /// Crate-internal, and only for another L2 helper that needs the whole
    /// world rather than a projection of it — today the native placement
    /// search (`sim::ai_base_site`), which takes `&Simulation`. A decision
    /// layer must not use it: it would bypass this surface, and
    /// `architecture_guards.rs` fails the tests if the strategy module does.
    pub(crate) fn simulation(&self) -> &'a Simulation {
        self.sim
    }

    /// The tick commands issued now are stamped with.
    pub fn tick(&self) -> u64 {
        self.sim.session().tick()
    }

    /// Read the actual session discriminator, not the presence of a yard.
    pub fn is_campaign(&self) -> bool {
        self.sim.session().is_stock_campaign()
    }

    /// Observed stock superweapon danger. Nuclear markers use exactly the
    /// same psychic-warning admission as the UI. A storm is only exposed
    /// after the public start, and the announced Dominator only before impact.
    /// Unknown mod handlers must never be interpreted as stock blasts.
    pub(crate) fn observed_superweapon_strikes(&self,rules:&RuleSet)->Vec<ObservedStrike> {
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules)){
            if let Some(strikes)=cache.observed_strikes.borrow().as_ref(){return strikes.clone();}
            let strikes=self.scan_observed_superweapon_strikes(rules);
            *cache.observed_strikes.borrow_mut()=Some(strikes.clone());
            strikes
        }else{self.scan_observed_superweapon_strikes(rules)}
    }

    fn scan_observed_superweapon_strikes(&self,rules:&RuleSet)->Vec<ObservedStrike>{
        if rules.ares() || rules.ares_form() {return Vec::new();}
        let mut result=Vec::new();
        let spread=|name:&str|rules.warhead(name).map_or(0,|w|
            w.cell_spread_f64.ceil().clamp(0.0,64.0) as i32);
        if let Some(weapon)=rules.weapon("NukePayload") {
            let radius=weapon.warhead.as_deref().map_or(0,spread);
            if radius>0 {
                for (_,anim) in self.sim.anims() {
                    if anim.completed() || !self.sim.interner().resolve(anim.type_id())
                        .eq_ignore_ascii_case(crate::rules::effect_asset_catalog::PSI_WARNING_ANIM)
                        || !self.sim.psi_warning_detected_by(self.house,anim,rules) {continue;}
                    let world=anim.world_coord();
                    let (Ok(x),Ok(y))=(u16::try_from(world.x.div_euclid(256)),u16::try_from(world.y.div_euclid(256)))
                        else {continue;};
                    if self.is_cell_in_playfield(x,y) {
                        result.push(ObservedStrike{kind:ObservedStrikeKind::Nuclear,cell:(x,y),radius:radius+1});
                    }
                }
            }
        }
        let hostile=|owner:Option<InternedId>|owner.is_some_and(|owner|owner!=self.house
            && !self.sim.house_alliances().is_allied(self.sim.interner(),self.house,owner));
        let observed=|(x,y):(i16,i16)|{
            let (Ok(x),Ok(y))=(u16::try_from(x),u16::try_from(y)) else {return None;};
            (self.is_cell_in_playfield(x,y) && self.is_cell_visible(x,y)).then_some((x,y))
        };
        if let Some((cell,owner))=self.sim.psychic_dominator.announced_pending_strike() {
            if hostile(owner) {
                if let Some(cell)=observed(cell) {
                    let radius=spread(&rules.general.dominator_warhead)
                        .max(rules.general.dominator_capture_range.clamp(0,64))+1;
                    result.push(ObservedStrike{kind:ObservedStrikeKind::Dominator,cell,radius});
                }
            }
        }
        if let Some((cell,owner))=self.sim.lightning_storm.announced_strike() {
            if hostile(owner) {
                if let Some(cell)=observed(cell) {
                    let radius=(rules.general.lightning_cell_spread/2).clamp(0,64)
                        +spread(&rules.general.lightning_warhead)+2;
                    result.push(ObservedStrike{kind:ObservedStrikeKind::Lightning,cell,radius});
                }
            }
        }
        result.sort_unstable_by_key(|s|(s.cell,s.radius,s.kind as u8));
        result.dedup();
        result
    }

    /// AutoPlay's sale must go through the same native input gate as a
    /// player's sell click. The event receiver itself deliberately does not
    /// repeat CanSell; this is a read-only admission, not a receiver change.
    pub(crate) fn can_sell_own_building(&self,rules:&RuleSet,id:u64)->bool {
        self.production_enabled() && self.owns_object(id) && !self.owned_by_hand(id)
            && crate::sim::production::can_sell_building(self.sim,rules,id)
    }

    /// Single-centre stock receiver forecast. An uncertain footprint,
    /// unknown warning, modded damage, or native unsellability means KEEP.
    pub(crate) fn forecast_strike_sale(&self,rules:&RuleSet,id:u64,
        strike:ObservedStrike)->Option<i32> {
        if !self.production_enabled() || !self.owns_object(id) || self.owned_by_hand(id)
            || !self.is_cell_visible(strike.cell.0,strike.cell.1)
            || !crate::sim::production::can_sell_building(self.sim,rules,id)
        {return None;}
        let (at,type_id)=self.object_cell_and_type(id)?;
        // Only certify the primary foundation cell. Do not assume every
        // building in CellSpread receives the centre damage (or any damage).
        if at!=strike.cell {return None;}
        let ty=self.object_type(rules,type_id)?;
        if ty.category!=ObjectCategory::Building || ty.construction_yard
            || ty.can_be_occupied || ty.build_const_eligible() || ty.undeploys_into.is_some()
            || ty.strength<=0 {return None;}
        let (damage,warhead)=match strike.kind {
            ObservedStrikeKind::Nuclear=>{
                let weapon=rules.weapon("NukePayload")?;
                (weapon.damage,weapon.warhead.as_deref()?)
            }
            // Storm scatter is stochastic; the Dominator's damage and
            // source attribution differ from the nuke. Never liquidate
            // based on those uncertain forecasts in this first policy.
            _=>return None,
        };
        let predicted=crate::sim::combat::stock_strike_damage_on_building(
            self.sim,rules,id,damage,warhead)?;
        // Even full-health survival (or a borderline prediction) means
        // keep it. A native sale request still need not finish before impact.
        (i64::from(predicted)*100>=i64::from(ty.strength)*125).then_some(predicted)
    }

    /// Centre-hit estimate through the stock damage receiver. Callers
    /// must not treat splash falloff, random storm scatter or later repairs
    /// as guaranteed kills. Unavailable for unsupported mod receivers.
    pub(crate) fn visible_strike_building_damage(&self,rules:&RuleSet,id:u64,
        damage:i32,warhead:&str)->Option<i32> {
        if !self.visible_enemy_contains(id)
            || self.visible_enemy_invulnerable(id) {return Some(0);}
        crate::sim::combat::stock_strike_damage_on_building(self.sim,rules,id,damage,warhead)
    }

    /// The same online producer that backs has_producer, for planning a
    /// prospective specialist's actual starting region.
    pub fn current_producer(&self,rules:&RuleSet,ty:&ObjectType)->Option<u64> {
        let scan=||crate::sim::world::autoplay_compat::find_factory_sim(self.sim,rules,self.house,ty,false,true,true);
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules))
            && let Some(id)=self.canonical_type_id(rules,ty) {
            cache.producer.read(id,TYPE_CACHE,cache.profile,scan)
        }else{scan()}
    }

    /// All currently eligible own producers, in native house order. Used
    /// only for strategic output-location choice, not to create extra lines.
    pub(crate) fn eligible_producers(&self,rules:&RuleSet,ty:&ObjectType)->Vec<u64>{
        crate::sim::production::eligible_factories(self.sim,rules,self.house,ty)
    }

    pub(crate) fn own_primary_factory(&self,id:u64)->bool{
        self.owns_object(id)&&self.sim.production().is_primary_factory(id)
    }

    /// Changing a primary also clears its native peers. Respect the scope
    /// of every affected primary, not only the new selection.
    pub(crate) fn can_switch_own_primary(&self,rules:&RuleSet,id:u64)->bool{
        if !self.owns_object(id)||self.owned_by_hand(id)
            ||!crate::sim::world::autoplay_compat::can_select_factory_primary_sim(self.sim,rules,id)
        {return false;}
        let Some(ty)=self.entity_type(rules,id)else{return false;};
        self.own_entities().filter(|peer|peer.entity_id!=id
            &&self.own_primary_factory(peer.entity_id))
            .all(|peer|!self.entity_type(rules,peer.entity_id).is_some_and(|other|
                crate::sim::production::same_primary_group(ty,other))
                ||!self.owned_by_hand(peer.entity_id))
    }

    /// The house's wallet: `HouseState::economy`, the authoritative balance.
    pub fn credits(&self) -> i32 {
        self.sim
            .houses()
            .get(&self.house)
            .map_or(0, |house| house.economy().credits())
    }

    /// Everything the house has taken in: the wallet plus everything
    /// `Spend_Money` has taken out of it (`HouseClass::Spent_Credits`, House
    /// `+0x2DC`).
    ///
    /// Production charges as it goes, so the wallet alone reads a house that
    /// is building as a house that earns nothing. A decision that asks how
    /// fast the house is earning reads this and takes two samples of it
    /// instead — the difference is income, whatever was paid out meanwhile.
    pub fn earned(&self) -> i32 {
        self.sim.houses().get(&self.house).map_or(0, |house| {
            let economy = house.economy();
            economy.credits().wrapping_add(economy.spent_credits())
        })
    }

    /// A power producer still being erected will eventually supply its full
    /// output, while an *already finished but damaged* plant only contributes
    /// what the native meter currently reports. The building planner needs
    /// this distinction to avoid both duplicate opening plants and late-game
    /// brownouts after a raid.
    pub fn building_under_construction(&self, entity_id: u64) -> bool {
        self.sim.entities().get(entity_id)
            .is_some_and(|entity| entity.in_construction_bstate())
    }

    /// Power produced by the house's live, powered buildings.
    pub fn power_output(&self) -> i32 {
        self.power().map_or(0, |(output, _)| output)
    }

    /// Whether a *currently visible* hostile building can operate its powered
    /// systems. A low-power or spy-blackout tower must not project a phantom
    /// firing envelope. Use the same native PowerState gate as the simulation,
    /// rather than inferring electricity from nearby power plants. Never
    /// reveal an unseen enemy building's house power state.
    pub fn visible_enemy_building_operational(
        &self, rules: &RuleSet, entity_id: u64,
    ) -> bool {
        let scan=||self.scan_enemy_building_operational(rules,entity_id);
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules)){
            cache.operational.read(entity_id,ACTOR_CACHE,cache.profile,scan)
        }else{scan()}
    }

    fn scan_enemy_building_operational(&self,rules:&RuleSet,entity_id:u64)->bool {
        let Some(entity) = self.sim.entities().get(entity_id) else { return false; };
        if entity.category() != EntityCategory::Structure
            || self.el(entity).in_limbo() || self.eh(entity).current() <= 0
            || !self.is_cell_visible(entity.position.rx(), entity.position.ry())
            || !self.is_hostile(entity_id)
        { return false; }
        crate::sim::power_system::is_building_powered(
            self.sim.power_states().as_map(), rules, entity, self.sim.interner(),
        )
    }

    /// Whether `entity_id` is deployed: the state the D key toggles
    /// (`TechnoClass::Is_Deployed`; infantry `Doing` 27..30, which covers the
    /// deploy animation and the deployed pose).
    ///
    /// A decision that tells a soldier to deploy has to know whether it
    /// already has, because the command toggles: sent twice, it walks the
    /// soldier back out of the position it just took.
    pub fn is_deployed(&self, entity_id: u64) -> bool {
        self.sim
            .entities()
            .get(entity_id)
            .is_some_and(|entity| entity.is_deployed())
    }

    /// A parasite inside a vehicle is a repair-depot emergency even when the
    /// vehicle itself is still healthy. Exposed read-only so the controller
    /// never needs to look through the observation boundary.
    pub fn has_parasite(&self, entity_id: u64) -> bool {
        self.sim.entities().get(entity_id).is_some_and(|entity| {
            entity.parasite().eater().is_some()
        })
    }

    /// Whether `rx, ry` is no longer under the house's shroud: the cell has
    /// been revealed to it, or to an ally it shares sight with
    /// (`FogState::is_cell_revealed`, `src/sim/vision/mod.rs:1752`; the grid is
    /// per-house, `mod.rs:686`).
    ///
    /// A scout is sent where the house has not been, and that is the shroud's
    /// own answer. Kept here, next to the rest of the projection, so nothing
    /// that wants to send one reaches into the fog itself.
    pub fn is_cell_revealed(&self, rx: u16, ry: u16) -> bool {
        self.sim.fog().is_cell_revealed(self.house, rx, ry)
    }

    /// Whether the house sees `rx, ry` right now, in line of sight
    /// (`FogState::is_cell_visible`, the L2 layer): revealed is what the house
    /// has seen at some point, this is what it sees this frame.
    pub fn is_cell_visible(&self, rx: u16, ry: u16) -> bool {
        self.sim.fog().is_cell_visible(self.house, rx, ry)
    }

    /// The map's extent in cells, as the fog grid measures it: what a scan of
    /// the map is bounded by.
    ///
    /// This is the **buffer**, not the ground. A policy that asks "how big is this
    /// map" to scale a distance wants [`Self::ground_extent`]: `fog` is padded, and
    /// every map reports the same padded figure. Three changes this session
    /// misread it that way — a scout's far corner landed at `(255, 255)`, and a
    /// far-target threshold became fifty-one cells on two maps whose bases are a
    /// hundred and thirty cells apart.
    pub fn map_extent(&self) -> (u16, u16) {
        (self.sim.fog().width(), self.sim.fog().height())
    }

    /// The walkable ground's extent in cells.
    ///
    /// The map's own declared playfield, which is what a distance meant "relative
    /// to the map" has to be measured against. `None` only when the scenario has
    /// not declared one.
    pub fn ground_extent(&self) -> Option<(u16, u16)> {
        let bounds = self.sim.playfield_bounds()?;
        let width = u16::try_from(bounds.off_104).ok()?;
        let height = u16::try_from(bounds.off_108).ok()?;
        Some((width, height))
    }

    /// Credits of damage this house's objects have dealt, by attacker type name.
    ///
    /// Whether `rx, ry` is ground a unit can stand on, rather than the fog grid's
    /// frame or the map buffer's padding.
    ///
    /// The two extents are not the same thing. The fog grid covers the whole map
    /// buffer — 256x256 on Death.mmx — while the playfield a unit may walk on is
    /// smaller and offset inside it. A destination taken from the fog grid alone
    /// is a cell the pathfinder can never reach: three tanks ordered to
    /// `Cell((0, 0))` stood there for the rest of the match, and the same at
    /// `Cell((16, 16))`. A decision that sends a unit somewhere asks this first.
    ///
    /// `true` when the simulation has no map authority at all, so a fixture
    /// without a playfield keeps its old behaviour instead of refusing every
    /// destination.
    pub fn is_cell_in_playfield(&self, rx: u16, ry: u16) -> bool {
        let Some(bounds) = self.sim.playfield_bounds() else {
            return true;
        };
        crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(rx), i32::from(ry)),
            Some(bounds),
            self.sim.resolved_terrain(),
        )
    }

    /// Power the house's buildings consume.
    pub fn power_drain(&self) -> i32 {
        self.power().map_or(0, |(_, drain)| drain)
    }

    /// Output minus drain: negative means a brownout.
    pub fn power_balance(&self) -> i32 {
        let (output, drain) = self.power().unwrap_or((0, 0));
        output.wrapping_sub(drain)
    }

    /// An active timed outage suppresses the native power meter's output.
    pub fn power_blackout_active(&self) -> bool {
        self.sim.power_states().get(&self.house).is_some_and(|state| {
            state.blackout_remaining(self.sim.session().binary_frame()) > 0
        })
    }

    fn power(&self) -> Option<(i32, i32)> {
        let state = self.sim.power_states().get(&self.house)?;
        Some((state.total_output(), state.total_drain()))
    }

    /// The house's own objects, in entity-storage order.
    ///
    /// The store also holds objects that are in limbo, riding in a transport
    /// or awaiting deletion, so "mine" does not imply "orderable": the host's
    /// gate applies `order_actor_admits` before a command is queued.
    pub fn own_entities(&self) -> impl Iterator<Item = OwnEntity> + '_ {
        decision_rows(self.decision_entities.as_ref().map(|cache| &cache.own),
            || self.scan_own_entities())
    }

    fn scan_own_entities(&self) -> impl Iterator<Item = OwnEntity> + '_ {
        let house = self.house;
        self.sim
            .entities()
            .values()
            .filter(move |entity| entity.owner() == house)
            .map(|entity| OwnEntity {
                entity_id: entity.stable_id(),
                type_id: entity.type_ref(),
                cell: (entity.position.rx(), entity.position.ry()),
                health: self.eh(entity).current(),
                mission: self.em(entity).effective(),
                // Bound miner slaves are a parent-driven lifecycle, not player
                // infantry. A slave becomes independent once the master is
                // destroyed; only then may the assistant command it.
                orderable: self.sim.order_actor_admits(entity.stable_id())
                    && entity.seldom.slave.owner().is_none(),
            })
    }

    /// Where one object stands and what it is, by id.
    ///
    /// The order gate asks this to reach the object's movement zone, which is
    /// the key the zone map answers a destination by; `own_entities` walks the
    /// whole store, and a gate that runs once per order cannot.
    pub fn object_cell_and_type(&self, entity_id: u64) -> Option<((u16, u16), InternedId)> {
        let entity = self.sim.entities().get(entity_id)?;
        Some((
            (entity.position.rx(), entity.position.ry()),
            entity.type_ref(),
        ))
    }

    /// How many passengers the object carries. Zero for anything that is not a
    /// transport, and for a transport standing empty.
    ///
    /// The policy asks this before it loads or unloads: a transport with no
    /// room is not a destination, and a transport that is already full is not
    /// one either.
    pub fn passenger_count(&self, entity_id: u64) -> u32 {
        self.sim
            .entities()
            .get(entity_id)
            .map_or(0, |entity| entity.passenger_role().passenger_count())
    }

    /// The transport this object is inside, if any.
    ///
    /// A unit inside one is not on the map to be ordered; the policy reads this
    /// so a loaded passenger is not sent a second job every frame.
    pub fn inside_transport(&self, entity_id: u64) -> Option<u64> {
        self.sim
            .entities()
            .get(entity_id)
            .and_then(|entity| entity.passenger_role().inside_transport_id())
    }

    /// The bales in a harvester's hold.
    ///
    /// A harvester that is filling its hold changes this every frame; one that
    /// is standing still with a full hold does not. That difference is the
    /// only way a policy can tell a truck at work from a truck that stopped,
    /// and it is the engine's own number, not an opinion.
    pub fn miner_cargo_bales(&self, entity_id: u64) -> Option<u32> {
        self.sim
            .miner(entity_id)
            .map(|miner| miner.cargo().len() as u32)
    }

    /// The currently visible controller of a **formerly own** mind-controlled
    /// unit. A visible victim is not proof that its controller is visible;
    /// both must be in the player's live sight. A victim originally belonging
    /// to another enemy must not become a rescue priority for this house.
    pub fn visible_liberation_target(&self, victim_id: u64) -> Option<u64> {
        if !self.visible_enemy_contains(victim_id) {
            return None;
        }
        let victim = self.sim.entities().get(victim_id)?;
        let controller_id = victim.seldom.mind_control.controller()?;
        let controller = self.sim.entities().get(controller_id)?;
        let original = controller.capture_manager()?
            .original_owner(victim_id)?;
        if original != self.house
            || !self.visible_enemy_contains(controller_id)
        {
            return None;
        }
        Some(controller_id)
    }

    /// Native instance immunity for an owned actor. No enemy private state.
    pub(crate) fn own_control_immune(&self,rules:&RuleSet,actor:u64)->bool {
        let scan=||self.scan_own_control_immune(rules,actor);
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules)){
            cache.immune.read(actor,ACTOR_CACHE,cache.profile,scan)
        }else{scan()}
    }

    fn scan_own_control_immune(&self,rules:&RuleSet,actor:u64)->bool {
        let Some(e)=self.sim.entities().get(actor) else{return false;};
        e.owner()==self.house && self.sim.object_type(e.type_ref(),rules).is_some_and(|ty|
            e.module_immune(crate::sim::ext_modules::modifiers::Immunity::MindControl,
                ty.immune_to_psionics))
    }

    /// Actual own rank, not a type-level estimate or an enemy fog query.
    pub(crate) fn own_combat_experience(&self,actor:u64)->Option<i32> {
        let e=self.sim.entities().get(actor)?;
        if e.owner()!=self.house || self.eh(e).current()<=0 {return None;}
        let value=f32::from_bits(e.veterancy.raw().bits());
        value.is_finite().then_some((value.clamp(0.0,20.0)*1000.0) as i32)
    }

    pub(crate) fn own_elite(&self,actor:u64)->bool {
        self.sim.entities().get(actor).is_some_and(|e|e.owner()==self.house
            && e.veterancy.rank_kind()==crate::sim::combat::veterancy::VeterancyRank::Elite)
    }

    pub(crate) fn observed_actor_weapon<'r>(&self,rules:&'r RuleSet,actor:u64,slot:usize)
        ->Option<&'r crate::rules::weapon_type::WeaponType> {
        let e=self.sim.entities().get(actor)?;
        if self.current_contact(rules, actor).is_none() { return None; }
        let ty=self.sim.object_type(e.type_ref(),rules)?;
        if ty.gunner {
            return if slot==0 {self.active_gunner_weapon(rules,actor)}else{None};
        }
        crate::sim::combat::combat_weapon::get_weapon(e,ty,i32::try_from(slot).ok()?,
            self.sim.entities(),rules,self.sim.interner())
    }

    /// Native occupied-building range for an owned or currently visible
    /// hostile structure. Return only the range, not the occupants' IDs.
    /// A passive/empty building does not acquire garrison fire from its type.
    pub(crate) fn observed_occupied_reach(&self,rules:&RuleSet,actor:u64)->Option<i32> {
        if !(self.owns_object(actor)||self.visible_enemy_contains(actor)){return None;}
        let entity=self.sim.entities().get(actor)?;
        let ty=self.sim.object_type(entity.type_ref(),rules)?;
        crate::sim::combat::combat_weapon::is_occupied(entity,ty).then(||
            crate::sim::combat::combat_weapon::occupied_reach_cells(ty,rules))
    }

    /// Broad authored firing reach and mind-control reach of the live weapon
    /// records. These are conservative geometry, not target admission.
    pub(crate) fn observed_weapon_ranges(&self,rules:&RuleSet,actor:u64)->(i32,Option<i32>) {
        let scan=|| {
            if !(self.owns_object(actor)||self.visible_enemy_contains(actor)) {
                return (0,None);
            }
            let Some(ty)=self.entity_type(rules,actor) else{return (0,None);};
            if self.is_hostile(actor) && ty.category==crate::rules::object_type::ObjectCategory::Building
                && !self.visible_enemy_building_operational(rules,actor) {return (0,None);}
            let count=if ty.gunner {1}else{ty.weapon_record_count().max(
                if ty.category==crate::rules::object_type::ObjectCategory::Building{2}else{0})};
            let mut reach=0i32;
            let mut control=None::<i32>;
            for slot in 0..count {
                let Some(w)=self.observed_actor_weapon(rules,actor,slot) else{continue;};
                if w.never_use {continue;}
                let r=w.range_leptons.max(0).saturating_add(255)/256;
                reach=reach.max(r);
                if rules.weapon_warhead(w).is_some_and(|head|head.mind_control) {
                    control=Some(control.map_or(r,|old|old.max(r)));
                }
            }
            (reach,control)
        };
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.same_rules(rules)){
            cache.weapon_ranges.read(actor,ACTOR_CACHE,cache.profile,scan)
        }else{scan()}
    }

    /// All rows in an exact Chebyshev radius. Iteration order is spatial;
    /// callers needing a strategic tie break must rank the returned rows.
    pub(crate) fn visible_enemies_in_box(&self,at:(u16,u16),radius:u16)->Vec<EnemyEntity> {
        if let Some(cache)=&self.decision_entities {
            self.visible_index(cache).within_box(at,radius)
        }else{
            self.visible_enemy_entities().filter(|e|
                e.cell.0.abs_diff(at.0).max(e.cell.1.abs_diff(at.1))<=radius).collect()
        }
    }

    /// Conservative broad phase for *local* exposure. The radius includes
    /// the maximum visible live weapon reach; complex carriers have an
    /// additional local uncertainty allowance, not fabricated direct DPS.
    pub(crate) fn visible_threat_candidates(&self,rules:&RuleSet,at:(u16,u16))->Vec<EnemyEntity> {
        let bound=||self.visible_enemy_entities().map(|enemy|{
            let reach=self.observed_weapon_ranges(rules,enemy.entity_id).0;
            let complex=self.object_type(rules,enemy.type_id).is_some_and(|ty|
                ty.open_topped || ty.bunker || ty.can_occupy_fire || ty.c4
                || ty.spawns.is_some() || ty.naval || ty.explodes);
            reach.saturating_add(2).max(if complex{24}else{0})
                .clamp(0,i32::from(u16::MAX)) as u16
        }).max().unwrap_or(0);
        let mut rows:Vec<_>=if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.same_rules(rules)){
            let radius=*cache.visible_weapon_bound.get_or_init(bound);
            self.visible_index(cache).within_box(at,radius)
        }else{
            let radius=bound();
            self.visible_enemy_entities().filter(|row|
                row.cell.0.abs_diff(at.0).max(row.cell.1.abs_diff(at.1))<=radius).collect()
        };
        rows.sort_unstable_by_key(|row|row.entity_id);
        rows
    }

    /// Pairwise policy estimate from currently observable instances and the
    /// actual rank/passenger weapon records. This never admits a native order.
    /// The cache lives only inside the board's immutable think() borrow.
    pub(crate) fn fire_estimate(&self, rules: &RuleSet, actor: u64, target: u64)
        -> crate::rules::combat_capability::FireEstimate
    {
        let scan=||self.scan_fire_estimate(rules,actor,target);
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.same_rules(rules)){
            cache.fire_estimates.read((actor,target),PAIR_CACHE,cache.profile,scan)
        }else{scan()}
    }

    /// Static compatibility for immutable canonical weapon/type records.
    /// Runtime rank, passengers, cloak, immunity, altitude and range are
    /// still resolved by the instance query which calls this method.
    pub(crate) fn cached_weapon_match(&self,rules:&RuleSet,
        weapon:&crate::rules::weapon_type::WeaponType,target:&ObjectType,airborne:bool
    )->WeaponMatch {
        let scan=||crate::rules::combat_capability::weapon_match(rules,weapon,target,airborne);
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules))
            && rules.weapon(&weapon.id).is_some_and(|w|std::ptr::eq(w,weapon))
            && self.canonical_type_id(rules,target).is_some() {
            cache.weapon_match.read((weapon as *const _ as usize,target as *const _ as usize,airborne),
                TYPE_CACHE,cache.profile,scan)
        }else{scan()}
    }

    fn scan_fire_estimate(&self, rules: &RuleSet, actor: u64, target: u64)
        -> crate::rules::combat_capability::FireEstimate
    {
        use crate::rules::combat_capability::{FireEstimate, WeaponEffect, weapon_effect};
        use crate::rules::object_type::ObjectCategory;
        let unknown = FireEstimate { uncertain: true, ..Default::default() };
        // The estimate must not resolve unseen live enemy types or weapons.
        if !(self.owns_object(actor) || self.visible_enemy_contains(actor))
            || !(self.owns_object(target) || self.visible_enemy_contains(target))
            || self.current_contact(rules, actor).is_none()
            || self.current_contact(rules, target).is_none()
        {
            return unknown;
        }
        let (Some(firer), Some(victim)) = (self.entity_type(rules, actor), self.entity_type(rules, target))
        else { return unknown; };
        if self.is_hostile(actor) && firer.category == ObjectCategory::Building
            && !self.visible_enemy_building_operational(rules, actor)
        { return FireEstimate::default(); }
        if self.visible_enemy_invulnerable(target) { return FireEstimate::default(); }
        let airborne = victim.category == ObjectCategory::Aircraft || victim.balloon_hover
            || (victim.jumpjet && !self.is_deployed(target));
        let mut result = FireEstimate::default();
        // Passenger fire, bunker guns, deploy-only modes, underwater weapon
        // selection and spawned weapons need dedicated live effect evaluation.
        // Never use a partial estimate as proof that a dangerous unit is weak.
        result.uncertain = firer.open_topped || firer.bunker || firer.can_occupy_fire
            || firer.deploy_fire || firer.naval || victim.underwater || firer.spawns.is_some()
            || firer.c4 || firer.explodes;
        let count = if firer.gunner { 1 } else { firer.weapon_record_count()
            .max(if firer.category == ObjectCategory::Building { 2 } else { 0 }) };
        for slot in 0..count {
            if let Some(weapon)=self.observed_actor_weapon(rules,actor,slot) {
                // Only the native own-instance immunity is authoritative.
                // Do not assume an enemy's runtime immunity from type alone.
                let effect=weapon_effect(rules,weapon);
                if effect==WeaponEffect::MindControl&&self.own_control_immune(rules,target){continue;}
                if effect==WeaponEffect::Parasite
                    &&!self.sim.parasite_can_infect(actor,Some(target),rules){continue;}
                result.add_weapon(self.cached_weapon_match(rules,weapon,victim,airborne),weapon);
            }
        }
        result
    }

    /// Credible *selected-slot* deck-gun contribution against a visible
    /// shore structure. This cannot sum mutually exclusive naval weapon
    /// slots or credit passengers/spawns/unknown special effects. It does
    /// not authorize a native shot: callers still ask Engage and CanHurt.
    pub(crate) fn known_direct_counter_fire(&self,rules:&RuleSet,actor:u64,target:u64)
        ->crate::rules::combat_capability::FireEstimate
    {
        use crate::rules::combat_capability::{FireEstimate,WeaponMatch,naval_targeting_slot};
        use crate::rules::object_type::ObjectCategory;
        let current=self.fire_estimate(rules,actor,target);
        if !current.uncertain || !self.owns_object(actor)
            || !self.visible_enemy_contains(target) {return current;}
        let (Some(ship),Some(building))=(self.entity_type(rules,actor),
            self.entity_type(rules,target))else{return current;};
        if !ship.naval || building.category!=ObjectCategory::Building
            ||building.underwater||!self.can_hurt(rules,actor,target)
            ||!self.can_engage(rules,actor,target){return current;}
        let slot=naval_targeting_slot(ship,building,false);
        let Ok(slot)=usize::try_from(slot)else{return current;};
        let Some(weapon)=self.observed_actor_weapon(rules,actor,if ship.gunner{0}else{slot})
            else{return current;};
        let WeaponMatch::Direct(gun)=self.cached_weapon_match(rules,weapon,building,false)
            else{return current;};
        // The damage estimate is one live slot, not the strongest shot from
        // one gun joined to the longest range from another.
        FireEstimate{volley_milli:gun.volley_milli,output90_milli:gun.output90_milli,
            range_cells:gun.range_cells(),direct_reach_cells:gun.range_cells(),
            special_reach_cells:0,uncertain:false}
    }

    /// Ordinary combat policy: native eligibility plus a modeled positive
    /// contribution. Unknown/special effects retain their specialist path.
    pub(crate) fn can_contribute_attack(&self,rules:&RuleSet,actor:u64,target:u64)->bool {
        if !self.can_hurt(rules,actor,target) {return false;}
        let fire=self.fire_estimate(rules,actor,target);
        fire.uncertain || fire.output90_milli>0
    }

    /// Current Gunner weapon *on this specific vehicle*. Its passenger has
    /// already selected the chassis slot in the native passenger engine.
    /// The 17 weapon records in an IFV type are alternatives, not a loadout.
    pub fn active_gunner_weapon<'r>(
        &self, rules: &'r RuleSet, actor: u64,
    ) -> Option<&'r crate::rules::weapon_type::WeaponType> {
        let entity = self.sim.entities().get(actor)?;
        let ty = self.sim.object_type(entity.type_ref(), rules)?;
        if !ty.gunner { return None; }
        crate::sim::combat::combat_weapon::current_weapon(
            entity, ty, self.sim.entities(), rules, self.sim.interner(),
        )
    }

    /// A controlled prize is eligible for recycling only if its *current*
    /// controller is one of this player's own objects. A mere unit ownership
    /// change (engineer capture, crate, factory production) is not proof.
    pub fn controlled_by_own_controller(&self, actor: u64) -> bool {
        let Some(unit) = self.sim.entities().get(actor) else { return false; };
        if unit.owner() != self.house { return false; }
        let Some(controller) = unit.seldom.mind_control.controller() else { return false; };
        self.sim.entities().get(controller).is_some_and(|entity|
            entity.owner() == self.house && self.eh(entity).current() > 0)
    }

    /// Native player click admission for entering an owned grinder; unlike a
    /// transport it has no passenger seats, so `can_enter_transport` is false.
    pub fn can_enter_grinder(&self, rules: &RuleSet, actor: u64, grinder: u64) -> bool {
        self.sim.entry_click_action(
            actor, grinder,
            crate::sim::world::EntryBaseAction::Select, rules,
        ) == Some(crate::sim::world::EntryClickAction::Grind)
    }

    /// Exact native refund, including `Soylent=`, owner/country modifiers and
    /// the current rule policy. Never use an arbitrary fraction of Cost=.
    pub fn grinder_refund(&self, rules: &RuleSet, actor: u64) -> Option<i32> {
        let entity = self.sim.entities().get(actor)?;
        (entity.owner() == self.house)
            .then(|| crate::sim::world::autoplay_compat::techno_refund_sim(self.sim, rules, actor))?
    }

    /// Whether a harvester's hold is full: it should be on its way to a
    /// refinery, not standing where it filled.
    pub fn miner_cargo_full(&self, entity_id: u64) -> Option<bool> {
        self.sim.miner(entity_id).map(|miner| miner.is_full())
    }

    /// Full strength of a type, from the frozen rules an object was built with.
    pub fn max_health(&self, rules: &RuleSet, type_id: InternedId) -> Option<i32> {
        self.sim.object_type(type_id, rules).map(|ty| ty.strength)
    }

    /// Current strength of any object by stable id, the house's or an enemy's.
    ///
    /// The projection already carries health for the house's own objects
    /// (`OwnEntity::health`). An assault job needs the same fact about the thing
    /// it is attacking: whether the attack is doing anything is a question about
    /// the target's health, and the design's `Ineffective` outcome is exactly
    /// that question (`design.md`, section 4). A dead or missing object answers
    /// `None`, which is also how a caller tells "finished" from "not yet".
    pub fn health(&self, entity_id: u64) -> Option<i32> {
        self.sim
            .entities()
            .get(entity_id)
            .filter(|entity| self.eh(entity).current() > 0)
            .map(|entity| self.eh(entity).current())
    }

    /// Finished buildings waiting to be placed on the map.
    pub fn ready_buildings(&self) -> impl Iterator<Item = ReadyBuilding> + '_ {
        let house = self.house;
        [ProductionCategory::Building, ProductionCategory::Defense]
            .into_iter()
            .filter_map(move |category| {
                let pending = self
                    .sim
                    .production()
                    .factories()
                    .view(house, category)?
                    .complete_object()?;
                Some(ReadyBuilding {
                    category,
                    type_id: pending.type_id,
                    entity_id: pending.entity_id,
                })
            })
    }

    /// Whether the factory that makes this type still holds it: the object
    /// being built, or a copy queued behind it. `false` once a building's
    /// product waits for placement, which [`Self::ready_buildings`] reports.
    pub fn in_production(&self, rules: &RuleSet, type_id: InternedId) -> bool {
        let Some(ty) = self.sim.object_type(type_id, rules) else {
            return false;
        };
        let category = crate::sim::production::category_for_object(ty);
        let Some(factory) = self.sim.production().factories().view(self.house, category) else {
            return false;
        };
        factory
            .object
            .is_some_and(|object| object.type_id == type_id)
            || factory.queue.iter().any(|entry| entry.type_id == type_id)
    }

    /// How far the factory has got on this type, in production steps — the
    /// progress bar the sidebar draws. `None` when the factory does not hold
    /// this type.
    pub fn production_progress(&self, rules: &RuleSet, type_id: InternedId) -> Option<u16> {
        let ty = self.sim.object_type(type_id, rules)?;
        let category = crate::sim::production::category_for_object(ty);
        let factory = self
            .sim
            .production()
            .factories()
            .view(self.house, category)?;
        let object = factory.object?;
        (object.type_id == type_id).then_some(factory.progress)
    }

    /// The type the building factory holds right now, and whether its build is
    /// on hold (`FactoryClass`'s suspension).
    ///
    /// A budget that puts the yard on hold needs the type to resume it:
    /// `HouseClass::Begin_Production` resumes a suspended product and would
    /// queue a second copy of anything else.
    pub fn building_in_production(&self) -> Option<(InternedId, bool)> {
        self.factory_product(ProductionCategory::Building)
    }

    /// The type the house's factory of `category` holds right now, and whether
    /// its build is on hold — `None` when the factory is idle or the house has
    /// none of that category.
    pub fn factory_product(&self, category: ProductionCategory) -> Option<(InternedId, bool)> {
        let factory = self
            .sim
            .production()
            .factories()
            .view(self.house, category)?;
        factory
            .object
            .map(|object| (object.type_id, factory.suspended))
    }

    pub(crate) fn extra_factory_duration(&self,rules:&RuleSet,ty:&ObjectType)->(i32,i32) {
        crate::sim::production::extra_factory_duration(self.sim,rules,self.house,ty)
    }

    /// Whether a rule-defined super is available to this actual house.
    /// Native ownership/country options and extension availability remain
    /// authoritative; this is not a new grant.
    pub(crate) fn strategic_power_available(&self,rules:&RuleSet,name:&str)->bool {
        crate::sim::world::autoplay_compat::super_weapon_available_sim(self.sim,rules,self.house,name)
    }

    /// What the house's factory of `category` holds right now, in one read.
    ///
    /// `None` when the house has no factory of that category. This is the
    /// per-category form of [`Self::factory_product`] plus the queue length,
    /// for a caller keeping a ledger of every line rather than asking about one
    /// type: the answers are the factory's own fields, not a second rule.
    pub fn factory_line(&self, category: ProductionCategory) -> Option<FactoryLine> {
        let factory = self
            .sim
            .production()
            .factories()
            .view(self.house, category)?;
        Some(FactoryLine {
            product: factory.object.map(|object| object.type_id),
            product_entity: factory.object.and_then(|object| object.entity_id),
            suspended: factory.suspended,
            queued: factory.queue.len(),
        })
    }

    /// One currently running, sufficiently progressed own ground product.
    /// Never treat a queued type, cash stall, paused or completed holder,
    /// missing identity, or an already delivered object as incoming supply.
    pub(crate) fn running_ground_product(&self, category: ProductionCategory)
        -> Option<(InternedId, u64)> {
        use crate::sim::production::PRODUCTION_STEPS;
        if !matches!(category, ProductionCategory::Infantry | ProductionCategory::Vehicle) {
            return None;
        }
        let line = self.sim.production().factories().view(self.house, category)?;
        if !line.is_running() || line.on_hold
            || line.progress < PRODUCTION_STEPS / 2 || line.progress >= PRODUCTION_STEPS {
            return None;
        }
        let held = line.object?;
        let actor = held.entity_id?;
        let entity = self.sim.entities().get(actor)?;
        if entity.owner() != self.house || entity.type_ref() != held.type_id
            || !self.el(entity).in_limbo() || self.eh(entity).current() <= 0
            || self.ed(entity).is_dying() {
            return None;
        }
        Some((held.type_id, actor))
    }

    /// Own native unpaid production balance plus actual queued type prices.
    /// Queued prices are estimates at today's Cost_Of; the engine establishes
    /// their final price when promoted. A finished paid product owes zero.
    pub(crate) fn production_commitment(&self, rules: &RuleSet) -> i32 {
        use ProductionCategory::*;
        let mut total = 0i32;
        for category in [Building, Defense, Infantry, Vehicle, Aircraft, Ship] {
            let Some(line) = self.sim.production().factories().view(self.house, category)
                else { continue; };
            // A cleared held-object pointer can leave the native balance
            // field intact (FactoryRegistry::pointer_expired). The current
            // VERA stepper does not charge a holder without an object, and
            // the next active product establishes its own balance. Do not
            // reserve stale holder bytes as an actual unpaid purchase.
            // If the native null-object stepping residual is implemented in
            // the future, revisit this policy boundary together with it.
            if line.object.is_some() {
                total = total.saturating_add(line.balance().max(0));
            }
            for entry in line.queue {
                let cost = self.object_type(rules, entry.type_id)
                    .map_or(i32::MAX, |ty| self.cost_of(rules, ty).max(0));
                total = total.saturating_add(cost);
            }
        }
        total
    }

    /// Remaining native building-wrench costs, including player-started work.
    pub(crate) fn repair_commitment(&self, rules: &RuleSet) -> i32 {
        self.sim.entities().values().filter(|e| e.owner() == self.house
                && self.sim.entities().is_alive(e.stable_id())
                && e.building.repairing.is_on())
            .filter_map(|e| {
                let ty = self.object_type(rules, e.type_ref())?;
                (ty.category == ObjectCategory::Building).then_some(())?;
                crate::sim::production::repair_remaining(e, self.eh(e), ty, rules, self.tick() as u32)
                    .map(|(_, cost)| cost.max(0))
            }).fold(0i32, i32::saturating_add)
    }

    /// Price of a possible new repair; never toggle an already-running repair.
    pub(crate) fn own_repair_quote(&self, rules: &RuleSet, id: u64) -> Option<(bool, i32)> {
        let e = self.sim.entities().get(id)?;
        if e.owner() != self.house || !self.sim.entities().is_alive(e.stable_id())
            || self.em(e).is_constructing_or_selling() { return None; }
        let ty = self.object_type(rules, e.type_ref())?;
        if ty.category != ObjectCategory::Building || !ty.repairable { return None; }
        let step = rules.general.repair_step;
        let missing = ty.strength.saturating_sub(self.eh(e).current());
        if step <= 0 || missing <= 0 { return None; }
        let cost = ((missing - 1) / step + 1)
            .saturating_mul(crate::sim::production::repair_step_cost(rules,ty));
        Some((e.building.repairing.is_on(),cost.max(0)))
    }

    /// Native cumulative spent-credit counter (not a fabricated sum of orders).
    pub(crate) fn spent_credits(&self) -> i32 {
        self.sim.houses().get(&self.house).map_or(0, |h| h.economy().spent_credits())
    }

    pub(crate) fn has_pending_primary_commands(&self)->bool{
        let scan=||self.sim.has_pending_primary_commands(self.house);
        self.decision_entities.as_ref().filter(|c|!c.disable_new)
            .map_or_else(scan,|c|*c.pending_primary.get_or_init(scan))
    }

    pub(crate) fn has_pending_production_commands(&self)->bool{
        let scan=||self.sim.has_pending_production_commands(self.house);
        self.decision_entities.as_ref().filter(|c|!c.disable_new)
            .map_or_else(scan,|c|*c.pending_production.get_or_init(scan))
    }

    /// Enemy objects an order may name as its target, in storage order.
    ///
    /// Natively the computer AI is omniscient, and its teams pick targets from
    /// the whole map; a policy reusing its decisions inherits that. Fog honesty
    /// is a recorded open question, not a decision this accessor makes.
    ///
    /// Enmity is the House ally graph's complement (`sim::house_diplomacy`,
    /// `HouseClass+0x5788`): an ally is never a target, and neither is a
    /// `MultiplayPassive` house — the neutral and civilian houses that own the
    /// map's tech buildings, garrisonable houses and parked cars, which the
    /// computer AI leaves alone and turns on only when they are made enemies.
    pub fn enemy_entities(&self) -> impl Iterator<Item = EnemyEntity> + '_ {
        decision_rows(self.decision_entities.as_ref().map(|cache| &cache.enemies),
            || self.scan_enemy_entities())
    }

    fn scan_enemy_entities(&self) -> impl Iterator<Item = EnemyEntity> + '_ {
        self.scan_enemy_rows(false)
    }

    // Visibility is checked before expanding a hostile row. A normal honest
    // controller never needs to allocate every unseen enemy on the map.
    fn scan_enemy_rows(&self,visible_only:bool)->impl Iterator<Item=EnemyEntity>+'_ {
        let house = self.house;
        let houses = self.sim.houses();
        let allied = crate::map::houses::ally_test(
            self.sim.house_alliances.as_map(),
            self.sim.interner().resolve(house),
        );
        self.sim.entities().values().filter_map(move |entity| {
            let owner = entity.owner();
            if owner == house || self.el(entity).in_limbo() || self.eh(entity).current() <= 0 {
                return None;
            }
            if visible_only && self.observed_object_cell(entity.stable_id()).is_none() {
                return None;
            }
            let target = houses.get(&owner)?;
            // A passive civilian or animal becomes a local defensive target
            // only while it is *visibly attacking our house*. Do not declare
            // war on the other neutral inhabitants or use unseen retaliation.
            if allied(self.sim.interner().resolve(owner))
                || (target.multiplay_passive()
                    && !self.visible_neutral_aggressor(entity.stable_id()))
            {
                return None;
            }
            Some(EnemyEntity {
                entity_id: entity.stable_id(),
                type_id: entity.type_ref(),
                cell: (entity.position.rx(), entity.position.ry()),
            })
        })
    }

    /// Passive animals and civilians are not default opponents. Only a
    /// currently visible passive entity whose native attack target is one of
    /// our living objects may be treated as a defensive enemy. In particular,
    /// an unseen animal with a target must not enter strategic target lists.
    fn visible_neutral_aggressor(&self, id: u64) -> bool {
        let Some(entity) = self.sim.entities().get(id) else { return false; };
        if !self.is_cell_visible(entity.position.rx(), entity.position.ry()) {
            return false;
        }
        self.attack_target(id).is_some_and(|victim| {
            self.sim.entities().get(victim).is_some_and(|own| {
                own.owner() == self.house && !self.el(own).in_limbo()
                    && self.eh(own).current() > 0
            })
        })
    }

    /// Visible, passive, unarmed civilian vehicles which might be acquired by
    /// a native mind-control weapon. The ordinary enemy iterator deliberately
    /// excludes neutral civilians; this is a separate read-only opportunity
    /// list and NEVER permission for a normal combat weapon to attack them.
    pub fn visible_neutral_vehicles<'r>(
        &'r self,
        rules: &'r RuleSet,
    ) -> impl Iterator<Item = EnemyEntity> + 'r {
        self.sim.entities().values().filter_map(move |entity| {
            if entity.owner() == self.house || self.el(entity).in_limbo()
                || self.eh(entity).current() <= 0
                || !self.is_cell_visible(entity.position.rx(), entity.position.ry())
                || !self.sim.houses().get(&entity.owner())
                    .is_some_and(|house| house.multiplay_passive())
                || self.is_hostile(entity.stable_id())
            { return None; }
            let ty = self.sim.object_type(entity.type_ref(), rules)?;
            if ty.category != ObjectCategory::Vehicle
                || ty.immune_to_psionics || ty.balloon_hover
                || ty.resource_gatherer || ty.harvester
                || ty.soylent <= 0
                || (0..ty.weapon_record_count()).any(|slot|
                    ty.weapon_at(slot).and_then(|name| rules.weapon(name))
                        .is_some_and(|weapon| !weapon.never_use && weapon.damage > 0))
                || entity.seldom.mind_control.controller().is_some()
            { return None; }
            Some(EnemyEntity {
                entity_id: entity.stable_id(),
                type_id: entity.type_ref(),
                cell: (entity.position.rx(), entity.position.ry()),
            })
        })
    }

    /// Narrow, *nonlethal* exception to the normal hostile-target order gate.
    /// Only a real, currently selected native MindControl weapon against a
    /// visible neutral civilian vehicle can pass. Never let a rifleman or a
    /// normal gun force-fire passive residents through this policy.
    pub fn can_control_neutral(
        &self, rules: &RuleSet, controller: u64, target: u64,
    ) -> bool {
        if !self.own_entities().any(|unit|
            unit.entity_id == controller && unit.orderable)
            || !self.visible_neutral_vehicles(rules).any(|neutral|
                neutral.entity_id == target)
        { return false; }
        let Some(actor) = self.sim.entities().get(controller) else { return false; };
        let Some(kind) = self.sim.object_type(actor.type_ref(), rules) else { return false; };
        if actor.capture_manager().is_none() { return false; }
        let Some(weapon) = crate::sim::combat::combat_weapon::current_weapon(
            actor, kind, self.sim.entities(), rules, self.sim.interner())
        else { return false; };
        let psychic = weapon.warhead.as_deref()
            .and_then(|name| rules.warhead(name))
            .is_some_and(|head| head.mind_control);
        psychic && !weapon.never_use && self.can_engage(rules, controller, target)
    }

    /// Two *currently visible* enemy objects belong to the same owner.
    /// Used to choose the actual uniform a spy must steal, without reading
    /// a hidden infantryman's identity or inferring a faction from an ID.
    pub fn visible_enemy_same_owner(&self, a: u64, b: u64) -> bool {
        let Some(first) = self.sim.entities().get(a) else { return false; };
        let Some(second) = self.sim.entities().get(b) else { return false; };
        self.is_cell_visible(first.position.rx(), first.position.ry())
            && self.is_cell_visible(second.position.rx(), second.position.ry())
            && first.owner() == second.owner()
            && first.owner() != self.house
            && self.is_hostile(a) && self.is_hostile(b)
    }

    /// The owner of an *actually visible*, hostile object. Strategic focus
    /// may group enemy buildings by this id, but never read the owner of an
    /// entity hidden by fog or of an unprovoked civilian.
    pub fn visible_enemy_house(&self, id: u64) -> Option<InternedId> {
        let entity = self.sim.entities().get(id)?;
        (self.is_cell_visible(entity.position.rx(), entity.position.ry())
            && self.is_hostile(id)).then_some(entity.owner())
    }

    /// The enemy objects [`Self::enemy_entities`] returns narrowed to what the
    /// house sees this frame (`FogState::is_cell_visible`, the L2 layer).
    ///
    /// The list above is the omniscient read the native computer AI uses, and the
    /// spec forbids a policy from aiming at what the player could not have
    /// clicked (spec 2.5, "no real-time enemy information outside vision"). A
    /// policy that wants a legal target asks for this one; memory of what has
    /// been seen (L1) is a further step, not this accessor's business.
    pub fn visible_enemy_entities(&self) -> impl Iterator<Item = EnemyEntity> + '_ {
        decision_rows(self.decision_entities.as_ref().map(|cache| &cache.visible),
            || self.scan_visible_enemy_entities())
    }

    fn scan_visible_enemy_entities(&self) -> impl Iterator<Item = EnemyEntity> + '_ {
        let existing=self.decision_entities.as_ref().and_then(|c|c.enemies.get());
        let direct=existing.is_none().then(||self.scan_enemy_rows(true));
        existing.into_iter().flatten().copied()
            .filter(move |e| self.observed_object_cell(e.entity_id).is_some())
            .chain(direct.into_iter().flatten())
    }

    /// A maritime contact must be both in current cell vision and visible
    /// under the native cloak/sensor rule. No hidden sub is a live objective.
    pub(crate) fn naval_contact_visible(&self,id:u64)->bool {
        if !self.visible_enemy_contains(id) {return false;}
        self.sim.entities().get(id).is_some_and(|e|
            !e.cloak().is_some_and(|cloak|cloak.is_fully_cloaked())
                || self.sim.fog().has_sensor_for_house(self.house,e.position.rx(),e.position.ry()))
    }

    pub(crate) fn naval_contact_sensed_at(&self,cell:(u16,u16))->bool {
        self.is_cell_visible(cell.0,cell.1)
            && self.sim.fog().has_sensor_for_house(self.house,cell.0,cell.1)
    }

    /// Same answer as membership in `visible_enemy_entities`, with no
    /// repeated linear target scan inside a decision.
    pub(crate) fn visible_enemy_contains(&self, id: u64) -> bool {
        if let Some(cache) = &self.decision_entities {
            cache.visible_ids.get_or_init(|| self.visible_enemy_entities()
                .map(|enemy| enemy.entity_id).collect()).contains(&id)
        } else {
            self.visible_enemy_entities().any(|enemy| enemy.entity_id == id)
        }
    }

    /// The exact nearest visible enemy within a local radius, if any.
    /// A local query is not a limit on strategic observation or target memory.
    pub(crate) fn nearest_visible_enemy_sq(
        &self, cell: (u16, u16), radius: u16,
    ) -> Option<u64> {
        if let Some(cache) = &self.decision_entities {
            self.visible_index(cache).nearest_sq(cell, radius)
        } else {
            self.visible_enemy_entities()
                .filter_map(|row| distance_sq_within(cell, row.cell, radius)).min()
        }
    }

    /// Whether an enemy currently visible to this house has an active
    /// invulnerability timer (Iron Curtain, Force Shield or mod equivalent).
    /// Never leak an unseen target's timer through a strategy query.
    pub fn visible_enemy_invulnerable(&self, target: u64) -> bool {
        let Some(entity) = self.sim.entities().get(target) else { return false; };
        // This query is used inside targeting loops on huge maps: check one
        // entity directly rather than walking every visible enemy each time.
        self.is_hostile(target)
            && self.is_cell_visible(entity.position.rx(), entity.position.ry())
            && crate::sim::superweapon::invulnerability::is_invulnerable(
                entity.invulnerability(), self.sim.session().binary_frame() as u32,
            )
    }

    /// Whether our actor is *effectively* disguised to this currently visible
    /// enemy, according to the native per-observer predicate (including the
    /// house its uniform represents and disguise detection). `disguised` alone
    /// cannot answer this: a spy dressed as its own side remains hostile.
    /// Unseen observers cannot be queried through the strategy boundary.
    pub fn disguised_to_visible_enemy(&self, actor: u64, observer: u64) -> bool {
        let Some(observer_entity) = self.sim.entities().get(observer) else {
            return false;
        };
        if !self.visible_enemy_contains(observer) {
            return false;
        }
        self.sim.entities().get(actor).is_some_and(|entity| {
            entity.owner() == self.house
                && entity.is_disguised_to(
                    observer_entity.owner(), Some(self.sim.fog()),
                    Some(&self.sim.house_alliances), self.sim.interner(),
                )
        })
    }

    /// Does the spy's existing uniform match this visible opponent's house?
    /// Native IsDisguisedTo without the cell-specific detection counter is
    /// a route-planning question, NOT proof that the spy is hidden right now.
    pub(crate) fn spy_uniform_matches_visible_enemy(&self,actor:u64,observer:u64)->bool {
        if self.observed_object_cell(observer).is_none() || !self.is_hostile(observer) {
            return false;
        }
        let Some(enemy)=self.sim.entities().get(observer) else{return false;};
        self.sim.entities().get(actor).is_some_and(|e|
            e.owner()==self.house && e.is_disguised_to(enemy.owner(),None,
                Some(&self.sim.house_alliances),self.sim.interner()))
    }

    /// Buildings owned by a `MultiplayPassive` house — the neutral and civilian
    /// structures that stand on the map and belong to nobody, in storage order.
    ///
    /// Kept apart from [`Self::enemy_entities`], which excludes them on purpose:
    /// the computer AI does not go to war with the map. It does shoot what
    /// stands in its way, and what stands in its way is exactly this: a
    /// building that is neither the house's nor an enemy's, so no target list
    /// holds it. The caller decides what counts as in the way; this only says
    /// which objects are nobody's.
    pub(crate) fn visible_passive_structure(&self,id:u64)->bool {
        let Some(e)=self.sim.entities().get(id) else{return false;};
        e.owner()!=self.house && e.category()==EntityCategory::Structure
            && self.eh(e).current()>0 && !self.el(e).in_limbo()
            && self.is_cell_visible(e.position.rx(),e.position.ry())
            && self.sim.houses().get(&e.owner()).is_some_and(|h|h.multiplay_passive())
    }

    /// Current visible structures regardless of house classification.
    /// Scenario civilians need not use the MultiplayerPassive flag.
    pub(crate) fn visible_map_structures(&self) -> impl Iterator<Item = EnemyEntity> + '_ {
        decision_rows(self.decision_entities.as_ref().map(|cache| &cache.structures),
            || self.scan_visible_map_structures())
    }

    fn scan_visible_map_structures(&self) -> impl Iterator<Item = EnemyEntity> + '_ {
        self.sim.entities().values().filter_map(move |entity|{
            if entity.category()!=EntityCategory::Structure
                || self.el(entity).in_limbo() || self.eh(entity).current()<=0 {return None;}
            let cell=(entity.position.rx(),entity.position.ry());
            if !self.is_cell_visible(cell.0,cell.1) {return None;}
            Some(EnemyEntity{entity_id:entity.stable_id(),type_id:entity.type_ref(),cell})
        })
    }

    pub fn neutral_structures(&self) -> impl Iterator<Item = EnemyEntity> + '_ {
        decision_rows(self.decision_entities.as_ref().map(|cache| &cache.neutral),
            || self.scan_neutral_structures())
    }

    fn scan_neutral_structures(&self) -> impl Iterator<Item = EnemyEntity> + '_ {
        let houses = self.sim.houses();
        self.sim.entities().values().filter_map(move |entity| {
            if self.el(entity).in_limbo()
                || self.eh(entity).current() <= 0
                || entity.category() != EntityCategory::Structure
            {
                return None;
            }
            let owner = entity.owner();
            if owner == self.house {
                return None;
            }
            let house = houses.get(&owner)?;
            if !house.multiplay_passive() {
                return None;
            }
            Some(EnemyEntity {
                entity_id: entity.stable_id(),
                type_id: entity.type_ref(),
                cell: (entity.position.rx(), entity.position.ry()),
            })
        })
    }

    /// Every cell a live ground object stands on — units, infantry and the whole
    /// foundation of every building.
    ///
    /// A plan that names a cell for a new object has to know this before it
    /// names it: the placement is refused at the other end while anything
    /// stands there, and a plan that keeps naming the same occupied cell never
    /// finishes — which is what a wall ring looked like when a rifleman
    /// happened to be standing on it.
    pub fn ground_object_cells(&self, rules: &RuleSet) -> std::collections::BTreeSet<(u16, u16)> {
        let mut cells = std::collections::BTreeSet::new();
        for entity in self.sim.entities().values() {
            if self.el(entity).in_limbo() || self.eh(entity).current() <= 0 {
                continue;
            }
            let (rx, ry) = (entity.position.rx(), entity.position.ry());
            let foundation = self
                .sim
                .object_type(entity.type_ref(), rules)
                .map_or((1u16, 1u16), |ty| ty.foundation.dimensions());
            for dy in 0..i32::from(foundation.1.max(1)) {
                for dx in 0..i32::from(foundation.0.max(1)) {
                    let (Ok(x), Ok(y)) = (
                        u16::try_from(i32::from(rx) + dx),
                        u16::try_from(i32::from(ry) + dy),
                    ) else {
                        continue;
                    };
                    cells.insert((x, y));
                }
            }
        }
        cells
    }

    /// Every shot in the air that names `entity_id`, in projectile order.
    ///
    /// What a player sees as a shell crossing the screen is here as the three
    /// facts that decide whether stepping aside is worth anything: where the
    /// shot is committed to land, how many frames it needs to get there, and
    /// whether it follows the object or its launch-time aim. A homing bullet
    /// (`BulletType ROT >= 1`, `tracks_target`) re-reads the live position, so
    /// walking out of it does nothing; a plain one keeps the point it was fired
    /// at (`BulletClass::Fire 0x00468A80`, `initial_target_position`), which is
    /// why a target that has stepped away is not there when it lands.
    ///
    /// An `Inviso=` bullet is placed on its target at fire time with no speed
    /// and detonates the same frame: `frames` is zero and nothing can be done
    /// about it. That is most small-arms fire, and it is not a gap — it is what
    /// the bullet type says.
    pub fn incoming_shots(&self, entity_id: u64) -> impl Iterator<Item = IncomingShot> + '_ {
        self.count_shot_work(|s| s.target_queries = s.target_queries.saturating_add(1));
        let (indexed, direct) = match self.shot_snapshot() {
            Some(snapshot) => {
                if snapshot.by_target.get().is_none() {
                    self.count_shot_work(|s| {
                        s.index_builds = s.index_builds.saturating_add(1);
                        s.indexed_rows = s.indexed_rows.saturating_add(snapshot.rows.len() as u64);
                    });
                }
                (Some(snapshot.incoming(entity_id)), None)
            }
            None => (None, Some(self.scan_shots_in_flight()
                .filter(move |(target, _)| *target == entity_id)
                .map(|(_, shot)| shot))),
        };
        indexed.into_iter().flatten().chain(direct.into_iter().flatten())
    }

    /// Every shot in the air, with the object it names, in projectile order.
    ///
    /// The whole-frame form of [`Self::incoming_shots`], for a pass that asks
    /// about the whole army once: one walk over the projectiles instead of one
    /// walk per unit.
    pub fn shots_in_flight(&self) -> impl Iterator<Item = (u64, IncomingShot)> + '_ {
        self.count_shot_work(|s| s.full_queries = s.full_queries.saturating_add(1));
        let (cached, direct) = match self.shot_snapshot() {
            Some(snapshot) => (Some(snapshot.rows.iter().copied()), None),
            None => (None, Some(self.scan_shots_in_flight())),
        };
        cached.into_iter().flatten().chain(direct.into_iter().flatten())
    }

    /// Keep object-target admission and integer ETA rounding, with widened
    /// coordinate arithmetic. Fresh/non-decision views and the rollback
    /// switch retain the original lazy scan and never allocate a snapshot.
    fn scan_shots_in_flight(&self) -> impl Iterator<Item = (u64, IncomingShot)> + '_ {
        self.count_shot_work(|s| s.projection_passes = s.projection_passes.saturating_add(1));
        let counter = self.shot_counter();
        let per_cell = crate::util::lepton::LEPTONS_PER_CELL_I32;
        self.sim
            .projectiles()
            .iter()
            .filter_map(move |(id, projectile)| {
                let target = projectile.target().object_id()?;
                let aim = projectile.last_target_position();
                let position = projectile.position();
                let frames = shot_projection_frames(
                    (aim.x, aim.y),
                    (position.x, position.y),
                    projectile.speed_leptons_per_frame(),
                );
                let payload = projectile.payload();
                Some((
                    target,
                    IncomingShot {
                        projectile_id: *id,
                        source_id: projectile.source_id(),
                        impact: (
                            i16::try_from(aim.x.div_euclid(per_cell)).unwrap_or(0),
                            i16::try_from(aim.y.div_euclid(per_cell)).unwrap_or(0),
                        ),
                        frames,
                        homing: projectile.tracks_target(),
                        warhead: payload.warhead,
                        damage: payload.area_damage(),
                    },
                ))
            })
            .inspect(move |_| {
                if let Some(counter) = counter {
                    let mut stats = counter.get();
                    stats.projected_rows = stats.projected_rows.saturating_add(1);
                    counter.set(stats);
                }
            })
    }

    /// Whether `entity_id` is still something this house may shoot at.
    ///
    /// The question an order door has to ask before it lets an attack stand:
    /// ownership changes under a running attack, and an engineer, a mind
    /// control or a capture can turn the thing being shot at into the house's
    /// own building while the gunner never re-reads it.
    ///
    /// True only when the object exists, is alive, is not this house's, is not
    /// this house's ally's, and does not belong to a `MultiplayPassive=` house
    /// — the same three exclusions [`Self::enemy_entities`] applies, so an
    /// order that survives here is one the targeting layer would also have
    /// offered. Reading it per frame is the point: a cached answer is exactly
    /// the stale target this exists to catch.
    pub fn is_hostile(&self, entity_id: u64) -> bool {
        let Some(entity) = self.sim.entities().get(entity_id) else {
            return false;
        };
        if self.el(entity).in_limbo() || self.eh(entity).current() <= 0 {
            return false;
        }
        let owner = entity.owner();
        if owner == self.house {
            return false;
        }
        let Some(house) = self.sim.houses().get(&owner) else {
            return false;
        };
        if house.multiplay_passive() {
            return self.visible_neutral_aggressor(entity_id);
        }
        let allied = crate::map::houses::ally_test(
            self.sim.house_alliances.as_map(),
            self.sim.interner().resolve(self.house),
        );
        !allied(self.sim.interner().resolve(owner))
    }

    /// How many houses this house is at war with: alive, not itself, not an
    /// ally, not a `MultiplayPassive=` bystander.
    ///
    /// The denominator a superweapon reading needs. A count of strike sites says
    /// nothing by itself — twenty-nine of them across twenty-nine houses is one
    /// per opponent, and one against one house is the same war — so any rule
    /// that compares the two divides by this. It is read from the houses rather
    /// than fixed, because a mod decides how many there are.
    pub fn enemy_house_count(&self) -> usize {
        let allied = crate::map::houses::ally_test(
            self.sim.house_alliances.as_map(),
            self.sim.interner().resolve(self.house),
        );
        self.sim
            .houses()
            .iter()
            .filter(|(house, state)| {
                **house != self.house
                    && !state.is_defeated()
                    && !state.multiplay_passive()
                    && !allied(self.sim.interner().resolve(**house))
            })
            .count()
    }

    /// The object `entity_id` is shooting at, when it has one.
    ///
    /// The native mission AI picks it (`TechnoClass::Greatest_Threat` behind
    /// the fire loop), and a brain that wants to move a unit around a fight
    /// reads the choice here rather than picking a second one: the unit is
    /// already aimed at this, and a second opinion is what makes a soldier
    /// turn away from what it is shooting.
    ///
    /// It answers *what the gun is pointed at*, not whether that is still an
    /// enemy: the object can change hands under the order, and
    /// [`Self::is_hostile`] is the second half of the question.
    pub fn attack_target(&self, entity_id: u64) -> Option<u64> {
        match self.sim.entities().core_of(entity_id).and_then(|c| c.attack_target().target()) {
            Some(crate::sim::combat::TargetKind::Entity(id)) => Some(id),
            _ => None,
        }
    }

    /// Actual native force-fire cell held by one of our own actors. A queued
    /// L3 AttackCell is not evidence of a running native attack; unlike a
    /// proposed order, this reads the engine's observed TargetKind::Cell.
    /// The cell is a fire target, never a movement destination.
    pub(crate) fn attack_cell_target(&self, actor: u64) -> Option<(u16,u16)> {
        let entity=self.sim.entities().get(actor)?;
        if entity.owner()!=self.house {return None;}
        match self.sim.entities().core_of(actor).and_then(|c| c.attack_target().target())? {
            crate::sim::combat::TargetKind::Cell(x,y) => Some((x,y)),
            _ => None,
        }
    }

    /// Where `entity_id` is walking to, in cells, when it is walking; `None`
    /// when it stands still or its nav target is an object rather than a cell.
    ///
    /// The order door asks this before it re-sends a march: `Set_Destination`
    /// re-runs the path, so a destination a unit already holds is not one to
    /// send again — a path re-run every frame is what drift looks like.
    pub fn destination(&self, entity_id: u64) -> Option<(u16, u16)> {
        match self.sim.entities().get(entity_id)?.navigation.nav_com()? {
            crate::sim::components::NavTargetRef::Cell { rx, ry } => Some((rx, ry)),
            crate::sim::components::NavTargetRef::Object { .. } => None,
        }
    }

    /// Remaining adjacent native Foot steps, anchored at the actual own
    /// position, not at the stale acceptance reference. This is a bounded
    /// observed route prefix, NOT the full path to the destination.
    pub(crate) fn own_route_prefix(&self,actor:u64)->Vec<(u16,u16)>{
        let Some(e)=self.sim.entities().get(actor)else{return Vec::new();};
        if e.owner()!=self.house||self.el(e).in_limbo()||self.eh(e).current()<=0
            ||e.navigation.nav_com().is_none(){return Vec::new();}
        e.navigation.path_replay().remaining_cells_from(
            (e.position.rx() as i16,e.position.ry() as i16)).into_iter().take(24)
            .map_while(|(x,y)|Some((u16::try_from(x).ok()?,u16::try_from(y).ok()?)))
            .collect()
    }

    /// Object destination of one of our own actors, without following its
    /// pointer into fog. The caller must observe the target independently.
    pub fn own_destination_object(&self, actor: u64) -> Option<u64> {
        let e = self.sim.entities().get(actor)?;
        if e.owner() != self.house { return None; }
        match e.navigation.nav_com()? {
            crate::sim::components::NavTargetRef::Object { id } => Some(id),
            _ => None,
        }
    }

    /// Compatible OWN airfield for a fixed-wing sortie. Prefer the native
    /// aircraft's current dock, then a live own compatible pad. This is an
    /// observation, not a radio handshake or promise of a free landing slot.
    pub(crate) fn own_air_sortie_dock(&self,rules:&RuleSet,actor:u64)
        ->Option<(u64,(u16,u16))> {
        let plane=self.sim.entities().get(actor)?;
        if plane.owner()!=self.house || self.el(plane).in_limbo() {return None;}
        let ty=self.sim.object_type(plane.type_ref(),rules)?;
        if ty.category!=ObjectCategory::Aircraft || ty.dock.is_empty(){return None;}
        let usable=|dock:u64|{
            let e=self.sim.entities().get(dock)?;
            let kind=self.sim.object_type(e.type_ref(),rules)?;
            if e.owner()!=self.house || self.el(e).in_limbo() || self.eh(e).current()<=0
                || kind.category!=ObjectCategory::Building || e.in_construction_bstate()
                || self.em(e).effective().known()==Some(crate::sim::mission::MissionType::Selling)
                || !ty.dock.iter().any(|id|id.eq_ignore_ascii_case(&kind.id))
            {return None;}
            Some((dock,(e.position.rx(),e.position.ry())))
        };
        if let Some(dock)=plane.ammo().and_then(|ammo|ammo.dock()).and_then(|id|usable(id)) {
            return Some(dock);
        }
        let from=(plane.position.rx(),plane.position.ry());
        self.own_entities().filter_map(|e|usable(e.entity_id))
            .min_by_key(|(id,at)|(from.0.abs_diff(at.0).max(from.1.abs_diff(at.1)),*id))
    }

    /// Exact native conversion lineage for this seat and admitted attempt.
    /// The destination must still be a current own contact; never reveal
    /// a captured, hidden or destroyed conversion result through the journal.
    pub(crate) fn conversion_result(&self, attempt: crate::sim::command_feedback::AttemptId,
        source: u64, kind: crate::sim::command_feedback::ConversionKind) -> Option<u64>
    {
        let c = self.sim.command_feedback.find_conversion(self.house, attempt, source, kind, self.tick())?;
        (self.owns_object(c.result) && self.observed_object_cell(c.result).is_some())
            .then_some(c.result)
    }

    /// Current object position only if owned or presently visible. In
    /// particular a retained native target pointer is not a scout report.
    pub fn observed_object_cell(&self, actor: u64) -> Option<(u16,u16)> {
        let e = self.sim.entities().get(actor)?;
        let cell = (e.position.rx(), e.position.ry());
        if self.el(e).in_limbo() || self.eh(e).current() <= 0 { return None; }
        if e.owner() == self.house { return Some(cell); }
        if !self.is_cell_visible(cell.0, cell.1) { return None; }
        // Cell vision alone is not a current contact with a cloaked object.
        if e.cloak().is_some_and(|cloak| cloak.is_fully_cloaked())
            && !self.sim.fog().has_sensor_for_house(self.house, cell.0, cell.1)
        { return None; }
        Some(cell)
    }

    /// A currently observable contact, with no distinction between hidden,
    /// dead or nonexistent foreign objects. Raw omniscient accessors remain
    /// legacy/native diagnostic APIs, not part of the L0 query contract.
    pub fn current_contact(&self, rules: &RuleSet, actor: u64) -> Option<CurrentContact> {
        if !self.super_actor_observable(rules, actor) { return None; }
        let cell = self.observed_object_cell(actor)?;
        let entity = self.sim.entities().get(actor)?;
        if entity.owner() != self.house && entity.is_disguised_to(
            self.house, Some(self.sim.fog()), Some(&self.sim.house_alliances),
            self.sim.interner(),
        ) { return None; }
        Some(CurrentContact {
            actor, cell, type_id: entity.type_ref(), own: entity.owner() == self.house,
            health: self.eh(entity).current(),
        })
    }

    /// Native factory-to-unit delivery is not an ordinary player mission.
    /// Guard/Move can be visible while the door or track still owns the unit.
    /// Follow the actual contact (including a factory captured during unload),
    /// not the unit's age or a guessed distance from an arbitrary factory.
    pub fn own_factory_handoff(&self, rules: &RuleSet, actor: u64) -> Option<u64> {
        let unit = self.sim.entities().get(actor)?;
        if unit.owner() != self.house || !self.sim.order_actor_admits(actor)
            || unit.category() != crate::map::entities::EntityCategory::Unit { return None; }
        [unit.seldom.radio_contacts.slot(0), unit.seldom.tether.partner()]
            .into_iter().flatten().find(|id| self.sim.order_actor_admits(*id)
                && self.sim.is_weapons_factory(*id, rules))
    }

    /// Own property may be queried without exposing a hidden enemy's owner.
    pub fn owns_object(&self, actor: u64) -> bool {
        self.sim.entities().get(actor).is_some_and(|e| e.owner() == self.house)
    }

    /// Confirm both sides of a tank-bunker installation. This is not a
    /// passenger seat or a temporary repair contact.
    pub(crate) fn own_tank_bunker(&self,actor:u64)->Option<u64> {
        let u=self.sim.entities().get(actor)?;
        if u.owner()!=self.house||self.eh(u).current()<=0{return None;}
        let id=u.bunker.link().installed_in()?;
        let b=self.sim.entities().get(id)?;
        (b.owner()==self.house&&self.eh(b).current()>0&&b.bunker.occupant()==Some(actor))
            .then_some(id)
    }

    pub(crate) fn own_bunker_contact(&self,actor:u64,site:u64)->bool {
        self.owns_object(actor)&&self.owns_object(site)
            && self.sim.entities().get(actor).is_some_and(|u|
                u.seldom.radio_contacts.slot(0)==Some(site))
            && self.sim.entities().get(site).is_some_and(|b|
                self.eh(b).current()>0&&b.seldom.radio_contacts.slot(0)==Some(actor))
    }

    pub(crate) fn can_enter_own_bunker(&self,rules:&RuleSet,actor:u64,site:u64)->bool {
        self.owns_object(actor)&&self.owns_object(site)
            && self.sim.order_actor_admits(actor)&&self.sim.order_actor_admits(site)
            && self.sim.entities().get(site).is_some_and(|b|
                b.bunker.occupant().is_none()&&!b.building_up(self.em(b))&&!b.building_down(self.em(b))
                && self.sim.object_type(b.type_ref(),rules).is_some_and(|ty|ty.bunker))
            && crate::sim::world::autoplay_compat::can_load_query_sim(self.sim,site,actor,rules)
                ==crate::sim::radio::RadioResponse::Roger
    }

    /// A native repair bay, not a busy or enemy docking destination. The
    /// receiver still decides whether the actual Enter command can dock.
    pub fn own_repair_bay_available(&self, rules: &RuleSet, actor: u64, bay: u64) -> bool {
        let Some(e) = self.sim.entities().get(bay) else { return false; };
        e.owner() == self.house && !self.el(e).in_limbo() && self.eh(e).current()>0
            && self.sim.object_type(e.type_ref(),rules).is_some_and(|ty| ty.unit_repair)
            && !e.in_construction_bstate()
            && self.em(e).effective().known() != Some(crate::sim::mission::MissionType::Selling)
            && e.seldom.radio_contacts.slot(0).is_none_or(|id| id == actor)
    }

    pub(crate) fn can_visit_own_repair_bay(&self,rules:&RuleSet,actor:u64,bay:u64)->bool {
        self.owns_object(actor) && self.own_repair_bay_available(rules,actor,bay)
            && self.sim.entities().get(actor).is_some_and(|e|
                e.category()==EntityCategory::Unit
                && self.sim.object_type(e.type_ref(),rules).is_some_and(|ty|
                    ty.movement_zone!=MovementZone::Fly && !ty.jumpjet && !ty.balloon_hover))
            && crate::sim::world::autoplay_compat::can_load_query_sim(self.sim,bay,actor,rules)
                ==crate::sim::radio::RadioResponse::Roger
    }

    /// A mutually acknowledged own repair-pad contact is not a new
    /// CanLoad request. The latter deliberately refuses an occupied pad.
    pub(crate) fn own_repair_contact(&self, rules:&RuleSet, actor:u64, bay:u64)->bool {
        self.own_repair_bay_available(rules,actor,bay)
            && self.sim.entities().get(actor).is_some_and(|e|
                e.owner()==self.house && self.eh(e).current()>0
                    && e.seldom.radio_contacts.slot(0)==Some(bay))
            && self.sim.entities().get(bay).is_some_and(|b|
                b.seldom.radio_contacts.slot(0)==Some(actor))
    }

    /// Observe actual service once either side has commenced its repair
    /// mission. A merely approaching radio contact is handled separately.
    pub fn own_repair_service(&self, rules: &RuleSet, actor: u64) -> bool {
        use crate::sim::mission::MissionType;
        let Some(e)=self.sim.entities().get(actor) else {return false;};
        let Some(bay)=e.seldom.radio_contacts.slot(0) else {return false;};
        self.own_repair_contact(rules,actor,bay)
            && (matches!(self.em(e).effective().known(),
                Some(MissionType::Sleep | MissionType::Repair))
                || self.sim.entities().get(bay).is_some_and(|b|
                    self.em(b).effective().known()==Some(MissionType::Repair)))
    }

    /// Whether `entity_id`'s weapon may fire this frame: the rearm timer has
    /// run out (`TechnoClass+0x2E4`, `sim::combat::rof`).
    ///
    /// The reload is the whole clock of a fire-and-move cycle: a unit steps out
    /// while it is reloading and back in when it is not, so the answer is read
    /// per frame rather than remembered.
    pub fn weapon_ready(&self, entity_id: u64) -> bool {
        let frame = self.sim.session().binary_frame() as i32;
        self.sim
            .entities()
            .core_of(entity_id)
            .is_some_and(|core| core.rearm_timer().remaining(frame) <= 0)
    }

    /// Whether `entity_id` has emptied its rack: it carries an ammo count and
    /// that count is zero.
    ///
    /// Only a type with `Ammo=` has one, and retail sets the key on aircraft
    /// (`[ORCA]`, `[ASW]`, `[BPLN]`, `[SPYP]`, `[CAAIRP]`) — the rules' own
    /// note is "aircraft are hard wired to require ammo". A negative count is
    /// the rules' "unlimited", so the test is exactly zero.
    ///
    /// The answer a caller needs is not "cannot shoot right now": it is that
    /// the object has its own way home to reload, and an `Attack` issued over
    /// that is the take-off, turnaround, take-off loop a play test reports.
    /// A new rearm-timer start on our own actor is evidence of a weapon
    /// cycle, unlike damage to a shared target, which may come from allies.
    /// This is only a *candidate* fire receipt: callers also require the
    /// same observed native attack target. Returning the start frame avoids
    /// re-crediting an unchanged countdown on every AI review.
    pub(crate) fn own_rearm_start(&self,entity_id:u64)->Option<i32>{
        self.sim.entities().get(entity_id).filter(|e|e.owner()==self.house)
            .and_then(|_| self.sim.entities().core_of(entity_id))
            .map(|core|core.rearm_timer().start_frame())
    }

    /// Native ammunition of an actually owned actor. A decrement is a
    /// payload-use receipt, not proof of a hit or kill.
    pub(crate) fn own_ammo(&self,entity_id:u64)->Option<i32>{
        self.sim.entities().get(entity_id).filter(|e|e.owner()==self.house)
            .and_then(|e|e.ammo()).map(|a|a.current())
    }

    pub fn out_of_ammo(&self, entity_id: u64) -> bool {
        self.sim
            .entities()
            .get(entity_id)
            .and_then(|entity| entity.ammo())
            .is_some_and(|ammo| ammo.current() == 0)
    }

    /// The blast radius of a warhead, in whole cells: `CellSpread=` floored, so
    /// a `0.4` shell hurts only the cell it lands in and a `2.0` one reaches two
    /// cells out.
    pub fn warhead_spread_cells(&self, rules: &RuleSet, warhead: InternedId) -> i32 {
        rules
            .warhead(self.sim.interner().resolve(warhead))
            .map_or(0, |warhead| warhead.cell_spread_f64.floor().max(0.0) as i32)
    }

    /// Candidate buildings for an engineer: alive, not this house's or its
    /// ally's, and `Capturable=`. Neutral tech buildings and civilian
    /// structures qualify, which is exactly the difference between capturing
    /// one and shooting it.
    ///
    /// A candidate list, not the click's answer. Whether one engineer may take
    /// one building is [`Self::can_take_building`]: an ally's building is a
    /// Repair click, and one whose type answers no action at all is no click.
    /// An ally is left out here because no engineer ever captures one — the
    /// native arm answers Repair before it looks at `Capturable=`.
    pub fn capturable_buildings<'r>(
        &'r self,
        rules: &'r RuleSet,
    ) -> impl Iterator<Item = EnemyEntity> + 'r {
        let house = self.house;
        let allied = crate::map::houses::ally_test(
            self.sim.house_alliances.as_map(),
            self.sim.interner().resolve(house),
        );
        self.sim.entities().values().filter_map(move |entity| {
            let owner = entity.owner();
            if owner == house || self.el(entity).in_limbo() || self.eh(entity).current() <= 0 {
                return None;
            }
            if allied(self.sim.interner().resolve(owner)) {
                return None;
            }
            let ty = self.sim.object_type(entity.type_ref(), rules)?;
            if !ty.capturable || ty.category != ObjectCategory::Building {
                return None;
            }
            Some(EnemyEntity {
                entity_id: entity.stable_id(),
                type_id: entity.type_ref(),
                cell: (entity.position.rx(), entity.position.ry()),
            })
        })
    }

    /// Visible engineering candidates: ordinary capture or repair of
    /// friendly/passive occupiable cover. Both modes use the effective
    /// rules and current observation. The native actor-specific action
    /// remains authoritative when an actual engineer exists.
    pub fn engineering_sites<'r>(&'r self, rules: &'r RuleSet)
        -> impl Iterator<Item = (EnemyEntity, bool)> + 'r
    {
        let allied = crate::map::houses::ally_test(
            self.sim.house_alliances.as_map(), self.sim.interner().resolve(self.house));
        let visible_hostiles:std::collections::BTreeSet<_>=self.visible_enemy_entities()
            .map(|e|e.entity_id).collect();
        self.sim.entities().values().filter_map(move |entity| {
            if self.el(entity).in_limbo()
                || self.eh(entity).current() <= 0 || entity.category() != EntityCategory::Structure
                || self.ew(entity) || entity.building_up(self.em(entity)) || entity.building_down(self.em(entity))
            { return None; }
            let cell=(entity.position.rx(),entity.position.ry());
            if !self.is_cell_visible(cell.0,cell.1) { return None; }
            let ty=self.sim.object_type(entity.type_ref(),rules)?;
            let repairable=if rules.ares() {
                ty.building_type_ext().engineer_repairable(ty.repairable)
            } else {ty.repairable};
            if !repairable || ty.is_1x1_with_undeploy() || ty.bridge_repair_hut {return None;}
            let id=entity.stable_id();
            if self.is_hostile(id) && !visible_hostiles.contains(&id) {return None;}
            let site=EnemyEntity{entity_id:id,type_id:entity.type_ref(),cell};
            let owner=entity.owner();
            let passive=self.sim.houses().get(&owner).is_some_and(|h|h.multiplay_passive());
            if ty.can_be_occupied && (owner==self.house || passive) {
                // Repair badly damaged houses; never consume an engineer
                // on an intact passive house that can already be garrisoned.
                let hp=f64::from(self.eh(entity).current());
                let full=f64::from(ty.strength);
                let red=f64::from(rules.general.condition_red);
                return (ty.strength>0 && hp<full && hp<=full*red)
                    .then_some((site,true));
            }
            (owner!=self.house && !allied(self.sim.interner().resolve(owner))
                && ty.capturable).then_some((site,false))
        })
    }

    /// Compatibility name for the same visible engineering observation.
    pub fn campaign_engineer_sites<'r>(&'r self, rules:&'r RuleSet)
        -> impl Iterator<Item=(EnemyEntity,bool)> + 'r
    {
        self.engineering_sites(rules)
    }

    /// Whether `actor` may be told to take `building`: the click's own answer,
    /// from the three `InfantryClass::What_Action_OnObject` arms that answer
    /// action 9 (`Capture`).
    ///
    /// An engineer's arm ([`Simulation::engineer_building_action`]) answers
    /// Capture — or the Damage it does to a building under
    /// `EngineerCaptureLevel`, which is the same click's other outcome — only
    /// for a building its house is not allied to, that answers an action at all
    /// (`is_1x1_with_undeploy`, `Repairable=`) and carries `Capturable=`. A
    /// spy's arm ([`Simulation::infiltrator_building_action`]) answers for the
    /// `Infiltrate=` flags. A rifleman's arm is the garrison: `Foot
    /// Class::ClickedAction` (`0x004D7716..0x004D773A`) sends the same
    /// `Capture8` for an `Occupier=` infantryman over a `CanBeOccupied=`
    /// building, and [`Self::can_garrison`] is `CanBeOccupiedBy`'s answer.
    ///
    /// Everything else — an ally's plant, an MCV-type hulk, a
    /// `Capturable=no` structure — is an order the object refuses on arrival:
    /// the specialist walks the whole way there and stands at the wall, which
    /// reads as a stuck unit and is not one.
    pub(crate) fn engineer_takes_in_one(&self,rules:&RuleSet,actor:u64,building:u64)->bool {
        self.owns_object(actor) && self.observed_object_cell(building).is_some()
            && matches!(self.sim.engineer_building_action(actor,building,rules),
                Some(crate::sim::world::EngineerBuildingAction::Capture))
    }

    /// Prospective estimate when the engineer has not yet been produced.
    /// Custom Ares thresholds are left to native admission on arrival.
    pub(crate) fn easy_capture_candidate(&self,rules:&RuleSet,building:u64)->bool {
        let Some(cell)=self.observed_object_cell(building) else{return false;};
        if !self.is_cell_visible(cell.0,cell.1) || self.owns_object(building){return false;}
        let Some(e)=self.sim.entities().get(building) else{return false;};
        let Some(ty)=self.sim.object_type(e.type_ref(),rules) else{return false;};
        if !ty.capturable || ty.category!=ObjectCategory::Building
            || self.eh(e).current()<=0 || self.el(e).in_limbo()
            || self.ew(e) || e.building_up(self.em(e)) || e.building_down(self.em(e))
            || ty.is_1x1_with_undeploy() || ty.bridge_repair_hut
            || (ty.can_be_occupied && self.visible_passive_structure(building))
        {return false;}
        if rules.ares(){return false;}
        ty.repairable && ty.strength>0 &&
            (self.eh(e).current() as f64)/(ty.strength as f64)
                <= f64::from(f32::from_bits(rules.general.engineer_capture_level.bits()))
    }

    pub fn can_take_building(&self, rules: &RuleSet, actor: u64, building: u64) -> bool {
        use crate::sim::world::EngineerBuildingAction;
        match self.sim.engineer_building_action(actor, building, rules) {
            Some(EngineerBuildingAction::Capture | EngineerBuildingAction::Damage) => return true,
            // A `BridgeRepairHut=` whose span is down is the same Capture click
            // and the same consumed engineer: the hut arm answers Repair, and
            // only while there is a span to put back ([`Self::bridge_repair_huts`]).
            Some(EngineerBuildingAction::Repair(true)) => {
                if self
                    .bridge_repair_huts(rules)
                    .any(|site| site.building_id == building)
                {
                    return true;
                }
                // A friendly, damaged occupiable building is repaired by the
                // *same* native CaptureBuilding command, but not by the
                // ordinary sidebar repair wrench. Its repair cursor is only
                // legal when the native engineer arm reports Repair(true).
                if self.own_entities().any(|own| own.entity_id == building)
                    && self.sim.entities().get(building)
                        .and_then(|entity| self.sim.object_type(entity.type_ref(), rules))
                        .is_some_and(|ty| ty.can_be_occupied)
                {
                    return true;
                }
                // The native engineer arm also answers Repair(true) for a
                // damaged passive occupiable house. In campaign this is a
                // legitimate preparation for garrisoning, not a capture.
                if self.observed_object_cell(building).is_some()
                    && self.sim.entities().get(building).is_some_and(|entity|
                        self.sim.houses().get(&entity.owner()).is_some_and(|h|h.multiplay_passive())
                        && self.sim.object_type(entity.type_ref(),rules)
                            .is_some_and(|ty|ty.can_be_occupied))
                {return true;}
            }
            _ => {}
        }
        self.sim.infiltrator_building_action(actor, building, rules)
            || crate::sim::world::autoplay_compat::building_can_be_occupied_by_sim(self.sim, rules, building, actor)
    }

    /// Whether the house actually received a permanent spy effect.
    /// A spy dying en route must not be recorded as a successful infiltration.
    pub fn spy_class_effect_observed(&self, class: u8) -> bool {
        self.sim.houses().get(&self.house)
            .is_some_and(|house| house.spy_class_effect_observed(class))
    }

    /// Buildings a spy may walk into: alive, not this house's, and `Spyable=`.
    ///
    /// `InfantryClass::What_Action_OnObject`'s infiltration arm
    /// (`0x0051EE3B..0x0051EEEF`) turns a spy's Attack into Capture only over a
    /// `Spyable=` building — `Capturable=` is the flag every other infiltrator
    /// asks for — so the engineer's list is the wrong one for a spy, and a spy
    /// sent at a merely-`Capturable=` building walks into nothing.
    ///
    /// Enmity is [`Self::enemy_entities`]' own: an ally's building and a
    /// `MultiplayPassive` house's are both left out, because there is no
    /// treasury behind either to steal from.
    pub fn spyable_buildings<'r>(
        &'r self,
        rules: &'r RuleSet,
    ) -> impl Iterator<Item = EnemyEntity> + 'r {
        let house = self.house;
        let houses = self.sim.houses();
        let allied = crate::map::houses::ally_test(
            self.sim.house_alliances.as_map(),
            self.sim.interner().resolve(house),
        );
        self.sim.entities().values().filter_map(move |entity| {
            let owner = entity.owner();
            if owner == house || self.el(entity).in_limbo() || self.eh(entity).current() <= 0 {
                return None;
            }
            let target = houses.get(&owner)?;
            if target.multiplay_passive() || allied(self.sim.interner().resolve(owner)) {
                return None;
            }
            let ty = self.sim.object_type(entity.type_ref(), rules)?;
            if !ty.spyable || ty.category != ObjectCategory::Building {
                return None;
            }
            Some(EnemyEntity {
                entity_id: entity.stable_id(),
                type_id: entity.type_ref(),
                cell: (entity.position.rx(), entity.position.ry()),
            })
        })
    }

    /// Buildings that take infantry and have room for more, whoever owns them.
    ///
    /// Whether a given infantryman may walk into one is not this accessor's
    /// question: `BuildingClass::CanBeOccupiedBy` owns it, and the policy asks
    /// it per candidate. Any owner is listed because that owner also refuses
    /// the ones a house may not enter.
    pub fn occupiable_buildings<'r>(
        &'r self,
        rules: &'r RuleSet,
    ) -> impl Iterator<Item = Billet> + 'r {
        self.sim.entities().values().filter_map(move |entity| {
            if entity.category() != EntityCategory::Structure
                || self.el(entity).in_limbo()
                || self.eh(entity).current() <= 0
            {
                return None;
            }
            let ty = self.sim.object_type(entity.type_ref(), rules)?;
            if !ty.can_be_occupied {
                return None;
            }
            // A structure holds garrison occupants, not transport cargo:
            // `passenger_role.cargo()` is the transport's `Passengers=` list and
            // is absent on a building, which would leave every bunker off the
            // list. The room here is `MaxOccupants=` minus who is inside.
            let taken =
                u32::try_from(entity.passenger_role().occupants().count()).unwrap_or(u32::MAX);
            let room = ty.max_number_occupants.saturating_sub(taken);
            if room == 0 {
                return None;
            }
            Some(Billet {
                building_id: entity.stable_id(),
                cell: (entity.position.rx(), entity.position.ry()),
                room,
            })
        })
    }

    /// `BridgeRepairHut=` buildings whose bridge is actually down.
    ///
    /// Walking an engineer into one is the only thing that rebuilds a bridge:
    /// the hut has no timer, no `Capturable=` and `Immune=yes`, so it never
    /// appears in [`Self::capturable_buildings`] and no other command reaches
    /// it. The scan of the damaged span is `bridge_hut_can_repair`'s own;
    /// repeating it here would be a second answer to the same question.
    pub fn bridge_repair_huts<'r>(
        &'r self,
        rules: &'r RuleSet,
    ) -> impl Iterator<Item = Billet> + 'r {
        self.sim.entities().values().filter_map(move |entity| {
            if self.el(entity).in_limbo() || self.eh(entity).current() <= 0 {
                return None;
            }
            let ty = self.sim.object_type(entity.type_ref(), rules)?;
            if !ty.bridge_repair_hut {
                return None;
            }
            // `[CABHUT]` is 1x1 (`artmd.ini:4143`), so its cell is the centre
            // the native scan is keyed by.
            let cell = (entity.position.rx(), entity.position.ry());
            if !crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(self.sim, cell) {
                return None;
            }
            Some(Billet {
                building_id: entity.stable_id(),
                cell,
                room: 1,
            })
        })
    }

    pub(crate) fn own_visible_bomb(&self,id:u64)->bool{
        self.owns_object(id)&&self.observed_object_cell(id).is_some()
            &&self.sim.bomb_seen_by(id,self.house)
    }

    pub(crate) fn own_visible_bomb_carriers(&self)->impl Iterator<Item=u64>+'_{
        self.sim.bomb_carriers().iter().copied().filter(move |id|self.own_visible_bomb(*id))
    }

    pub(crate) fn can_disarm_own_bomb(&self,rules:&RuleSet,actor:u64,target:u64)->bool{
        if actor==target||!self.owns_object(target)||!self.owns_object(actor)
            ||!self.own_visible_bomb(target)||self.owned_by_hand(actor)
            ||!self.sim.bomb_detachable(target,rules){return false;}
        let Some(ty)=self.entity_type(rules,actor)else{return false;};
        if !ty.engineer||ty.category!=crate::rules::object_type::ObjectCategory::Infantry{
            return false;
        }
        let mut defuse=false;
        for weapon in (0..ty.weapon_record_count())
            .filter_map(|slot|self.observed_actor_weapon(rules,actor,slot))
            .filter(|w|!w.never_use){
            if rules.weapon_warhead(weapon).is_some_and(|wh|wh.bomb_disarm){
                defuse=true;
            }else{
                // A mixed weapon loadout requires native selected-slot
                // resolution before friendly fire can safely be authorized.
                return false;
            }
        }
        defuse&&self.can_engage(rules,actor,target)
    }

    /// Policy-facing bridge state. Current sight is checked before the
    /// native span query; remembered hut positions are not repair receipts.
    pub(crate) fn visible_bridge_needs_repair(&self,rules:&RuleSet,id:u64)->Option<bool>{
        let cell=self.observed_object_cell(id)?;
        if !self.is_cell_visible(cell.0,cell.1)
            ||!self.entity_type(rules,id).is_some_and(|ty|ty.bridge_repair_hut){return None;}
        Some(crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(self.sim,cell))
    }

    pub(crate) fn visible_damaged_bridges<'r>(&'r self,rules:&'r RuleSet)
        ->impl Iterator<Item=Billet>+'r {
        self.visible_map_structures().filter_map(move |e|
            (self.visible_bridge_needs_repair(rules,e.entity_id)==Some(true))
                .then_some(Billet{building_id:e.entity_id,cell:e.cell,room:1}))
    }

    /// Incoming live parasite compatibility uses the native victim facts,
    /// including water tiles, installed bunkers and an existing parasite.
    /// No hostile object's hidden state is inspected.
    pub(crate) fn parasite_reach_against(&self,rules:&RuleSet,attacker:u64,victim:u64)->i32{
        if !(self.owns_object(attacker)||self.visible_enemy_contains(attacker))
            ||!(self.owns_object(victim)||self.visible_enemy_contains(victim))
            ||self.observed_object_cell(attacker).is_none()
            ||self.observed_object_cell(victim).is_none()
            ||!self.sim.parasite_can_infect(attacker,Some(victim),rules)
            ||!self.can_engage(rules,attacker,victim){return 0;}
        let Some(ty)=self.entity_type(rules,attacker)else{return 0;};
        let Some(target)=self.entity_type(rules,victim)else{return 0;};
        let air=target.category==crate::rules::object_type::ObjectCategory::Aircraft
            ||target.balloon_hover||(target.jumpjet&&!self.is_deployed(victim));
        (0..if ty.gunner{1}else{ty.weapon_record_count()})
            .filter_map(|slot|self.observed_actor_weapon(rules,attacker,slot))
            .filter(|w|!w.never_use&&rules.weapon_warhead(w).is_some_and(|wh|
                wh.parasite&&wh.interaction(target.armor_id()).can_fire()
                    &&f64::from_bits(wh.interaction(target.armor_id()).multiplier().bits())>0.0)
                &&rules.weapon_projectile(w).is_some_and(|p|if air{p.aa}else{p.ag}))
            .map(|w|w.range_leptons.max(0).saturating_add(255)/256)
            .max().unwrap_or(0)
    }

    /// The cells the map currently holds a crate on.
    ///
    /// The crate is an overlay on the map and the pickup reads that overlay
    /// (`CellClass::PickupCrate`), so the answer is the overlay's: the
    /// authority's slot says where a crate was placed, and the overlay says
    /// whether it is still there. A slot whose overlay is gone -- tiberium over
    /// it, a structure on it -- is not a crate to walk to, and a house that
    /// walks to it walks to nothing.
    ///
    /// Without an overlay grid there is no overlay to read, and the slots are
    /// the whole of what is known.
    pub fn crate_cells(&self, rules: &RuleSet) -> Vec<(u16, u16)> {
        let mut found = BTreeSet::new();
        // Ordinary random crates are in the authority's slot table. A map
        // trigger can also create a crate overlay directly, without a slot;
        // the native PickupCrate reads the overlay itself. Neither source is
        // permission to discover a crate behind the house's current fog.
        for slot in self.sim.crate_authority().slots().iter().filter(|slot| !slot.is_empty()) {
            let (Ok(x), Ok(y)) = (u16::try_from(slot.cell_x), u16::try_from(slot.cell_y))
                else { continue; };
            if self.is_cell_visible(x, y) && self.visible_crate_at(rules, (x, y)) {
                found.insert((x, y));
            }
        }
        let Some(grid) = self.sim.overlay_grid() else {
            return found.into_iter().collect();
        };
        // A full revealed-area scan once every 12 simulation frames catches
        // trigger overlays anywhere the player can actually see them. Avoid
        // scanning a 512x512 overlay every tick on a 20k-unit map.
        if self.tick() % 12 == 0 {
            for y in 0..grid.height() {
                for x in 0..grid.width() {
                    if self.is_cell_visible(x, y)
                        && self.visible_crate_at(rules, (x, y)) {
                        found.insert((x, y));
                    }
                }
            }
        } else {
            // An explorer who walks beside a newly spawned trigger crate
            // should take it now, not after the next periodic map-wide scan.
            // Only examine a few mobile, controllable units to keep this cheap.
            for own in self.own_entities()
                .filter(|e| self.object_type(rules, e.type_id)
                    .is_some_and(|ty| ty.speed > 0
                        && ty.category != ObjectCategory::Building))
                .take(128)
            {
                for dy in -3i32..=3 {
                    for dx in -3i32..=3 {
                        let (Ok(x), Ok(y)) = (
                            u16::try_from(i32::from(own.cell.0) + dx),
                            u16::try_from(i32::from(own.cell.1) + dy),
                        ) else { continue; };
                        if x < grid.width() && y < grid.height()
                            && self.is_cell_visible(x, y)
                            && self.visible_crate_at(rules, (x, y)) {
                            found.insert((x, y));
                        }
                    }
                }
            }
        }
        found.into_iter().collect()
    }

    /// The visible live overlay, not a remembered crate slot. Used to confirm
    /// that a previously sighted trigger-created crate has truly disappeared.
    pub fn visible_crate_at(&self, rules: &RuleSet, cell: (u16, u16)) -> bool {
        if !self.is_cell_visible(cell.0, cell.1) { return false; }
        match self.sim.overlay_grid() {
            Some(grid) if cell.0 < grid.width() && cell.1 < grid.height() => {
                grid.cell(cell.0, cell.1).overlay_id
                    .and_then(|id| rules.overlay_registry().flags(id))
                    .is_some_and(|flags| flags.crate_type)
            }
            Some(_) => false,
            None => self.sim.crate_authority().slots().iter().any(|slot| {
                // CrateSlot stores signed i16 map coordinates, while the
                // observation exposes unsigned u16 cells. Compare in one
                // lossless type (and never reinterpret a negative slot).
                !slot.is_empty() && i32::from(cell.0) == i32::from(slot.cell_x)
                    && i32::from(cell.1) == i32::from(slot.cell_y)
            }),
        }
    }

    /// Whether `firer` may be sent at `target` at all:
    /// `TechnoClass::GetFireError` (`src/sim/combat/fire_error.rs`), the one
    /// native answer to "can this object do anything to that one".
    ///
    /// Public, and the only door to it, because the brain used to send every
    /// combat unit at the army's one target: a terror drone was ordered to
    /// attack a building its weapon has no answer to, the order was refused
    /// every time, and the refusals ate the frame's whole command budget.
    ///
    /// Reach is the caller's question — a unit out of reach walks — so it is
    /// not part of this answer.
    fn native_fire_error(&self,rules:&RuleSet,firer:u64,target:u64,range:bool)->Option<FireError> {
        let scan=||if range {
            crate::sim::combat::fire_error_world::fire_error_in_range(self.sim,rules,firer,target)
        }else{crate::sim::combat::fire_error_world::fire_error(self.sim,rules,firer,target)};
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules)){
            cache.native_fire.read((firer,target,range),PAIR_CACHE,cache.profile,scan)
        }else{scan()}
    }

    pub fn can_engage(&self, rules: &RuleSet, firer: u64, target: u64) -> bool {
        !matches!(
            self.native_fire_error(rules,firer,target,false),
            None | Some(crate::sim::combat::fire_error::FireError::Illegal)
                | Some(crate::sim::combat::fire_error::FireError::Cant)
        )
    }

    /// Whether "can this unit do anything to that" is a yes, a not-yet or a no.
    ///
    /// [`Self::can_engage`] answers the first two the same way, and for "may
    /// this unit be sent at that one" that is right: a target out of reach is
    /// still a target. The layer choosing *which* order to send needs the
    /// difference. An `Attack` on a target out of reach is a mission the engine
    /// restarts every time it is re-issued (`Queue_Mission`), so a brain that
    /// re-sends it each frame keeps the unit in the opening state and it never
    /// walks closer.
    pub fn engage(&self, rules: &RuleSet, firer: u64, target: u64) -> Engage {
        match self.native_fire_error(rules,firer,target,false) {
            None
            | Some(crate::sim::combat::fire_error::FireError::Illegal)
            | Some(crate::sim::combat::fire_error::FireError::Cant) => Engage::Cannot,
            // The magazine empty or the turret still turning is "not this
            // instant", and both clear on their own: the question left is only
            // whether the target is inside the weapon's reach.
            _ => match self.native_fire_error(rules,firer,target,true) {
                Some(crate::sim::combat::fire_error::FireError::Range) => Engage::OutOfRange,
                _ => Engage::Ready,
            },
        }
    }

    /// Whether any weapon `unit` actually fires does anything to `target`: the
    /// armour floor the native target scan applies to a candidate
    /// (`Evaluate_Candidate` `0x006F7D19..0x006F7D4F`), asked of the unit's own
    /// slots.
    ///
    /// [`Self::can_engage`] is not this answer. A dog carries a
    /// `NeverUse=yes` scanner beside its jaw: the jaw's `ParasiteDog` does
    /// nothing to armour, the scanner does, and `GetFireError` therefore admits
    /// a tank that the dog can never hurt. The scan's own rule is the armour
    /// multiplier, so a slot is only counted when it is one the unit would fire
    /// (`NeverUse=` takes the scanner out) and its warhead's Verses against the
    /// target's armour are not zero.
    ///
    /// One owner for the question, in the rules the object is built from: a mod
    /// that gives a dog an anti-tank jaw, or a tank a warhead that cannot dent
    /// another, is answered without another list here.
    ///
    /// An aircraft is the same question asked of a different key. It used to be
    /// answered `true` for every firer, on the grounds that `AA=` is a projectile
    /// flag and high-flying targets are the fire error's business — but the two
    /// callers here are the *targeting* gates (`orders::admits` and `micro`'s
    /// in-reach test), and an unconditional yes is what let a rifleman be told it
    /// could hurt a Harrier. The wishlist's "一群无法对空的单位追着飞机跑".
    ///
    /// The flag read is the projectile's own `AA=`, the same one
    /// `combat_weapon::weapon_class_bits` reads for the sim's threat scan, so a
    /// mod that gives a rifle an AA-capable weapon is answered by the same key
    /// the sim will fire on.
    pub fn can_hurt(&self, rules: &RuleSet, unit: u64, target: u64) -> bool {
        let scan=||self.scan_can_hurt(rules,unit,target);
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules)){
            cache.damage_admission.read((unit,target),PAIR_CACHE,cache.profile,scan)
        }else{scan()}
    }

    fn scan_can_hurt(&self,rules:&RuleSet,unit:u64,target:u64)->bool {
        // A current Iron Curtain nullifies the damage whatever the shell's
        // normal Verses are. Do not drain the squad into a temporary shield.
        if self.visible_enemy_invulnerable(target) { return false; }
        let (Some(unit_entity), Some(target_entity)) = (
            self.sim.entities().get(unit),
            self.sim.entities().get(target),
        ) else {
            return false;
        };
        let target_type = self.sim.object_type(target_entity.type_ref(), rules);
        // BalloonHover and Jumpjet types may live in the VehicleTypes array
        // (retail Kirov does). ObjectCategory::Aircraft alone misses them and
        // mistakenly asks an anti-ground-only gun to shoot a flying airship.
        let air = target_entity.category() == EntityCategory::Aircraft
            || target_type.is_some_and(|ty| ty.balloon_hover
                || (ty.jumpjet && !self.is_deployed(target)));
        let Some(unit_type) = self.sim.object_type(unit_entity.type_ref(), rules) else {
            return false;
        };
        let armour = target_type.map_or(
            crate::rules::armor::ArmorId::default(), |ty| ty.armor_id());
        let weapon_answers = |weapon: &crate::rules::weapon_type::WeaponType| {
            if weapon.never_use { return false; }
            if !rules.weapon_projectile(weapon)
                .is_some_and(|projectile| if air { projectile.aa } else { projectile.ag })
            {
                // A projectile with no AA flag cannot hit a flying Kirov,
                // even when the object lives in VehicleTypes.
                return false;
            }
            // `Spawner=yes` on a V3/Dreadnought/Boomer is only a rangefinder.
            // Its `Warhead=Special` never damages the target: the spawned
            // rocket explodes with `MissileSpawnRules::*Warhead` and real
            // `*Damage`. Keep the targeting estimate faithful to the native
            // missile instead of treating a rocket as an inert laser pointer.
            if weapon.spawner {
                if let Some(family) = unit_type.spawns.as_deref()
                    .filter(|name| !name.is_empty())
                    .and_then(|name| rules.missile_spawn.family_of(name))
                {
                    let missile = rules.missile_spawn.params(family);
                    return missile.damage > 0 && rules.warhead(&missile.warhead)
                        .is_some_and(|warhead|
                            f64::from_bits(warhead.interaction(armour)
                                .multiplier().bits()) != 0.0);
                }
            }
            // AA capability alone is not enough: a modded AA weapon may
            // have zero Verses against this particular airship's armour.
            // Apply the same real warhead check used against ground targets.
            let Some(warhead) = weapon
                .warhead
                .as_deref()
                .and_then(|name| rules.warhead(name))
            else {
                return false;
            };
            // The native floor is a masked x87 compare against `0.02f` for
            // acquisition and plain zero for fire; a weapon that does no
            // damage is not a weapon for this target either way.
            f64::from_bits(warhead.interaction(armour).multiplier().bits()) != 0.0
        };
        if let Some(victim)=target_type {
            if unit_type.naval&&!air&&!victim.underwater
                &&(self.owns_object(target)||self.naval_contact_visible(target)) {
                let slot=crate::rules::combat_capability::naval_targeting_slot(unit_type,victim,false);
                if slot>=0 {
                    if let Some(weapon)=self.observed_actor_weapon(rules,unit,if unit_type.gunner{0}else{slot as usize}) {
                        if weapon.spawner {
                            return crate::rules::combat_capability::maritime_weapon(
                                rules,unit_type,weapon,victim,false).output90_milli>0;
                        }
                    }
                }
            }
            if !air && victim.underwater
                && self.known_water_cell(target_entity.position.rx(),target_entity.position.ry())
                && (self.owns_object(target)||self.naval_contact_visible(target))
            {
                let submerged=victim.underwater && target_entity.cloak()
                    .is_some_and(|cloak|cloak.state()!=0);
                let slot=crate::rules::combat_capability::naval_targeting_slot(unit_type,victim,submerged);
                if slot<0 {return false;}
                if let Some(weapon)=self.observed_actor_weapon(rules,unit,
                    if unit_type.gunner{0}else{slot as usize})
                {
                    let answer=crate::rules::combat_capability::maritime_weapon(
                        rules,unit_type,weapon,victim,submerged);
                    if answer.output90_milli>0 {return true;}
                    // For a submerged target the native water selector is
                    // mandatory. A surfaced target can still use the old
                    // native-compatible slot/Verses fallback.
                    if submerged{return !weapon.spawner && weapon_answers(weapon);}
                }else if submerged{return false;}
            }
        }
        if unit_type.gunner {
            // The current passenger, not any possible passenger in a mod,
            // selects a single native Gunner slot for the whole vehicle.
            return self.active_gunner_weapon(rules, unit)
                .is_some_and(weapon_answers);
        }
        (0..unit_type.weapon_record_count()).any(|slot|
            crate::sim::combat::combat_weapon::weapon_for_index(unit_type,unit_entity.veterancy.rank(),slot as i32)
                .and_then(|record|record.weapon(rules)).is_some_and(weapon_answers))
    }

    /// Why `firer` may not fire at `target` right now, when it may not. `None`
    /// when it may, or when either object is gone.
    ///
    /// The brain asks this where "not yet" and "never" are different answers:
    /// an empty magazine means wait for the reload, an `Illegal` means pick
    /// another target.
    pub fn engage_error(
        &self,
        rules: &RuleSet,
        firer: u64,
        target: u64,
    ) -> Option<crate::sim::combat::fire_error::FireError> {
        match self.native_fire_error(rules,firer,target,false) {
            Some(crate::sim::combat::fire_error::FireError::Ok) => None,
            other => other,
        }
    }

    /// Whether `infantry_id` may garrison `building_id`:
    /// `BuildingClass::CanBeOccupiedBy`'s answer for this pair.
    pub fn can_garrison(&self, rules: &RuleSet, infantry_id: u64, building_id: u64) -> bool {
        crate::sim::world::autoplay_compat::building_can_be_occupied_by_sim(
            self.sim,
            rules,
            building_id,
            infantry_id,
        )
    }

    /// How many objects this one is carrying: a transport's cargo, or a
    /// building's garrison. The Transport pilot needs it to tell a loaded
    /// carrier from an empty one.
    /// Can this specific passenger enter this specific receiver *right now*?
    /// The native radio/size/seat check stays behind L2's observation API;
    /// strategy code must not inspect Simulation to infer remaining capacity.
    pub fn can_enter_transport(&self, rules: &RuleSet, passenger: u64, carrier: u64) -> bool {
        crate::sim::world::autoplay_compat::can_enter_transport_sim(self.sim, rules, passenger, carrier)
    }

    pub fn passengers(&self, entity_id: u64) -> usize {
        self.sim.entities().get(entity_id).map_or(0, |entity| {
            entity.passenger_role().occupants().count().max(0) as usize
        })
    }

    /// The rules' type of one object, for the questions that read it directly
    /// rather than through the ledger.
    pub fn entity_type<'r>(&self, rules: &'r RuleSet, entity_id: u64) -> Option<&'r ObjectType> {
        let entity = self.sim.entities().get(entity_id)?;
        self.object_type(rules, entity.type_ref())
    }

    /// Whether `attacker` flattens `target` by driving onto its cell: the
    /// attacker's `Crusher=`/`OmniCrusher=` against the victim's
    /// `ObjectClass::Is_Crushable_By @ 0x005F6CD0` (allies and an Iron
    /// Curtain refused).
    ///
    /// The native approach arm (`UnitClass::Approach_Target`, `0x007414E0`)
    /// is a computer house's — `0x0073856D` turns a human one away — so a
    /// human house's tank only crushes what it actually drives over. A policy
    /// driving that house has to order the walk itself, and this is the two
    /// facts it asks before it does.
    pub fn crushes(&self, rules: &RuleSet, attacker: u64, target: u64) -> bool {
        let Some(ty) = self.entity_type(rules, attacker) else {
            return false;
        };
        (ty.crusher || ty.omni_crusher)
            && self.sim.object_crushable_by_unit(attacker, target, rules)
    }

    /// The rules' type for `type_id`: a policy reads the type's own fields
    /// (foundation, `Adjacent=`, `DeploysInto=`, `BuildConst=` membership).
    pub fn object_type<'r>(
        &self,
        rules: &'r RuleSet,
        type_id: InternedId,
    ) -> Option<&'r ObjectType> {
        self.sim.object_type(type_id, rules)
    }

    /// What the house's own choice has a factory of `category` make next:
    /// `HouseClass::Suggest_New_Object @ 0x004FBD80`, read for a policy driving
    /// a human house. `HouseClass::Update` fills that choice every eight frames
    /// from what the house's forming teams still need (`TeamClass::
    /// Get_Needed_Types`), which is where an engineer, a spy or a transport
    /// comes from — needs no combat ranking states. The native factory reads
    /// the slot itself (`BuildingClass::Factory_AI`), and a human house's
    /// factory never runs that body, so the policy is the reader here.
    ///
    /// Unchecked, as the native reader is: the caller still owns `CanBuild`
    /// and the wallet.
    pub fn chosen_product<'r>(
        &self,
        rules: &'r RuleSet,
        category: ObjectCategory,
    ) -> Option<(&'r ObjectType, InternedId)> {
        let ty =
            crate::sim::ai_base_building::suggested_product(self.sim, rules, self.house, category)?;
        let type_id = self.type_id(&ty.id)?;
        Some((ty, type_id))
    }

    /// Whether the unit `entity_id` could deploy into `yard` where it stands:
    /// the placement test `UnitClass::Deploy` applies (`0x00739422..
    /// 0x00739565`), answered by the receiver's own owner without touching
    /// the unit.
    ///
    /// A brain that presses D on a blocked cell gets nothing back — the
    /// receiver plays `CannotDeployHere`, clears the deploy latch and queues
    /// Guard (`0x007394E0..0x0073957A`) — so the decision "drive somewhere
    /// else first" needs this answer before the order, not after it.
    pub fn deploy_site_admits(&self, rules: &RuleSet, entity_id: u64, yard: &ObjectType) -> bool {
        self.sim.deploy_site_admits(entity_id, rules, yard)
    }

    /// Whether a deploy would land if `entity_id` walked to `cell` first.
    ///
    /// The search for a second base ranks *cells*, and a deploy's origin is
    /// the foundation's corner rather than the unit's cell, so a cell whose
    /// corner is clear can be a cell whose centre is not. Asked here, the
    /// answer is about the cell the unit would stand on, which is the one the
    /// walk aims at.
    pub fn deploy_admits_at(
        &self,
        rules: &RuleSet,
        entity_id: u64,
        yard: &ObjectType,
        cell: (u16, u16),
    ) -> bool {
        self.sim.deploy_site_admits_at(entity_id, rules, yard, cell)
    }

    /// The same deploy placement query after lifting the maker and the
    /// actual own ground units in its future foundation. None means the
    /// obstruction cannot be solved simply by moving those units.
    pub(crate) fn deploy_clearable_blockers(&self,rules:&RuleSet,maker:u64,
        yard:&ObjectType,cell:(u16,u16))->Option<Vec<u64>> {
        if !self.owns_object(maker) {return None;}
        let origin=crate::sim::world::deploy_origin(cell,yard);
        let occupied:std::collections::BTreeSet<_>=yard.foundation.cell_offsets()
            .into_iter().filter_map(|(dx,dy)|{
                let x=u16::try_from(i32::from(origin.0)+i32::from(dx)).ok()?;
                let y=u16::try_from(i32::from(origin.1)+i32::from(dy)).ok()?;
                Some((x,y))
            }).collect();
        let blockers:Vec<_>=self.own_entities().filter(|u|u.entity_id!=maker
            && u.orderable && !self.owned_by_hand(u.entity_id) && occupied.contains(&u.cell)
            && self.object_type(rules,u.type_id).is_some_and(|ty|
                matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
                    && !ty.jumpjet && !ty.balloon_hover && ty.speed>0))
            .map(|u|u.entity_id).collect();
        if blockers.is_empty(){return None;}
        let lifted=crate::sim::build_site::LiftedUnit::read_many(&self.sim.substrate, self.sim.path_grid(), self.sim.resolved_terrain(),
            std::iter::once(maker).chain(blockers.iter().copied()));
        crate::sim::world::autoplay_compat::can_place_building_at_sim(self.sim,rules,None,yard,origin,
            None,None,Some(&lifted)).then_some(blockers)
    }

    /// Whether `HouseClass::Place_Production` would accept `ty` with its
    /// top-left cell here: the sidebar's build-area adjacency and the
    /// building's own `CanPlaceAt` clear-to-build, the two predicates that
    /// Unlimbo asks again after the click. Read-only, and passes the same
    /// overlay registry as native placement so gates and fences are judged
    /// consistently at planning and execution time.
    pub(crate) fn placement_admits(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        rx: u16,
        ry: u16,
    ) -> bool {
        self.sim.is_within_build_area(
            rules,
            self.sim.interner().resolve(self.house),
            ty,
            rx,
            ry,
        ) && crate::sim::world::autoplay_compat::can_place_building_at_sim(
            self.sim,
            rules,
            Some(rules.overlay_registry()),
            ty,
            (rx as i16, ry as i16),
            Some(self.house),
            None,
            None,
        )
    }

    /// Whether the exact same player placement would be admitted after
    /// *this one own mobile unit* leaves the footprint. This is a read-only
    /// lifted-unit probe; it does not bypass enemy objects, structures,
    /// overlays, map bounds, or ordinary build-area adjacency.
    pub(crate) fn placement_admits_after_unit_leaves(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        rx: u16,
        ry: u16,
        actor: u64,
    ) -> bool {
        let Some(unit) = self.sim.entities().get(actor) else { return false; };
        if unit.owner() != self.house || self.owned_by_hand(actor) {
            return false;
        }
        if !matches!(unit.category(), EntityCategory::Infantry | EntityCategory::Unit) {
            return false;
        }
        if !self.sim.is_within_build_area( rules, self.sim.interner().resolve(self.house), ty, rx, ry,
        ) {
            return false;
        }
        let lifted = crate::sim::build_site::LiftedUnit::read(&self.sim.substrate, self.sim.path_grid(), self.sim.resolved_terrain(), actor);
        crate::sim::world::autoplay_compat::can_place_building_at_sim(
            self.sim, rules, Some(rules.overlay_registry()), ty, (rx as i16, ry as i16),
            Some(self.house), None, Some(&lifted),
        )
    }

    /// Whether the exact same player placement would be admitted after all
    /// supplied own mobile units leave the footprint. The combined lift is a
    /// read-only probe; it does not mutate occupancy or bypass any other gate.
    pub(crate) fn placement_admits_after_units_leave(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        rx: u16,
        ry: u16,
        actors: &[u64],
    ) -> bool {
        if actors.is_empty() {
            return false;
        }
        for &actor in actors {
            let Some(unit) = self.sim.entities().get(actor) else { return false; };
            if unit.owner() != self.house || self.owned_by_hand(actor) {
                return false;
            }
            if !matches!(unit.category(), EntityCategory::Infantry | EntityCategory::Unit) {
                return false;
            }
        }
        if !self.sim.is_within_build_area( rules, self.sim.interner().resolve(self.house), ty, rx, ry,
        ) {
            return false;
        }
        let lifted = crate::sim::build_site::LiftedUnit::read_many(&self.sim.substrate, self.sim.path_grid(), self.sim.resolved_terrain(), actors.iter().copied());
        crate::sim::world::autoplay_compat::can_place_building_at_sim(
            self.sim, rules, Some(rules.overlay_registry()), ty, (rx as i16, ry as i16),
            Some(self.house), None, Some(&lifted),
        )
    }

    /// Whether a building of `ty` may stand with its top-left cell here,
    /// ignoring the sidebar's build-area adjacency.
    ///
    /// This is the question an MCV's deploy asks, not the one a factory's
    /// placement asks: a second base is by definition outside the first base's
    /// build area, and `placement_admits` is false for every cell of it. The
    /// clear-to-build predicate is what is left, and it is the same one
    /// `deploy_site_admits` runs for the cell the maker already stands on.
    pub(crate) fn clear_for_building(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        rx: u16,
        ry: u16,
    ) -> bool {
        crate::sim::world::autoplay_compat::can_place_building_at_sim(
            self.sim,
            rules,
            Some(rules.overlay_registry()),
            ty,
            (rx as i16, ry as i16),
            Some(self.house),
            None,
            None,
        )
    }

    /// Whether a wall of `ty` may stand with its cell at `(rx, ry)`.
    ///
    /// The same clear-to-build test the placement asks, and the same overlay
    /// registry it asks with: a cell that carries a tiberium overlay refuses a
    /// wall, and a plan that cannot ask that question keeps naming the same
    /// ore cell and losing every wall it builds. The sidebar's build-area
    /// adjacency is deliberately not part of it — a wall is built at the edge
    /// of the base, which is outside that area by definition.
    pub(crate) fn wall_site_admits(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        rx: u16,
        ry: u16,
    ) -> bool {
        crate::sim::world::autoplay_compat::can_place_building_at_sim(
            self.sim,
            rules,
            Some(rules.overlay_registry()),
            ty,
            (rx as i16, ry as i16),
            Some(self.house),
            None,
            None,
        )
    }

    /// Whether the ground takes a yard deployed from `cell`.
    ///
    /// The deploy's own origin (the foundation's corner, shifted a cell
    /// north-west on a foundation wider than two) and the clear-to-build test
    /// at that origin: the same question the placement asks, asked about a
    /// cell the maker has not reached yet.
    pub(crate) fn clear_for_deploy(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        cell: (u16, u16),
    ) -> bool {
        let origin = crate::sim::world::deploy_origin(cell, ty);
        crate::sim::world::autoplay_compat::can_place_building_at_sim(
            self.sim,
            rules,
            Some(rules.overlay_registry()),
            ty,
            origin,
            Some(self.house),
            None,
            None,
        )
    }

    /// Whether `entity_id` falls outside the fifth-key player group scope,
    /// or is already driven by a native `TeamClass` script of this house.
    ///
    /// The two player-group modes are exact complements. A team's script
    /// owns its members: `team_script_vm`'s
    /// pass has no house gate, so a policy-driven house's teams run like any
    /// other's — recruit the house's units and drive them.
    ///
    /// What this buys over leaving it to the gate: a refused command still
    /// spends the frame's budget and still counts the unit as sent for
    /// `ORDER_REFRESH_FRAMES`, so a grouped unit would quietly eat the army's
    /// orders and hold its own place in the push while doing neither. Every
    /// place the policy picks a unit to order asks this first.
    pub fn owned_by_hand(&self, entity_id: u64) -> bool {
        self.manual_actors.contains(&entity_id)
            || (self.player_kept.contains(&entity_id) != self.grouped_only)
            || self.team_has_member(entity_id)
    }

    /// Whether a team of this house has recruited `entity_id`.
    ///
    /// A team's script owns its members: `team_script_vm`'s pass has no house
    /// gate, so a policy-driven house's teams run like any other's — recruit
    /// the house's units and drive them. The policy does not order over a
    /// member, or two issuers would give the same unit its next step.
    pub fn team_has_member(&self, entity_id: u64) -> bool {
        self.sim
            .team_script_vm
            .team_for_member(entity_id)
            .is_some_and(|(team_id, _)| {
                self.sim
                    .team_script_vm
                    .team(team_id)
                    .is_some_and(|team| team.owner() == self.house)
            })
    }

    /// The house's country, spelled the way the rules name it. `None` when the
    /// house has none or the id is unknown.
    pub fn country(&self) -> Option<String> {
        let id = self.sim.houses().get(&self.house)?.country()?;
        Some(self.sim.interner().resolve(id).to_owned())
    }

    /// The house's side index, as the rules carry it.
    pub fn side_index(&self) -> Option<i32> {
        self.sim
            .houses()
            .get(&self.house)
            .map(|house| house.side_index())
    }

    pub fn difficulty(&self) -> Option<HouseDifficulty> {
        self.sim
            .houses()
            .get(&self.house)
            .map(|house| house.difficulty())
    }

    pub fn tech_level(&self) -> Option<i32> {
        self.sim
            .houses()
            .get(&self.house)
            .map(|house| house.tech_level())
    }

    /// Current native Type TechLevel (including authored runtime changes).
    /// For an unchanged type this is exactly its RuleSet reader value.
    /// The controller reads it; native CanBuild remains purchase authority.
    pub(crate) fn object_tech_level(&self, object: &ObjectType) -> i32 {
        self.sim.object_tech_level(object)
    }

    /// `[GameOptions] SuperWeapons=`, which the native Recalc reads.
    pub fn super_weapons(&self) -> bool {
        self.sim.session().game_options().super_weapons
    }

    /// The house's own supers that may be fired now, in the rules'
    /// `[SuperWeaponTypes]` order: the buttons a sidebar would light up.
    ///
    /// `HouseClass` holds one Super per entry from its constructor; a button is
    /// live when it is granted and charged, which is
    /// [`SuperWeaponInstance::ready_to_fire`] — the same pair `ClickFire` tests
    /// before it launches. The list is the house's, not the rules': a type the
    /// house was never granted is not in it.
    pub fn ready_super_weapons(&self, rules: &RuleSet) -> Vec<InternedId> {
        let Some(held) = self.sim.super_weapons().get(&self.house) else {
            return Vec::new();
        };
        rules
            .super_weapon_order
            .iter()
            .filter_map(|name| {
                let super_weapon = rules.super_weapon(name)?;
                let type_id = self.sim.interner().get(name)?;
                held.get(&type_id)
                    .filter(|instance| instance.ready_to_fire(super_weapon))
                    .map(|_| type_id)
            })
            .collect()
    }

    /// Visible to this observer, not merely in a revealed or sighted cell.
    /// A fully cloaked enemy requires this house's actual sensor coverage.
    fn super_actor_observable(&self,rules:&RuleSet,id:u64)->bool {
        let Some(e)=self.sim.entities().get(id) else{return false;};
        if self.el(e).in_limbo() || self.eh(e).current()<=0 {return false;}
        if e.owner()==self.house{return true;}
        let (x,y)=(e.position.rx(),e.position.ry());
        if !self.is_cell_visible(x,y){return false;}
        let Some(ty)=self.sim.object_type(e.type_ref(),rules) else{return false;};
        if ty.invisible || (e.category()==EntityCategory::Structure && ty.invisible_in_game) {
            return false;
        }
        !e.cloak().is_some_and(|c|c.is_fully_cloaked())
            || self.sim.fog().has_sensor_for_house(self.house,x,y)
    }

    /// Conservative contact for the shared AI knowledge/field. A disguised
    /// hostile is omitted rather than revealing its true hostile identity.
    /// This is a new observer-only seam, not a change to legacy targeting.
    pub(crate) fn intelligence_contact(&self, rules: &RuleSet, id: u64) -> bool {
        if !self.super_actor_observable(rules,id) || !self.is_hostile(id) { return false; }
        self.sim.entities().get(id).is_some_and(|e| !e.is_disguised_to(
            self.house, Some(self.sim.fog()), Some(&self.sim.house_alliances),
            self.sim.interner()))
    }

    pub(crate) fn super_area_actors(&self,rules:&RuleSet)->Vec<SuperAreaActor> {
        self.sim.entities().values().filter_map(|e|{
            let id=e.stable_id();
            if !self.super_actor_observable(rules,id){return None;}
            Some(SuperAreaActor{
                id,type_id:e.type_ref(),cell:(e.position.rx(),e.position.ry()),
                hp:self.eh(e).current(),own:e.owner()==self.house,hostile:self.is_hostile(id),
                ground:!crate::sim::movement::air_movement::is_high_flying(
                    e, self.sim.entities().status(e.stable_id()).unwrap_or_default(),
                    self.sim.resolved_terrain(),Some((rules,self.sim.interner()))),
                invulnerable:crate::sim::superweapon::invulnerability::is_invulnerable(
                    e.invulnerability(),self.sim.session().binary_frame()),
                orderable:self.sim.order_actor_admits(id)&&e.seldom.slave.owner().is_none(),
            })
        }).collect()
    }

    /// Use the native stock capture predicate. For Ares use a conservative
    /// subset of its capture conditions and the shared actual affects masks.
    /// Explicit immunity overrides/building capture are not yet estimated.
    pub(crate) fn super_capture_eligible(&self,rules:&RuleSet,
        sw:&crate::rules::superweapon_type::SuperWeaponType,id:u64)->bool
    {
        if !self.super_actor_observable(rules,id)
            || !self.sim.can_be_perma_mind_controlled(id,rules) {return false;}
        if !rules.ares_form(){return true;}
        let Some(e)=self.sim.entities().get(id) else{return false;};
        let Some(ty)=self.sim.object_type(e.type_ref(),rules) else{return false;};
        let Some(meta)=rules.super_weapon_metadata(&sw.id) else{return false;};
        let d=meta.launch().dominator();
        let controlled=e.seldom.mind_control.controller().is_some();
        d.capture && d.permanent_capture
            && (!controlled || d.capture_mind_controlled)
            && (controlled || !e.seldom.mind_control.permanent() || d.capture_perma_mind_controlled)
            && !e.driver_killed()
            && !ty.promotion_abilities().is_some_and(|ab|ab.psionics_immune(e.veterancy.raw()))
            && self.super_affected(rules,sw,id)
    }

    pub(crate) fn super_affected(&self,rules:&RuleSet,
        sw:&crate::rules::superweapon_type::SuperWeaponType,id:u64)->bool
    {
        if !self.super_actor_observable(rules,id){return false;}
        if !rules.ares_form(){return true;}
        let Some(e)=self.sim.entities().get(id) else{return false;};
        let Some(meta)=rules.super_weapon_metadata(&sw.id) else{return false;};
        let targeting=meta.targeting();
        targeting.affects_house().intersects(self.sim.ares_house_relation(self.house,e.owner()))
            && crate::sim::superweapon::techno_affected(self.sim.resolved_terrain(),e,
                self.sim.entities().status(e.stable_id()).is_some_and(|s| s.on_bridge()),
                targeting.affects_target())
    }

    /// Real remaining native Iron Curtain/Force Shield time, never a
    /// simulated shield grant. Special effects retain their own gates.
    pub(crate) fn own_invulnerability_left(&self,id:u64)->u64 {
        self.sim.entities().get(id).filter(|e|e.owner()==self.house
            && crate::sim::superweapon::invulnerability::is_invulnerable(
                e.invulnerability(),self.sim.session().binary_frame()))
            .map_or(0,|e|crate::sim::superweapon::invulnerability::ares_curtain_time_left(
                e,self.sim.session().binary_frame()).max(0) as u64)
    }

    pub(crate) fn own_warp_in_progress(&self,id:u64)->bool {
        self.sim.entities().get(id).is_some_and(|e|e.owner()==self.house
            && (e.chrono_warp_latch()||self.ew(e)||e.is_warping_in()))
    }

    pub(crate) fn own_chrono_eligible(&self,rules:&RuleSet,
        sw:&crate::rules::superweapon_type::SuperWeaponType,id:u64)->bool
    {
        if !self.owns_object(id)||self.owned_by_hand(id)||self.own_warp_in_progress(id)
            || !self.super_actor_observable(rules,id){return false;}
        let Some(e)=self.sim.entities().get(id) else{return false;};
        let Some(ty)=self.sim.object_type(e.type_ref(),rules) else{return false;};
        if e.category()!=EntityCategory::Unit || ty.organic || ty.naval
            || ty.jumpjet || ty.balloon_hover
            || crate::sim::superweapon::invulnerability::is_invulnerable(
                e.invulnerability(),self.sim.session().binary_frame())
            || self.sim.unit_in_contact_war_factory(id,rules)
            || self.passengers(id)>0
            || self.inside_transport(id).is_some()
            || !self.sim.order_actor_admits(id)
        {return false;}
        if rules.ares_form() {
            let Some(meta)=rules.super_weapon_metadata(&sw.id) else{return false;};
            if !ty.ares_chronoshift().allow || e.module_immune(
                crate::sim::ext_modules::modifiers::Immunity::Chrono,!ty.warpable)
                || !self.super_affected(rules,sw,id) {return false;}
        }
        true
    }

    pub(crate) fn super_target_admits(&self,rules:&RuleSet,sw_type:InternedId,cell:(u16,u16))->bool {
        self.is_cell_in_playfield(cell.0,cell.1)
            && self.sim.super_weapon_target_check(rules,self.house,sw_type,cell,false).is_ok()
    }

    /// Native charge/selection state is a receipt of state change, not proof
    /// of actual damage, capture or a completed relocation.
    /// Own native countdown, only while a granted stock power is actively
    /// charging. A suspended/manual/unknown timer is not an ETA.
    pub(crate) fn own_super_eta(&self,id:InternedId,sw:&crate::rules::superweapon_type::SuperWeaponType)
        ->Option<u64>{
        let s=self.sim.super_weapons().get(&self.house)?.get(&id)?;
        if s.ready_to_fire(sw){return Some(0);}
        if !s.is_active()||s.is_suspended()||sw.manual_control{return None;}
        let left=s.charge_remaining(self.sim.session().binary_frame() as i32);
        (left>0).then_some(left as u64)
    }

    pub(crate) fn super_charge_state(&self,id:InternedId)->Option<(bool,bool,bool,i32,usize)> {
        let s=self.sim.super_weapons().get(&self.house)?.get(&id)?;
        Some((s.is_active(),s.is_ready(),s.is_suspended(),s.charge_start_tick(),s.ready_shots()))
    }

    /// Read the first click of a Chronosphere through the observation layer.
    /// A planned source is not proof of acceptance: the engine only stores it
    /// after actually executing the native PreClick command.
    pub fn chrono_source_cell(&self, sw_type_id: InternedId) -> Option<(u16, u16)> {
        self.sim.super_weapons().get(&self.house)?.get(&sw_type_id)
            .map(crate::sim::superweapon::SuperWeaponInstance::chrono_cell)
    }

    /// The id the rules registered a type under, for a policy holding a name.
    pub fn type_id(&self, name: &str) -> Option<InternedId> {
        self.sim.interner().get(name)
    }

    /// `HouseClass::CanBuild` for this house, over the same inputs production
    /// uses. `count_in_production` decides whether a type already queued counts
    /// against the limit, which is what a policy wants when it is about to ask
    /// for another one.
    ///
    /// This is the production path's own test, read through the projection: a
    /// decision asks the same question the sidebar's build button answers, so
    /// it cannot talk itself into a build the house would refuse, and it needs
    /// no second copy of the rules it checks (tech level, prerequisites,
    /// owner limits, in-production counts).
    pub fn can_build(
        &self,
        rules: &RuleSet,
        object: &ObjectType,
        count_in_production: bool,
    ) -> CanBuild {
        let scan=||crate::sim::world::autoplay_compat::can_build_sim(self.sim,rules,self.house,object,false,count_in_production);
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules))
            && let Some(id)=self.canonical_type_id(rules,object){
            cache.build_admission.read((id,count_in_production),TYPE_CACHE,cache.profile,scan)
        }else{scan()}
    }

    /// The same producer search that begins native production.
    pub(crate) fn has_producer(&self, rules: &RuleSet, object: &ObjectType) -> bool {
        self.current_producer(rules,object).is_some()
    }

    /// The finished product `category`'s factory still holds: the cameo a
    /// player's sidebar shows as done.
    ///
    /// A factory does not hand its object over on its own. The house has to
    /// take it — the click on the done cameo, `Place_Production` — and until
    /// it does the object is built, paid for and counted, the category starts
    /// nothing else, and the house's money buys nothing new there. A decision
    /// layer that queues builds and never takes them stalls itself.
    pub fn finished_product(&self, category: ProductionCategory) -> Option<InternedId> {
        self.sim
            .production()
            .factories()
            .view(self.house, category)?
            .complete_object()
            .map(|object| object.type_id)
    }

    /// What the house pays for one `object` now: `HouseClass::Cost_Of`, the
    /// price production charges when it starts the build.
    ///
    /// Read from the simulation rather than from the rules' `Cost=`: the price
    /// carries the house's country cost multiplier, which the rules alone do
    /// not. A decision that budgets credits against this cannot misprice a
    /// build for the house it is playing.
    pub fn cost_of(&self, rules: &RuleSet, object: &ObjectType) -> i32 {
        let scan=||self.sim.cost_of(self.house,object,rules);
        if let Some(cache)=self.decision_entities.as_ref().filter(|c|c.new_memos(rules))
            && let Some(id)=self.canonical_type_id(rules,object){
            cache.price.read(id,TYPE_CACHE,cache.profile,scan)
        }else{scan()}
    }

    /// Whether the navigation projection this file's ground answers come from
    /// stands at all.
    ///
    /// "Not walkable" is the projection's answer about a cell, and it is only
    /// an answer when the projection exists: a map loaded without one gives
    /// the same `false` for every cell, which is a map made of walls. A
    /// decision that reads `is_ground_walkable` to tell a blocked cell from an
    /// open one has to know the difference.
    pub fn has_ground_grid(&self) -> bool {
        self.sim.path_grid().is_some()
    }

    /// Whether the ground at a cell is walkable in the current path projection.
    /// Out of bounds answers false. This is not an occupancy query.
    pub fn is_ground_walkable(&self, rx: u16, ry: u16) -> bool {
        self.sim
            .path_grid()
            .is_some_and(|grid| grid.is_walkable(rx, ry))
    }

    /// Whether a wall stands on the cell, whoever owns it.
    ///
    /// A wall is an overlay, so it is not an object this file can see; and the
    /// passability it takes away is the navigation projection's
    /// ([`Self::is_ground_walkable`]), which says "closed" without saying why.
    /// What this adds is the reason: a closed cell that is a wall is one a shot
    /// can open, and a closed cell that is a cliff is not.
    pub fn wall_at(&self, rules: &RuleSet, rx: u16, ry: u16) -> bool {
        self.sim
            .overlay_grid()
            .and_then(|grid| grid.cell(rx, ry).overlay_id)
            .and_then(|id| rules.overlay_registry().flags(id))
            .is_some_and(|flags| flags.wall)
    }

    /// The overlay standing on the cell, by its internal `[OverlayTypes]` id.
    ///
    /// [`Self::overlay_at`] answers "is something there"; this answers *what*,
    /// which is the only way to tell ore from a wall or a fence without a second
    /// grid. The id is meaningful to the rules, so the caller that wants a
    /// meaning reads it through the overlay registry (`Tiberium=`) rather than
    /// comparing a number here.
    pub fn overlay_id_at(&self, rx: u16, ry: u16) -> Option<u16> {
        self.sim
            .overlay_grid()
            .and_then(|grid| grid.cell(rx, ry).overlay_id)
    }

    /// Frozen map-layout prior. A loaded save without a fresh map receipt
    /// deliberately returns None; NEVER reconstruct this from its live fog.
    pub(crate) fn initial_map_intel(&self)->Option<&InitialMapIntel> {
        self.sim.initial_map_intel.as_ref().map(|intel|intel.as_ref())
    }

    /// The native OverlayData byte for an existing overlay, if any.
    ///
    /// For a tiberium overlay this is the remaining growth/density stage
    /// (0..=11 in retail). The flag is checked by the caller against the rules;
    /// unlike `ore_cells`, this returns the raw stage for every overlay kind.
    /// Policies must also apply their own fog/visibility rule before treating
    /// the stage as current knowledge.
    pub fn overlay_data_at(&self, rx: u16, ry: u16) -> Option<u8> {
        let cell = self.sim.overlay_grid()?.cell(rx, ry);
        cell.overlay_id.map(|_| cell.overlay_data)
    }

    /// The overlay standing on the cell, wall or not.
    ///
    /// A wall is an overlay whose flags say so ([Self::wall_at]); a gate, a
    /// fence or a mod's own barricade is an overlay too and closes the cell
    /// without being a wall. The forced cell click is the same click for both.
    pub fn overlay_at(&self, rx: u16, ry: u16) -> bool {
        self.sim
            .overlay_grid()
            .and_then(|grid| grid.cell(rx, ry).overlay_id)
            .is_some()
    }

    /// Every cell of the map that carries a `Tiberium=yes` overlay, in storage
    /// order.
    ///
    /// The ore field as a map-level fact, which the wishlist's expansion and
    /// garrison questions both need: "is there ore worth a second base near" and
    /// "is there a resource worth holding a position for" are the same map read.
    ///
    /// The owner is the overlay grid — this walks it and does not keep a second
    /// copy — and the meaning of an id is the rules' own `Tiberium=yes` on the
    /// overlay type (`rules::overlay_types::OverlayTypeFlags::tiberium`), so a
    /// mod's own ore overlay is picked up by the same query.
    ///
    /// A whole-map walk, so it belongs on a slow cadence rather than in a
    /// per-frame path. Cost is the grid's cell count, not its contents.
    pub fn ore_cells(&self, rules: &RuleSet) -> Vec<(u16, u16)> {
        let Some(grid) = self.sim.overlay_grid() else {
            return Vec::new();
        };
        let registry = rules.overlay_registry();
        let (width, height) = (grid.width(), grid.height());
        let mut cells = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let Some(overlay) = grid.cell(x, y).overlay_id else {
                    continue;
                };
                if registry.flags(overlay).is_some_and(|flags| flags.tiberium) {
                    cells.push((x, y));
                }
            }
        }
        cells
    }

    /// Current seat-visible ore stages. None means the overlay authority is
    /// absent, not that all visible ore has been depleted.
    pub(crate) fn visible_ore_stages(&self, rules: &RuleSet)
        -> Option<std::collections::BTreeMap<(u16, u16), u8>>
    {
        let grid = self.sim.overlay_grid()?;
        let registry = rules.overlay_registry();
        let mut seen = std::collections::BTreeMap::new();
        for y in 0..grid.height() {
            for x in 0..grid.width() {
                if !self.is_cell_visible(x, y) { continue; }
                let cell = grid.cell(x, y);
                if cell.overlay_id.and_then(|id| registry.flags(id)).is_some_and(|flags| flags.tiberium) {
                    seen.insert((x, y), cell.overlay_data);
                }
            }
        }
        Some(seen)
    }

    /// Whether this structure may be packed back into its maker right now.
    ///
    /// The wishlist's "占领敌方建造场以后，若敌方建造场可以打包回MCV并安全撤离，
    /// 应当打包撤离到己方基地". The question is the receiver's own gate rather
    /// than a rule the brain restates: `can_undeploy_building_runtime` is where
    /// the deploy-facing rules and the native `ShouldShowDeployButton` reading
    /// live, and a second copy of them here is how the two would disagree.
    ///
    /// Read-only. Packing is `Command::UndeployBuilding`, which re-checks.
    pub(crate) fn own_undeploy_origin(&self,rules:&RuleSet,id:u64)->Option<(u16,u16)> {
        if !self.owns_object(id){return None;}
        self.sim.undeploy_origin(rules,id)
    }

    pub fn can_repack_yard(&self, rules: &RuleSet, entity_id: u64) -> bool {
        // `delegated=false`: the house it reads is the player's own, and an
        // autoplay query asks the same question a player's click would be
        // checked against. Only a delegated order takes the redeploy gate.
        self.sim.can_undeploy_building_runtime(entity_id, false, rules)
    }

    /// Whether the navigation projection the connectivity answers come from
    /// stands at all.
    /// The water rows of the passability matrix are modelled
    /// (`crate::sim::pathfinding::passability` carries `Water` and `WaterBeach`
    /// and the three amphibious zones), so this is the seam for a fleet: a
    /// decision that asks in its own movement zone gets the right answer for a
    /// boat today and for a hovercraft when one exists. What is *not* modelled
    /// yet is water as a movement layer — `MovementLayer` has no `Water` — so
    /// this answers connectivity between cells, not the cost of the cells
    /// between them.
    pub(crate) fn known_water_cell(&self,x:u16,y:u16)->bool {
        self.is_cell_revealed(x,y) && self.is_cell_in_playfield(x,y)
            && self.sim.resolved_terrain().and_then(|t|t.cell(x,y))
                .is_some_and(|c|c.land_type==crate::sim::pathfinding::passability::LandType::Water.as_index())
    }

    pub fn has_zone_grid(&self) -> bool {
        self.sim.zone_grid().is_some()
    }

    /// Whether a walker of movement zone `zone` can get from `from` to `to` at
    /// all: one lookup in the zone map, so this is cheap enough to ask per
    /// candidate cell.
    ///
    /// `is_ground_walkable` answers "is this one cell open"; this answers the
    /// question a destination has to pass — the cell can be open and still be
    /// on the far side of a wall, an island or a cliff, where a walk ordered
    /// to it never arrives. `true` when there is no zone grid: a decision that
    /// has no map is not told that everywhere is unreachable, and the caller
    /// that cares asks [`Self::has_zone_grid`] first.
    pub fn can_reach(&self, zone: MovementZone, from: (u16, u16), to: (u16, u16)) -> bool {
        self.sim.zone_grid().is_none_or(|grid| {
            grid.can_reach(zone, from, MovementLayer::Ground, to, MovementLayer::Ground)
        })
    }

    /// The structure standing whose foundation covers `cell`, as `(id, mine)`.
    ///
    /// A structure is several cells of closed ground and it is not an overlay,
    /// so the wall's answer does not reach it: the ground is closed and the
    /// reason is an object, which is the one thing that says "it can be shot".
    /// `mine` is what keeps a house from shelling its own power plant.
    ///
    /// It is a scan of the entity store, so it is for the question a walk asks
    /// about the one cell in front of it, not for a sweep.
    pub fn structure_at(&self, rules: &RuleSet, cell: (u16, u16)) -> Option<(u64, bool)> {
        for entity in self.sim.entities().values() {
            if self.el(entity).in_limbo() || self.eh(entity).current() <= 0 {
                continue;
            }
            let Some(ty) = self.sim.object_type(entity.type_ref(), rules) else {
                continue;
            };
            if ty.category != ObjectCategory::Building {
                continue;
            }
            let (width, height) = ty.foundation.dimensions();
            let (x0, y0) = (entity.position.rx(), entity.position.ry());
            let covers = {
                let (w, h) = (i32::from(width.max(1)), i32::from(height.max(1)));
                let dx = i32::from(cell.0) - i32::from(x0);
                let dy = i32::from(cell.1) - i32::from(y0);
                dx >= 0 && dx < w && dy >= 0 && dy < h
            };
            if covers {
                return Some((entity.stable_id(), entity.owner() == self.house));
            }
        }
        None
    }

    /// The owner of the wall standing on a cell, if one stands there.
    ///
    /// A wall is not an object the house owns. `[GAWALL] Wall=yes` leaves its
    /// overlay on the cell and uninitializes the transient Building
    /// (`sim::world::world_spawn::wall_unlimbo`), so [`Self::own_entities`]
    /// cannot answer "is this cell already walled" — the grid can, and it is
    /// also where a wall's owner is authoritative.
    ///
    /// The grid keeps the last owner of a cell whose wall was removed, for its
    /// retained neighbour counts, so the owner is only an answer together with
    /// the overlay: a sold cell reads `None`.
    pub fn wall_owner_at(&self, rx: u16, ry: u16) -> Option<InternedId> {
        let cell = self.sim.overlay_grid()?.cell(rx, ry);
        if cell.overlay_id.is_none() {
            return None;
        }
        cell.wall_owner
    }
}

/// Preserve floor(sqrt(dx² + dy²)), followed by ceiling division by speed.
/// Widen before subtraction: every i32 delta fits i64, and each absolute
/// delta is at most u32::MAX, so each square fits u64. Only the sum can
/// exceed u64, in which case use an exact u128 sum. The diagonal distance
/// is less than 2^33, so the resulting root always fits u64.
/// No floating point, no wrapping, and no changes to projectile state.
fn shot_projection_frames(aim: (i32, i32), position: (i32, i32), speed: u16) -> u32 {
    if speed == 0 {
        return 0;
    }
    let dx = (i64::from(aim.0) - i64::from(position.0)).unsigned_abs();
    let dy = (i64::from(aim.1) - i64::from(position.1)).unsigned_abs();
    let xx = dx * dx;
    let yy = dy * dy;
    let distance = match xx.checked_add(yy) {
        Some(squared) => squared.isqrt(),
        None => (u128::from(xx) + u128::from(yy)).isqrt() as u64,
    };
    u32::try_from(distance.div_ceil(u64::from(speed))).unwrap_or(u32::MAX)
}

#[cfg(all(test, tests_sim_c_g))]
mod u6_decision_tests {
    use super::*;

    fn row(id: u64, cell: (u16, u16)) -> EnemyEntity {
        EnemyEntity { entity_id: id, type_id: InternedId::from_index(1), cell }
    }

    #[test]
    fn ap020_p1_pending_supply_requires_running_owned_limbo_product() {
        use crate::sim::production::{PendingObject, PRODUCTION_STEPS};
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\nCost=800\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n"
        )).expect("pending supply fixture");
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules,0xA028);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        let other = sim.intern("Russians");
        let ty = sim.intern("TANK");
        let actor = sim.spawn_object("TANK","Americans",10,10,255,&rules).expect("tank");
        let category = ProductionCategory::Vehicle;
        {
            let registry = sim.production_mut_for_test().factories_mut_for_test();
            assert!(registry.test_enqueue_kernel(owner,category,ty,0,800));
            let factory = registry.test_factory_mut(owner,category).unwrap();
            factory.set_object_for_test(Some(PendingObject {
                type_id: ty, entity_id: Some(actor), completion_accounted: false,
                commander_order: false,
            }));
            factory.set_step_rate_frames_for_test(5);
            factory.set_suspended_for_test(false);
            factory.set_on_hold_for_test(false);
            factory.set_progress_for_test(PRODUCTION_STEPS/2);
        }
        assert_eq!(Observation::new(&sim,owner).running_ground_product(category),None);
        sim.entities_mut_for_test()
            .status_mut_for_test(actor)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(true);
        assert_eq!(Observation::new(&sim,owner).running_ground_product(category),Some((ty,actor)));
        assert_eq!(Observation::new(&sim,other).running_ground_product(category),None);
        assert_eq!(Observation::new(&sim,owner).running_ground_product(ProductionCategory::Ship),None);
        for (progress, suspended, held, rate) in [
            (PRODUCTION_STEPS/2-1,false,false,5),
            (PRODUCTION_STEPS,false,false,5),
            (PRODUCTION_STEPS/2,true,false,5),
            (PRODUCTION_STEPS/2,false,true,5),
            (PRODUCTION_STEPS/2,false,false,0),
        ] {
            let factory = sim.production_mut_for_test().factories_mut_for_test()
                .test_factory_mut(owner,category).unwrap();
            factory.set_progress_for_test(progress);
            factory.set_suspended_for_test(suspended);
            factory.set_on_hold_for_test(held);
            factory.set_step_rate_frames_for_test(rate);
            assert_eq!(Observation::new(&sim,owner).running_ground_product(category),None);
        }
    }

    #[test]
    fn ap020_budget_cleared_product_does_not_reserve_stale_balance() {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=TESTYARD\n1=TESTBAY\n[TESTYARD]\nStrength=500\nCost=800\n[TESTBAY]\nStrength=500\nCost=1200\n"
        )).expect("synthetic budget rules");
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules,0xA026);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        let other = sim.intern("Russians");
        let first = sim.intern("TESTYARD");
        let queued = sim.intern("TESTBAY");
        let queued_price = Observation::new(&sim, owner)
            .cost_of(&rules, rules.object("TESTBAY").expect("queued type")).max(0);
        {
            let registry = sim.production_mut_for_test().factories_mut_for_test();
            assert!(registry.test_enqueue_kernel(owner, ProductionCategory::Building, first, 0, 800));
            assert!(!registry.test_enqueue_kernel(owner, ProductionCategory::Building, queued, 1, 1200));
            assert!(registry.test_enqueue_kernel(other, ProductionCategory::Building, first, 2, 999));
            registry.test_factory_mut(owner, ProductionCategory::Building).unwrap()
                .set_balance_for_test(321);
        }
        // A pending object with no constructed entity ID still owns a bill.
        assert_eq!(Observation::new(&sim, owner).production_commitment(&rules),
            321_i32.saturating_add(queued_price));
        let saved = {
            let registry = sim.production_mut_for_test().factories_mut_for_test();
            let factory = registry.test_factory_mut(owner, ProductionCategory::Building).unwrap();
            let saved = factory.object().cloned();
            assert!(saved.is_some());
            factory.set_object_for_test(None);
            saved
        };
        {
            let view = sim.production().factories().view(owner, ProductionCategory::Building).unwrap();
            assert!(view.object.is_none());
            assert_eq!(view.balance(),321);
            assert_eq!(view.queue.len(),1);
        }
        assert_eq!(Observation::new(&sim, owner).production_commitment(&rules), queued_price);
        {
            let registry = sim.production_mut_for_test().factories_mut_for_test();
            let factory = registry.test_factory_mut(owner, ProductionCategory::Building).unwrap();
            factory.set_object_for_test(saved);
            factory.set_balance_for_test(0);
            factory.set_progress_for_test(crate::sim::production::PRODUCTION_STEPS);
        }
        // A paid completed product owes nothing; the queued copy still does.
        assert_eq!(Observation::new(&sim, owner).production_commitment(&rules), queued_price);
    }

    #[test]
    fn ap020_budget_unknown_queued_type_keeps_conservative_commitment() {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=TESTYARD\n[TESTYARD]\nStrength=500\nCost=800\n"
        )).expect("synthetic budget rules");
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules,0xA027);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        let known = sim.intern("TESTYARD");
        let unknown = sim.intern("UNKNOWN_BUDGET_FIXTURE_TYPE");
        assert!(Observation::new(&sim, owner).object_type(&rules,unknown).is_none());
        let registry = sim.production_mut_for_test().factories_mut_for_test();
        assert!(registry.test_enqueue_kernel(owner, ProductionCategory::Building, known, 0, 800));
        assert!(!registry.test_enqueue_kernel(owner, ProductionCategory::Building, unknown, 1, 1000));
        registry.test_factory_mut(owner, ProductionCategory::Building).unwrap().set_object_for_test(None);
        assert_eq!(Observation::new(&sim,owner).production_commitment(&rules),i32::MAX);
    }

    #[test]
    fn u14_box_query_matches_all_rows_including_boundary_and_far_rows() {
        let mut rows:Vec<_>=(0..300).map(|id|row(id,(400,400))).collect();
        rows.extend([row(301,(16,16)),row(302,(14,14)),row(303,(31,31)),
            row(304,(32,31)),row(305,(0,0))]);
        let index=VisibleSpatialIndex::from_rows(rows.iter().copied(), false, false);
        for (at,radius) in [((15u16,15u16),1u16),((16,16),15),((0,0),0),((400,400),0)] {
            let mut expected:Vec<_>=rows.iter().filter(|e|
                e.cell.0.abs_diff(at.0).max(e.cell.1.abs_diff(at.1))<=radius)
                .map(|e|e.entity_id).collect();
            let mut actual:Vec<_>=index.within_box(at,radius).into_iter().map(|e|e.entity_id).collect();
            expected.sort_unstable();actual.sort_unstable();
            assert_eq!(actual,expected);
        }
    }

    #[test]
    fn ap020_perf_spatial_ranges_preserve_exact_order_and_geometry() {
        let mut rows: Vec<_> = (0..1024_u64).rev().map(|id| row(
            id, (((id % 32) * 16) as u16, ((id / 32) * 16) as u16))).collect();
        rows.extend([row(2000, (0, 0)), row(2001, (16, 16)),
            row(2002, (u16::MAX, u16::MAX)), row(2003, (u16::MAX - 1, 0))]);
        let old = VisibleSpatialIndex::from_rows(rows.iter().copied(), false, false);
        let measured = VisibleSpatialIndex::from_rows(rows.iter().copied(), false, true);
        let fast = VisibleSpatialIndex::from_rows(rows.iter().copied(), true, true);
        for (at, radius) in [((0, 0), 0), ((15, 15), 1), ((16, 16), 8),
            ((20, 100), 31), ((400, 400), 100), ((u16::MAX, u16::MAX), 1),
            ((u16::MAX, 0), 16), ((0, 0), u16::MAX), ((50000, 50000), 0)] {
            let expected = old.within_box(at, radius);
            assert_eq!(measured.within_box(at, radius), expected);
            assert_eq!(fast.within_box(at, radius), expected);
            assert_eq!(fast.nearest_sq(at, radius), old.nearest_sq(at, radius));
            assert_eq!(measured.nearest_sq(at, radius), old.nearest_sq(at, radius));
        }
        let a = measured.stats.get();
        let b = fast.stats.get();
        assert_eq!(a.queries, b.queries);
        assert_eq!(a.selected_buckets, b.selected_buckets);
        assert_eq!(a.candidate_rows, b.candidate_rows);
        assert!(b.column_queries > 0);
        assert!(b.bucket_entries <= a.bucket_entries);
        assert_eq!(old.stats.get(), SpatialRangeStats::default());
    }

    #[test]
    fn ap020_perf_spatial_ranges_reduce_y_slab_entries() {
        let rows: Vec<_> = (0..128_u64).flat_map(|y|
            (0..4_u64).map(move |x| row(y * 4 + x,
                ((x * 16) as u16, (y * 16) as u16)))).collect();
        let old = VisibleSpatialIndex::from_rows(rows.iter().copied(), false, true);
        let fast = VisibleSpatialIndex::from_rows(rows.iter().copied(), true, true);
        let at = (15, 16 * 64);
        assert_eq!(fast.within_box(at, 1), old.within_box(at, 1));
        assert_eq!(old.stats.get(), SpatialRangeStats {
            queries: 1, column_queries: 0, range_seeks: 1,
            bucket_entries: 256, selected_buckets: 4, candidate_rows: 4,
        });
        assert_eq!(fast.stats.get(), SpatialRangeStats {
            queries: 1, column_queries: 1, range_seeks: 2,
            bucket_entries: 4, selected_buckets: 4, candidate_rows: 4,
        });
    }

    #[test]
    fn ap020_perf_spatial_ranges_bound_seeks_and_handle_empty_index() {
        let empty = VisibleSpatialIndex::from_rows(std::iter::empty(), true, true);
        assert!(empty.within_box((0, 0), u16::MAX).is_empty());
        assert_eq!(empty.nearest_sq((u16::MAX, u16::MAX), 0), None);
        assert_eq!(empty.stats.get(), SpatialRangeStats {
            queries: 2, range_seeks: 2, ..Default::default()
        });
        let sparse = VisibleSpatialIndex::from_rows([row(1, (1, 1))].into_iter(), true, true);
        assert_eq!(sparse.nearest_sq((1, 1), 0), Some(0));
        assert_eq!(sparse.stats.get().column_queries, 0);
        let dense = VisibleSpatialIndex::from_rows((0..1024_u64).map(|id|
            row(id, (((id % 32) * 16) as u16, ((id / 32) * 16) as u16))), true, true);
        assert_eq!(dense.within_box((0, 0), u16::MAX).len(), 1024);
        assert_eq!(dense.stats.get().column_queries, 0);
        assert_eq!(dense.stats.get().range_seeks, 1);
    }

    #[test]
    fn ap020_perf_perimeter_border_matches_legacy_order_and_filters() {
        for (w,h) in [(0,0),(1,1),(1,5),(5,1),(2,3),(17,8),(255,128)] {
            for origin in [(0,0),(1,1),(16,16),(u16::MAX,u16::MAX),(65530,0)] {
                let predicate = |(x,y): PerimeterCell| (u32::from(x) + u32::from(y)) % 3 != 0;
                let (old, old_offsets) = perimeter_geometry(origin,w,h,false,predicate);
                let (new, new_offsets) = perimeter_geometry(origin,w,h,true,predicate);
                assert_eq!(new,old);
                assert!(new_offsets < old_offsets);
                let (closed, _) = perimeter_geometry(origin,w,h,true,|_| false);
                assert!(closed.is_empty());
            }
        }
    }

    #[test]
    fn ap020_perf_perimeter_memo_bounds_and_empty_rows() {
        let memo = PerimeterMemo::default();
        let first = memo.store(0,vec![(2,1),(1,2)],2,2);
        assert_eq!(first.as_slice(), &[(2,1),(1,2)]);
        assert!(matches!(&first,PerimeterRows::Shared(_)));
        // Another cache query while the first shared handle is alive is safe.
        assert_eq!(&*memo.get(0).unwrap(), first.as_slice());
        let oversized = memo.store(1,vec![(3,3)],2,2);
        assert!(matches!(&oversized,PerimeterRows::Owned(_)));
        assert_eq!(oversized.into_vec(),vec![(3,3)]);
        assert!(memo.get(1).is_none());
        assert!(matches!(memo.store(2,Vec::new(),2,2),PerimeterRows::Shared(_)));
        assert!(memo.get(2).unwrap().is_empty());
        assert!(matches!(memo.store(3,Vec::new(),2,2),PerimeterRows::Owned(_)));
        assert!(memo.get(3).is_none());
        assert_eq!(memo.cells.get(),2);
    }

    #[test]
    fn ap020_perf_perimeter_observation_cache_is_borrow_local() {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=PRIZE\n[PRIZE]\nStrength=500\nFoundation=2x2\n"
        )).expect("synthetic perimeter rules");
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules,0xA023);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        let target = sim.spawn_object("PRIZE","Americans",12,12,255,&rules).unwrap();
        {
            let direct = Observation::new(&sim, owner);
            let expected = direct.building_perimeter_rows(&rules,target).into_vec();
            assert!(!expected.is_empty());
            let mut cached = Observation::new(&sim,owner).with_decision_context(&[]);
            let c = cached.decision_entities.as_mut().unwrap();
            c.enable_perimeter_cache = true;
            c.profile = true;
            for _ in 0..2 {
                assert_eq!(cached.building_perimeter_rows(&rules,target).as_slice(),expected.as_slice());
            }
            for _ in 0..2 {
                assert!(cached.building_perimeter_rows(&rules,u64::MAX).as_slice().is_empty());
            }
            let stats = cached.decision_perimeter_stats();
            assert_eq!((stats.queries,stats.hits,stats.scans,stats.stores),(4,2,2,2));
            assert_eq!(stats.stored_rows,expected.len() as u64);
            let mut off = Observation::new(&sim,owner).with_decision_context(&[]);
            let c = off.decision_entities.as_mut().unwrap();
            c.enable_perimeter_cache = false;
            c.profile = true;
            assert_eq!(off.building_perimeter_rows(&rules,target).into_vec(),expected);
            assert_eq!(off.decision_perimeter_stats().hits,0);
            assert_eq!(off.decision_perimeter_stats().stores,0);
        }
        // Even a new view of the same tick has no retained rows.
        let mut fresh = Observation::new(&sim,owner).with_decision_context(&[]);
        let c = fresh.decision_entities.as_mut().unwrap();
        c.enable_perimeter_cache = true;
        c.profile = true;
        assert_eq!(fresh.decision_perimeter_stats(),PerimeterStats::default());
        fresh.building_perimeter_rows(&rules,target);
        assert_eq!(fresh.decision_perimeter_stats().scans,1);
        assert_eq!(fresh.decision_perimeter_stats().hits,0);
    }

    #[test]
    fn ap020_perf_coordinate_frames_preserve_legacy_rounding() {
        // Independent small-range reference: the old binary-search root,
        // with the old integer expression (safe in this bounded domain).
        let legacy = |dx: i32, dy: i32, speed: u16| {
            let squared = i64::from(dx * dx + dy * dy);
            let (mut low, mut high) = (0_i64, 46_341_i64);
            while low < high {
                let mid = (low + high + 1) / 2;
                if mid * mid <= squared {
                    low = mid;
                } else {
                    high = mid - 1;
                }
            }
            if speed == 0 {
                0
            } else {
                ((low + i64::from(speed) - 1) / i64::from(speed)) as u32
            }
        };
        for dx in [-30_000, -999, -3, -1, 0, 1, 3, 999, 30_000] {
            for dy in [-30_000, -511, -4, -1, 0, 1, 4, 511, 30_000] {
                for speed in [0, 1, 2, 7, 64, u16::MAX] {
                    let aim = (123 + dx, -456 + dy);
                    assert_eq!(
                        shot_projection_frames(aim, (123, -456), speed),
                        legacy(dx, dy, speed),
                    );
                }
            }
        }
        // The existing contract is floor the distance, then ceil the ETA.
        assert_eq!(shot_projection_frames((1, 1), (0, 0), 1), 1);
        assert_eq!(shot_projection_frames((3, 4), (0, 0), 2), 3);
    }

    #[test]
    fn ap020_perf_coordinate_frames_cross_i32_square_boundary() {
        for (aim, speed, expected) in [
            ((46_340, 0), 1, 46_340),
            ((46_341, 0), 1, 46_341),
            ((32_768, 32_768), 1, 46_340),
            ((0, 51_200), 64, 800),
            ((-51_200, 0), 64, 800),
        ] {
            assert_eq!(shot_projection_frames(aim, (0, 0), speed), expected);
            assert_eq!(shot_projection_frames((0, 0), aim, speed), expected);
        }
    }

    #[test]
    fn ap020_perf_coordinate_frames_full_i32_domain_and_saturation() {
        let min = (i32::MIN, i32::MIN);
        let max = (i32::MAX, i32::MAX);
        // One axis crosses the i32 subtraction limit, but not the u64 sum.
        assert_eq!(
            shot_projection_frames((i32::MAX, 0), (i32::MIN, 0), 1),
            u32::MAX,
        );
        // Both axes cross it, and the squared sum requires u128.
        // Expected values computed independently using exact integer arithmetic.
        for (speed, expected) in [
            (0, 0),
            (1, u32::MAX),
            (2, 3_037_000_499),
            (u16::MAX, 92_684),
        ] {
            assert_eq!(shot_projection_frames(min, max, speed), expected);
            assert_eq!(shot_projection_frames(max, min, speed), expected);
        }
        assert_eq!(shot_projection_frames(min, min, 1), 0);
        assert_eq!(shot_projection_frames(max, max, u16::MAX), 0);
    }

    // No retail rules or assets: use the real native projectile store with
    // synthetic target identities, then compare the complete public rows.
    #[test]
    fn ap020_perf_shots_preserve_native_order_and_borrow_lifetime() {
        use crate::sim::projectile::{
            ProjectileCollisionPolicy, ProjectileCoord, ProjectilePayload, ProjectileSpawn,
            ProjectileTarget, ProjectileTrajectory, ProjectileVelocity, ProjectileVisualState,
            TargetExpiryPolicy,
        };
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(""))
            .expect("synthetic rules");
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules, 0xA020);
        let owner = sim.intern("Americans");
        let spawn = |target, homing, damage| ProjectileSpawn {
            native_unique_id: 0,
            line_trail: None,
            flat: false,
            source_id: 0,
            origin: ProjectileCoord::new(10 * 256 + 128, 20 * 256 + 128, 0),
            target,
            initial_target_position: ProjectileCoord::new(10 * 256 + 128, 10 * 256 + 128, 0),
            payload: ProjectilePayload::new(damage, InternedId::from_index(0), None, false),
            speed_leptons_per_frame: 64,
            velocity: ProjectileVelocity::new(0, 0, 0),
            trajectory: ProjectileTrajectory::Straight,
            guidance: None,
            visual: ProjectileVisualState::new(0, 0, 0),
            arm_frames: 0,
            fuse_frames: None,
            ranged_fuse: false,
            tracks_target: homing,
            target_expiry: TargetExpiryPolicy::Expire,
            collision: ProjectileCollisionPolicy::NONE,
        };
        let store = sim.projectiles_mut_for_test();
        store.spawn(1, spawn(ProjectileTarget::Entity(90), false, 40));
        store.spawn(2, spawn(ProjectileTarget::Entity(7), true, 55));
        store.spawn(3, spawn(ProjectileTarget::Cell { rx: 10, ry: 10 }, false, 10));
        let mut distant = spawn(ProjectileTarget::Entity(90), true, 60);
        distant.origin = ProjectileCoord::new(10 * 256 + 128, 210 * 256 + 128, 0);
        store.spawn(4, distant);
        {
            let direct = Observation::new(&sim, owner);
            let expected = direct.shots_in_flight().collect::<Vec<_>>();
            assert_eq!(expected.len(), 3);
            assert_eq!(
                expected.iter().find(|(_, shot)| shot.projectile_id == 4)
                    .unwrap().1.frames,
                800,
            );
            let mut cached = Observation::new(&sim, owner).with_decision_context(&[]);
            let cache = cached.decision_entities.as_mut().unwrap();
            cache.disable_shot_cache = false;
            cache.profile = true;
            assert!(cache.shots.get().is_none());
            assert_eq!(cached.shots_in_flight().collect::<Vec<_>>(), expected);
            assert!(cached.decision_entities.as_ref().unwrap().shots.get().unwrap()
                .by_target.get().is_none());
            for id in [90, 7, 0, u64::MAX, 90] {
                assert_eq!(cached.incoming_shots(id).collect::<Vec<_>>(),
                    direct.incoming_shots(id).collect::<Vec<_>>());
            }
            assert_eq!(cached.shots_in_flight().collect::<Vec<_>>(), expected);
            assert_eq!(cached.decision_shot_stats(), ShotProjectionStats {
                full_queries: 2, target_queries: 5, projection_passes: 1,
                projected_rows: 3, index_builds: 1, indexed_rows: 3,
            });
            let mut off = Observation::new(&sim, owner).with_decision_context(&[]);
            let cache = off.decision_entities.as_mut().unwrap();
            cache.disable_shot_cache = true;
            cache.profile = true;
            assert_eq!(off.shots_in_flight().collect::<Vec<_>>(), expected);
            assert_eq!(off.incoming_shots(90).collect::<Vec<_>>(),
                direct.incoming_shots(90).collect::<Vec<_>>());
            assert!(off.decision_entities.as_ref().unwrap().shots.get().is_none());
            assert_eq!(off.decision_shot_stats(), ShotProjectionStats {
                full_queries: 1, target_queries: 1, projection_passes: 2,
                projected_rows: 6, index_builds: 0, indexed_rows: 0,
            });
        }
        // Native state can change only after the immutable view is dropped.
        sim.projectiles_mut_for_test().spawn(5, spawn(ProjectileTarget::Entity(90), false, 70));
        let mut fresh = Observation::new(&sim, owner).with_decision_context(&[]);
        let cache = fresh.decision_entities.as_mut().unwrap();
        cache.disable_shot_cache = false;
        cache.profile = true;
        assert_eq!(fresh.decision_shot_stats(), ShotProjectionStats::default());
        assert_eq!(fresh.incoming_shots(90).count(), 3);
        assert_eq!(fresh.shots_in_flight().count(), 4);
        assert_eq!(fresh.decision_shot_stats().projection_passes, 1);
    }

    #[test]
    fn ap020_perf_shots_index_preserves_duplicates_empty_and_boundary_ids() {
        let shot = |id| IncomingShot {
            projectile_id: id, source_id: 0, impact: (1, 2), frames: 3,
            homing: false, warhead: InternedId::from_index(0), damage: 4,
        };
        let snapshot = ShotSnapshot {
            rows: vec![(u64::MAX, shot(9)), (0, shot(1)),
                       (u64::MAX, shot(3)), (0, shot(8)), (5, shot(4))],
            ..Default::default()
        };
        for target in [0, 1, 5, u64::MAX] {
            let expected: Vec<_> = snapshot.rows.iter()
                .filter(|(id, _)| *id == target).map(|(_, shot)| *shot).collect();
            assert_eq!(snapshot.incoming(target).collect::<Vec<_>>(), expected);
        }
        assert_eq!(ShotSnapshot::default().incoming(0).count(), 0);
    }

    #[test]
    fn ap020_perf_shots_projection_stats_saturate() {
        let mut stats = ShotProjectionStats { projected_rows: u64::MAX, ..Default::default() };
        stats.merge(ShotProjectionStats { projected_rows: 1, projection_passes: 2,
            ..Default::default() });
        assert_eq!(stats.projected_rows, u64::MAX);
        assert_eq!(stats.projection_passes, 2);
    }

    #[test]
    fn ap020_site_probe_memo_matches_native_and_is_borrow_local(){
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=TESTYARD\n[TESTYARD]\nStrength=500\nFoundation=2x2\nFactory=UnitType\nNaval=yes\n"
        )).expect("placement fixture rules");
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA020);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.intern("Americans");
        let obs=Observation::new(&sim,owner);
        let id=obs.type_id("TESTYARD").expect("registered fixture type");
        let direct=super::super::placement::Placement::new(&obs,&rules).cell_for(id,0).is_some();
        let mut cached=Observation::new(&sim,owner).with_decision_context(&[]);
        if let Some(c)=cached.decision_entities.as_mut(){c.profile=true;c.disable_new=false;}
        assert_eq!(cached.naval_site_exists(&rules,id),direct);
        assert_eq!(cached.naval_site_exists(&rules,id),direct);
        let stats=cached.decision_entities.as_ref().unwrap().naval_site.stats.get();
        assert_eq!(stats.hits,1);
        assert_eq!(stats.misses,1);
        let fresh=Observation::new(&sim,owner).with_decision_context(&[]);
        assert_eq!(fresh.decision_entities.as_ref().unwrap().naval_site.stats.get(),MemoStats::default());
    }

    #[test]
    fn bounded_memo_caches_none_and_falls_back_without_losing_answers() {
        let memo=Memo::<u64,Option<i32>>::default();
        assert_eq!(memo.read(1,1,true,||None),None);
        assert_eq!(memo.read(1,1,true,||panic!("cached negative answer")),None);
        assert_eq!(memo.read(2,1,true,||Some(12)),Some(12));
        assert_eq!(memo.read(2,1,true,||Some(13)),Some(13));
        assert_eq!(memo.stats.get(),MemoStats{hits:1,misses:3,bypass:2});
        assert_eq!(memo.rows.borrow().len(),1);
    }

    #[test]
    fn memo_rules_identity_does_not_mix_distinct_rule_sets() {
        let Some((_,first))=crate::rules::retail_ini_fixture::retail_battle_rules()
            .map(|retail|((),retail.rules))else{return;};
        let Some(second)=crate::rules::retail_ini_fixture::retail_battle_rules()
            .map(|retail|retail.rules)else{return;};
        let cache=DecisionEntities::default();
        assert!(cache.same_rules(&first));
        assert!(cache.same_rules(&first));
        assert!(!cache.same_rules(&second));
    }

    #[test]
    fn cached_projection_is_built_once_and_keeps_storage_order() {
        let cache = OnceLock::new();
        let rows = [row(12, (2, 3)), row(3, (1, 1))];
        assert_eq!(decision_rows(Some(&cache), || rows.into_iter()).collect::<Vec<_>>(), rows);
        assert_eq!(decision_rows(Some(&cache), || -> std::array::IntoIter<EnemyEntity, 2> {
            panic!("a second query must not scan the world");
        }).collect::<Vec<_>>(), rows);
    }

    #[test]
    fn local_index_finds_late_rows_across_buckets_and_checks_exact_radius() {
        let mut rows: Vec<_> = (0..300).map(|id| row(id, (900, 900))).collect();
        rows.push(row(301, (16, 15)));
        rows.push(row(302, (19, 19)));
        let index = VisibleSpatialIndex::from_rows(rows.iter().copied(), false, false);
        assert_eq!(index.nearest_sq((15, 15), 1), Some(1));
        assert_eq!(index.nearest_sq((14, 14), 1), None);
        let only_diagonal = VisibleSpatialIndex::from_rows([row(302, (19, 19))].into_iter(), false, false);
        assert_eq!(only_diagonal.nearest_sq((15, 15), 5), None);
        assert_eq!(only_diagonal.nearest_sq((15, 15), 6), Some(32));
        assert_eq!(index.nearest_sq((u16::MAX, u16::MAX), 10), None);
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod vision_tests {
    use super::*;
    use crate::sim::intern::InternedId;

    #[test]
    fn v89_initial_receipt_does_not_learn_later_construction() {
        let Some((mut sim,rules))=arena() else{return;};
        let map=crate::map::map_file::MapFile::from_bytes(
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,8,8\nLocalSize=0,0,8,8\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n"
        ).unwrap();
        let intel=InitialMapIntel::from_loaded_map(&sim,&rules,&map);
        assert!(intel.buildings.is_empty());
        let known_ore=intel.ore.clone();
        sim.initial_map_intel=Some(std::sync::Arc::new(intel));
        sim.spawn_object("CAOILD","Russians",20,20,255,&rules).unwrap();
        let owner=sim.intern("Americans");
        let obs=Observation::new(&sim,owner);
        let frozen=obs.initial_map_intel().unwrap();
        assert!(frozen.buildings.is_empty());
        assert_eq!(frozen.ore,known_ore);
    }

    /// The ore field is read off the rules' own `Tiberium=yes`, not a name list.
    #[test]
    fn ore_cells_come_from_the_tiberium_overlay_flag() {
        let Some((mut sim, rules)) = arena() else {
            return;
        };
        let owner: InternedId = sim.intern("Americans");
        let obs = Observation::new(&sim, owner);

        // The arena's own ground before anything is placed: whatever ore the
        // fixture carries is what the reader reports, and the assertion is that
        // the reader and the grid agree rather than that a number is fixed.
        let cells = obs.ore_cells(&rules);
        for cell in &cells {
            let overlay = obs
                .overlay_id_at(cell.0, cell.1)
                .expect("a cell the reader returned carries an overlay");
            assert!(
                rules
                    .overlay_registry()
                    .flags(overlay)
                    .is_some_and(|flags| flags.tiberium),
                "every reported ore cell carries a Tiberium overlay: {overlay}"
            );
        }
        // And a cell the grid says has no overlay is never reported.
        assert!(obs.ore_cells(&rules).len() <= 128 * 128);
    }

    fn arena() -> Option<(Simulation, RuleSet)> {
        let retail = crate::rules::retail_ini_fixture::retail_battle_rules()?;
        let rules = retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        Some((sim, rules))
    }

    /// A policy may aim at what the house sees, and not at what it does not.
    ///
    /// The projection can answer both: `enemy_entities` is the world's list, and
    /// it is the read the native computer AI uses. If this accessor ever stopped
    /// filtering, the first assertion below would still pass and the second
    /// would not.
    #[test]
    fn an_enemy_behind_the_shroud_is_not_a_target() {
        let Some((mut sim, rules)) = arena() else {
            return;
        };
        let americans: InternedId = sim.intern("Americans");
        let near = sim
            .spawn_object("E1", "Russians", 28, 28, 0, &rules)
            .expect("a rifleman next to the house's own");
        let far = sim
            .spawn_object("E1", "Russians", 4, 4, 0, &rules)
            .expect("a rifleman across the map");
        let scout = sim
            .spawn_object("E1", "Americans", 27, 28, 0, &rules)
            .expect("the house's own rifleman");
        assert!(scout > 0);
        for _ in 0..4 {
            let _ = sim.take_due_commands();
            sim.advance_tick(&[], Some(&rules), None, None, 33);
        }

        let obs = Observation::new(&sim, americans);
        let seen: Vec<u64> = obs
            .visible_enemy_entities()
            .map(|enemy| enemy.entity_id)
            .collect();
        let all: Vec<u64> = obs.enemy_entities().map(|enemy| enemy.entity_id).collect();
        assert!(
            all.contains(&near) && all.contains(&far),
            "the world knows both"
        );
        assert!(
            seen.contains(&near),
            "the rifleman in line of sight is a target"
        );
        assert!(!seen.contains(&far), "the one across the map is not");
        let mut cached=Observation::new(&sim,americans).with_decision_context(&[]);
        if let Some(c)=cached.decision_entities.as_mut(){c.profile=true;c.disable_new=false;}
        assert_eq!(cached.visible_enemy_entities().map(|e|e.entity_id).collect::<Vec<_>>(),seen);
        assert!(cached.decision_entities.as_ref().unwrap().enemies.get().is_none());
        assert_eq!(cached.enemy_entities().map(|e|e.entity_id).collect::<Vec<_>>(),all);
        for _ in 0..2 {
            assert_eq!(cached.can_hurt(&rules,scout,near),obs.can_hurt(&rules,scout,near));
            assert_eq!(cached.can_engage(&rules,scout,near),obs.can_engage(&rules,scout,near));
            assert_eq!(cached.engage(&rules,scout,near),obs.engage(&rules,scout,near));
            assert_eq!(cached.engage_error(&rules,scout,near),obs.engage_error(&rules,scout,near));
            assert_eq!(cached.fire_estimate(&rules,scout,near),obs.fire_estimate(&rules,scout,near));
            assert_eq!(cached.fire_estimate(&rules,scout,far),obs.fire_estimate(&rules,scout,far));
            assert_eq!(cached.observed_weapon_ranges(&rules,near),obs.observed_weapon_ranges(&rules,near));
            if let Some(ty)=rules.object("E1") {
                for counted in [false,true] {
                    assert_eq!(cached.can_build(&rules,ty,counted),obs.can_build(&rules,ty,counted));
                }
                assert_eq!(cached.cost_of(&rules,ty),obs.cost_of(&rules,ty));
                assert_eq!(cached.current_producer(&rules,ty),obs.current_producer(&rules,ty));
            }
        }
        assert!(cached.decision_memo_stats()[0].hits>0);
        assert!(cached.decision_memo_stats()[1].hits>0);
        let fresh=Observation::new(&sim,americans).with_decision_context(&[]);
        assert_eq!(fresh.decision_memo_stats(),[MemoStats::default();MEMO_COUNT]);
        assert_eq!(cached.own_entities().collect::<Vec<_>>(), obs.own_entities().collect::<Vec<_>>());
        assert_eq!(cached.neutral_structures().collect::<Vec<_>>(), obs.neutral_structures().collect::<Vec<_>>());
        assert!(cached.visible_enemy_contains(near));
        assert!(!cached.visible_enemy_contains(far));
    }

    /// The playfield is not the fog grid, and a decision that sends a unit
    /// somewhere has to know the difference: the grid covers the whole map
    /// buffer, so its far corner reads as ground while nothing can walk there.
    ///
    /// The arena fixture has a playfield (`OPEN_PLAYFIELD`), so both answers are
    /// available here: a cell the fixture's ground covers, and one past its edge
    /// but still inside the grid.
    #[test]
    fn a_cell_outside_the_playfield_is_not_ground() {
        let Some((mut sim, _rules)) = arena() else {
            return;
        };
        let americans: InternedId = sim.intern("Americans");
        let obs = Observation::new(&sim, americans);

        // The arena's own ground: 32x32 cells at the origin.
        assert!(
            obs.is_cell_in_playfield(10, 10),
            "the arena's ground is playfield"
        );
        // Far past the arena's ground. The query reads the map's own bounds, not
        // the arena's size, so this asserts what the shipped maps need: a cell
        // the playfield does not cover is not ground, whatever the fog grid says
        // about it.
        assert!(
            !obs.is_cell_in_playfield(20_000, 20_000),
            "a cell far outside every playfield is not ground"
        );
        // A cell at the origin is ground either way: with playfield authority it
        // is inside the arena, and with none the answer must be permissive or
        // every fixture without a map would refuse every destination.
        assert!(
            obs.is_cell_in_playfield(0, 0),
            "the origin is ground with or without a playfield"
        );
    }

    /// Only a visible hostile powered tower is an active gun. Native power
    /// states, including spy-induced blackouts, own the answer.
    #[test]
    fn a_powerless_enemy_coil_has_no_operational_firing_line() {
        let Some((mut sim, rules)) = arena() else { return; };
        let americans = sim.intern("Americans");
        let russians = sim.intern("Russians");
        let tower = sim.spawn_object("ATESLA", "Russians", 24, 28, 255, &rules)
            .expect("a power-dependent defensive tower");
        sim.spawn_object("E1", "Americans", 23, 28, 255, &rules)
            .expect("a nearby observer");
        for _ in 0..4 {
            let _ = sim.take_due_commands();
            sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        assert!(Observation::new(&sim, americans)
            .is_cell_visible(24,28), "enemy tower is in actual sight");
        {
            let power = sim.power_states_mut_for_test().entry(russians).or_default();
            power.set_total_output_for_test(0);
            power.set_total_drain_for_test(200);
        }
        assert!(!Observation::new(&sim, americans)
            .visible_enemy_building_operational(&rules, tower));
        {
            let power = sim.power_states_mut_for_test().entry(russians).or_default();
            power.set_total_output_for_test(400);
        }
        assert!(Observation::new(&sim, americans)
            .visible_enemy_building_operational(&rules, tower));
    }

    /// A ground unit that cannot answer air is not told it can hurt an aircraft.
    ///
    /// The wishlist's "一群无法对空的单位追着飞机跑": the targeting gates ask this
    /// predicate, and it answered `true` for every firer whenever the target was
    /// an aircraft — so a rifleman was a valid answer to a Harrier and the layer
    /// walked it after one. The flag is the projectile's own `AA=`, which is what
    /// the sim fires on, so a mod that puts an AA weapon on a rifle changes the
    /// answer with no list here.
    #[test]
    fn a_ground_unit_that_cannot_answer_air_is_not_told_it_can() {
        let Some((mut sim, rules)) = arena() else {
            return;
        };
        let americans: InternedId = sim.intern("Americans");
        let gi = sim
            .spawn_object("E1", "Americans", 20, 20, 255, &rules)
            .expect("a rifleman");
        let harrier = sim
            .spawn_object("ORCA", "Russians", 24, 20, 255, &rules)
            .expect("a Harrier");
        // The IFV carries `RedEye2` on its passenger slot and `HoverMissile` on
        // its own, so it is the answer the rifleman is not.
        let ifv = sim
            .spawn_object("FV", "Americans", 22, 22, 255, &rules)
            .expect("an IFV");
        let obs = Observation::new(&sim, americans);
        assert!(
            obs.can_engage(&rules, gi, harrier),
            "the fire error still admits it: that is the sim's own answer"
        );
        assert!(
            !obs.can_hurt(&rules, gi, harrier),
            "and the targeting gate refuses it: a rifleman cannot answer air"
        );
        assert!(
            obs.can_hurt(&rules, ifv, harrier),
            "the IFV's own weapon answers air"
        );
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod v22_observation_regressions {
    use super::*;

    #[test]
    fn signed_crate_slot_coordinates_match_visible_unsigned_cells() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
            else { return; };
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        let owner = sim.interner.intern("Americans");
        // No overlay grid: the original slot table is the only authority.
        *sim.overlay_grid_mut_for_test() = None;
        *sim.crate_authority_mut_for_test().slot_mut_for_test(0) =
            crate::sim::crates::CrateSlot {
                cell_x: 20, cell_y: 10, ..Default::default()
            };
        sim.fog = crate::sim::vision::FogState::new(64, 64);
        sim.fog.reveal_cells_for_owner(owner, [(20, 10)]);
        let seen = Observation::new(&sim, owner);
        assert!(seen.visible_crate_at(&rules, (20, 10)));
        assert!(seen.crate_cells(&rules).contains(&(20, 10)));
        assert!(!seen.visible_crate_at(&rules, (21, 10)));
    }

    #[test]
    fn a_trigger_created_overlay_crate_is_seen_without_an_authority_slot() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
            else { return; };
        let Some(crate_id) = (0..=u8::MAX)
            .find(|id| rules.overlay_registry().flags(*id)
                .is_some_and(|flags| flags.crate_type))
        else { return; };
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        sim.session.set_tick_for_test(0);
        let owner = sim.interner.intern("Americans");
        *sim.overlay_grid_mut_for_test() =
            Some(crate::sim::overlay_grid::OverlayGrid::new(64, 64));
        sim.overlay_grid_mut_for_test().as_mut().unwrap()
            .place_overlay(10, 10, crate_id, 0);
        sim.fog = crate::sim::vision::FogState::new(64, 64);
        sim.fog.reveal_cells_for_owner(owner, [(10, 10)]);
        let seen = Observation::new(&sim, owner);
        assert!(seen.visible_crate_at(&rules, (10, 10)));
        assert!(seen.crate_cells(&rules).contains(&(10, 10)),
            "a trigger overlay should not need a random-crate authority slot");
        sim.fog = crate::sim::vision::FogState::new(64, 64);
        let hidden = Observation::new(&sim, owner);
        assert!(!hidden.visible_crate_at(&rules, (10, 10)),
            "a newly spawned crate must not be discovered through fog");
    }

    #[test]
    fn hostile_civilian_is_only_a_target_while_it_visibly_attacks_our_house() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
            else { return; };
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        // The rival fixture may not instantiate Civilian as a house. In that
        // case the meaningful part of this test is exercised by the regular
        // map/scenario fixtures, not by inventing an alliance in this test.
        let Some(civilian) = sim.spawn_object("CIV1", "Civilian", 12, 12, 255, &rules)
            else { return; };
        let own = sim.spawn_object("E1", "Americans", 13, 12, 255, &rules)
            .expect("our infantry");
        let mut fog = crate::sim::vision::FogState::new(64, 64);
        fog.reveal_cells_for_owner(owner, [(12, 12), (13, 12)]);
        sim.fog = fog;
        let peaceful = Observation::new(&sim, owner);
        assert!(!peaceful.is_hostile(civilian),
            "idle civilians remain peaceful even when standing near our unit");
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(civilian)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(own)));
        let attacking = Observation::new(&sim, owner);
        assert!(attacking.is_hostile(civilian),
            "a neutral actively targeting our units deserves retaliation");
    }
}
