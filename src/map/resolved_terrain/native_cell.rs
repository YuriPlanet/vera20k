//! Native `MapClass::Get_CellClass` identity: the process-global fallback
//! `CellClass` (shared dummy), the borrowed query that stamps it on misses,
//! and the grid's fixed-index cell reads and writes.

use super::bridge_flags::refresh_runtime_bridge_projection;
use super::*;

/// Live contents of MapClass's one process-global fallback `CellClass`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SharedCellDummySnapshot {
    pub coord: (i32, i32),
    pub level: i8,
    pub slope_type: u8,
    /// Exact modeled subset of `CellClass+0x140`; always masked to `0x1180`.
    pub bridge_flags_0x1180: u32,
}

/// One `MapClass::Get_CellClass` result as consumed by FNPC's isometric
/// projection helper.
///
/// Keeping the signed level and raw bridge subset in one value prevents callers
/// from accidentally performing two dummy-stamping lookups for one native probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellClassProjectionView {
    pub signed_level: i32,
    pub raw_flags_0x1180: u32,
    /// Whether this lookup landed on the shared dummy (and stamped its coord).
    pub missed: bool,
}

/// Send-safe identity handle for MapClass's process-global fallback `CellClass`.
///
/// Active YR owns one object at `0x00ABDC50`. `MapClass::Get_CellClass` at
/// `0x005657A0` and `0x00565730` overwrite only its packed coordinate words at
/// `+0x24`; the independently writable level/slope bytes at `+0x11B/+0x11C`
/// survive those misses. Coordinate/level/slope, overlay identity/state and
/// smudge identity/data each occupy an atomic word; the full flag word has its
/// own authority. Their shared allocation keeps one live identity safe to carry
/// through app loading workers without copying native's global mutable object
/// architecture.
///
/// The Dummy is saved simulation state ([`SavedSharedCellDummy`]) written
/// through `&self`, because a miss stamp is part of the lookup itself: every
/// `Get_CellClass` port ([`NativeCellQuery::lookup`],
/// [`ResolvedTerrainGrid::native_cell_identity`] and their callers) is a
/// query, reached through `&ResolvedTerrainGrid` or `&Simulation` from the
/// simulation, the path and target batches on the worker pool, and the
/// presentation and input. A retained `NativeCellIdentity::Dummy` reads the
/// latest stamp, as native's aliased object does, so the code that reads a
/// Dummy and the code that stamps it must reach the same object; owning it
/// by `&mut` would make every map read exclusive.
///
/// The rules:
/// - Only the simulation thread stamps or writes the canonical Dummy.
/// - A pooled task, and a presentation or input read of the live simulation,
///   that can miss runs inside [`Self::detached`] (or
///   [`Self::detached_stamps`]), which keeps its stamps on its own thread, or
///   queries through [`NativeCellQuery::isolated`], which stamps a fork.
/// - The game draw (`render_game`) holds the process's Dummy detached on its
///   thread for the whole draw, a backstop for a draw lookup of the live
///   world that misses. Its pooled tasks still keep the rule above, and no
///   simulation frame runs inside it.
/// - Only stamps are private to a detached run. Every other word (flags,
///   anchor, overlay, smudge, tube, neighbour count, level) is written by
///   code that holds `&mut` of the grid, an overlay, smudge or occupation
///   owner or the Simulation, or by map load on a Dummy no task holds.
///
/// A task that broke them would race on saved state, and peers would
/// desync. The client crate's `architecture_guards::shared_state::
/// pool_entries_say_how_their_tasks_treat_the_cell_dummy` pins every engine
/// file that enters the worker pool, each with what its tasks do about the
/// Dummy, so a new parallel caller has to say which rule it follows.
#[derive(Debug, Clone)]
pub struct SharedCellDummy {
    state: Arc<SharedCellDummyState>,
}

#[derive(Debug)]
struct SharedCellDummyState {
    cell: AtomicU64,
    /// CellClass+0xEC; ctor47BC93 sets Clear0, ordinary misses retain it.
    land_type: AtomicI32,
    /// Complete CellClass+0x140, including the setter's bit0x10000.
    raw_flags: AtomicU32,
    /// CellClass+0x2C: 0=null, 1=shared dummy, real storage index+2 otherwise.
    native_anchor: AtomicU64,
    /// Low dword is signed Cell+0x44 identity; bits 32..39 are Cell+0x11E.
    overlay: AtomicU64,
    /// Low dword is signed Cell+0x48 SmudgeTypeIndex; bits 32..39 are
    /// Cell+0x11F SmudgeData, as `SmudgeTypeClass::Place @ 0x006B6080`
    /// (`SmudgeGrid::write_footprint`) leaves them.
    smudge: AtomicU64,
    /// CellClass+0x116, written even when ReadTubesINI resolves a dummy cell.
    tube_index: AtomicI16,
    /// Retained wrapping CellClass+122; ctor47BD34 initializes zero.
    neighbor_count: AtomicU8,
}

/// Exact continuation of the fallback Cell, independent of its process identity.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct SavedSharedCellDummy {
    cell: u64,
    land_type: i32,
    raw_flags: u32,
    native_anchor: Option<NativeCellIdentity>,
    overlay: u64,
    smudge: u64,
    tube_index: i16,
    neighbor_count: u8,
}

thread_local! {
    /// The Dummy word this thread has detached; see
    /// [`SharedCellDummy::detached`].
    static DETACHED_CELL: std::cell::Cell<Option<DetachedWord>> =
        const { std::cell::Cell::new(None) };
    /// Optional client-thread write guard for one live process Dummy: writes to
    /// its canonical state require an explicit [`SharedCellDummy::attach_canonical`]
    /// scope (or private [`SharedCellDummy::detach`] / [`NativeCellQuery::isolated`]).
    static CANONICAL_WRITE_GUARD: std::cell::Cell<Option<CanonicalGuardState>> =
        const { std::cell::Cell::new(None) };
}

static UNGUARDED_CANONICAL_WRITE_LOGGED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Copy)]
struct CanonicalGuardState {
    address: usize,
    attach_depth: u32,
}

/// Active client-thread guard returned by [`SharedCellDummy::guard_canonical_writes`].
/// While live on this thread, unattached canonical writes to that Dummy trip a
/// debug assertion in development builds and are dropped in release builds so a
/// missed client read path cannot diverge multiplayer state.
#[must_use = "dropping the guard ends client-thread write protection at once"]
pub struct CanonicalWriteGuard {
    enclosing: Option<CanonicalGuardState>,
    /// The guard is this thread's: it never moves to another.
    _thread: std::marker::PhantomData<*const ()>,
}

impl Drop for CanonicalWriteGuard {
    #[inline]
    fn drop(&mut self) {
        CANONICAL_WRITE_GUARD.set(self.enclosing);
    }
}

/// Explicit simulation-write scope returned by [`SharedCellDummy::attach_canonical`].
/// Permits canonical writes to the guarded Dummy on this thread until dropped,
/// temporarily suspending any enclosing [`SharedCellDummy::detach`] run on the
/// same Dummy so canonical reads and writes target the live fallback cell.
#[must_use = "dropping the run ends canonical write permission at once"]
pub struct CanonicalAttachRun {
    address: usize,
    attached: bool,
    suspended_detached: Option<DetachedWord>,
    /// The run is this thread's: it never moves to another.
    _thread: std::marker::PhantomData<*const ()>,
}

impl Drop for CanonicalAttachRun {
    #[inline]
    fn drop(&mut self) {
        if let Some(suspended) = self.suspended_detached {
            debug_assert!(
                DETACHED_CELL.get().is_none(),
                "CanonicalAttachRun dropped while an inner DetachedRun was still active"
            );
            DETACHED_CELL.set(Some(suspended));
        }
        if self.attached
            && let Some(state) = CANONICAL_WRITE_GUARD.get()
            && state.address == self.address
        {
            CANONICAL_WRITE_GUARD.set(Some(CanonicalGuardState {
                attach_depth: state.attach_depth.saturating_sub(1),
                ..state
            }));
        }
    }
}

// The engine's tests build this crate with `test-support`, not `cfg(test)`.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Test builds: the Dummy, by its state's address, whose stamps this
    /// thread records, and the stamps so far; see
    /// [`SharedCellDummy::trace_stamps`].
    static STAMP_TRACE: std::cell::RefCell<Option<(usize, Vec<(i16, i16)>)>> =
        const { std::cell::RefCell::new(None) };
}

/// An open [`SharedCellDummy::detach`] run of this thread. Dropping it ends
/// the run and resumes the enclosing one, if any.
#[must_use = "dropping the run ends it at once"]
pub struct DetachedRun {
    enclosing: Option<DetachedWord>,
    address: usize,
    initial_word: u64,
    /// The run is this thread's: it never moves to another.
    _thread: std::marker::PhantomData<*const ()>,
}

struct ScopeResetGuard {
    address: usize,
    initial_word: u64,
}

impl Drop for ScopeResetGuard {
    #[inline]
    fn drop(&mut self) {
        if DETACHED_CELL.get().is_some_and(|w| w.touched) {
            DETACHED_CELL.set(Some(DetachedWord {
                address: self.address,
                word: self.initial_word,
                changed: false,
                touched: false,
            }));
        }
    }
}

impl DetachedRun {
    /// Run `work` as one isolated item inside an already-open [`DetachedRun`],
    /// avoiding per-item TLS push/pop and atomic loads when `work` does not
    /// stamp the Dummy. Resets the detached word only if `work` touched it.
    #[inline]
    pub fn scope_detached<R>(&mut self, work: impl FnOnce() -> R) -> R {
        self.scope_touches(work).0
    }

    /// Run `work` as one isolated item inside an already-open [`DetachedRun`],
    /// returning `(result, changed)` as [`SharedCellDummy::detached_stamps`]
    /// does, while resetting the detached word only if `work` touched it.
    #[inline]
    pub fn scope_stamps<R>(&mut self, work: impl FnOnce() -> R) -> (R, bool) {
        let (result, changed, _) = self.scope_touches(work);
        (result, changed)
    }

    /// Run `work` as one isolated item inside an already-open [`DetachedRun`],
    /// returning `(result, changed, touched)` as
    /// [`SharedCellDummy::detached_touches`] does, while resetting the
    /// detached word only if `work` touched it (including on unwind).
    #[inline]
    pub fn scope_touches<R>(&mut self, work: impl FnOnce() -> R) -> (R, bool, bool) {
        debug_assert!(DETACHED_CELL.get().is_some_and(|w| {
            w.address == self.address && w.word == self.initial_word && !w.changed && !w.touched
        }));
        let guard = ScopeResetGuard {
            address: self.address,
            initial_word: self.initial_word,
        };
        let result = work();
        let run = DETACHED_CELL.get();
        let changed = run.is_some_and(|w| w.changed);
        let touched = run.is_some_and(|w| w.touched);
        drop(guard);
        (result, changed, touched)
    }
}

impl Drop for DetachedRun {
    #[inline]
    fn drop(&mut self) {
        DETACHED_CELL.set(self.enclosing);
    }
}

/// A detached run's private copy of one Dummy's packed cell word.
#[derive(Clone, Copy)]
struct DetachedWord {
    /// The Dummy, by its state's address.
    address: usize,
    word: u64,
    /// A stamp changed `word` since the run began.
    changed: bool,
    /// Something wrote `word` since the run began, changing it or not.
    touched: bool,
}

/// One native map-query identity domain. Bulk terrain is borrowed; input
/// producers fork only the small fallback CellClass and retain it across every
/// nested miss. Cloning ResolvedTerrainGrid would share its canonical Dummy.
/// A canonical query borrows the map's Dummy: cloning its `Arc` per query
/// would make every parallel path search contend on one reference count.
#[derive(Debug)]
pub struct NativeCellQuery<'a> {
    terrain: &'a ResolvedTerrainGrid,
    dummy: std::borrow::Cow<'a, SharedCellDummy>,
}

/// MapClass's shared LocalSize iterator words +11C/+120. The simulation
/// hosts one cursor across synchronous callbacks; query/terrain clones do
/// not own copies of its traversal. This differs from the allocated-cell
/// iterator578350/578290 below, whose null pointer terminates the scan.
///
/// Original reset578850 and next578710, called by RevealZone6E11C0.
/// Executed controls: tools/spatial_oracle/trigger_reveal_zone.json.
#[derive(Debug, Clone, Copy)]
pub struct NativeLocalCellCursor {
    x: i32,
    y: i32,
}

impl NativeLocalCellCursor {
    pub fn reset(bounds: PlayfieldBounds) -> Self {
        Self {
            x: bounds.off_fc.wrapping_add(bounds.off_100).wrapping_add(1),
            y: bounds
                .base
                .wrapping_sub(bounds.off_fc)
                .wrapping_add(bounds.off_100),
        }
    }

    /// Advance before mode1 membership and return the second fixed512 cell
    /// lookup, including the canonical Dummy on null. Bounds are current for
    /// this synchronous next call; the caller reloads them after callbacks.
    /// Terminal null retains both words and the last Dummy stamp.
    pub fn next_in_query(
        &mut self,
        bounds: PlayfieldBounds,
        query: &NativeCellQuery<'_>,
    ) -> Option<NativeCellIdentity> {
        let limit = bounds
            .off_100
            .wrapping_add(bounds.off_108)
            .wrapping_mul(2)
            .wrapping_add(bounds.base)
            .wrapping_add(12);
        let threshold = bounds
            .off_fc
            .wrapping_add(bounds.off_104)
            .wrapping_mul(2)
            .wrapping_sub(bounds.base)
            .wrapping_sub(2);
        while self.x.wrapping_add(self.y) <= limit {
            let candidate = (self.x as i16, self.y as i16);
            if self.x.wrapping_sub(self.y) < threshold {
                self.x = self.x.wrapping_add(1);
                self.y = self.y.wrapping_sub(1);
            } else {
                let odd = self
                    .x
                    .wrapping_sub(bounds.base)
                    .wrapping_add(self.y)
                    .wrapping_sub(1)
                    & 1
                    != 0;
                let adjustment = bounds.off_104.wrapping_sub(if odd { 2 } else { 1 });
                self.x = self.x.wrapping_sub(adjustment);
                self.y = self.y.wrapping_add(adjustment);
                if odd {
                    self.y = self.y.wrapping_add(1);
                } else {
                    self.x = self.x.wrapping_add(1);
                }
            }
            let (level, slope) = query.ground_fields(query.lookup(candidate));
            if bounds.contains_height_aware_packed(
                i32::from(candidate.0),
                i32::from(candidate.1),
                level as i8,
                slope,
            ) {
                return Some(query.lookup(candidate));
            }
        }
        None
    }
}

/// Allocated Map+10C/+110/+114 traversal, separate from LocalSize+11C/+120.
/// Original578350/578290. Null returns retain the advanced cursor; a Rust
/// Iterator adapter may fuse after null, but nested simulation users must
/// share these live words and must not add a native terminal flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeAllocatedCellCursor {
    x: i32,
    y: i32,
    remaining: i32,
}

impl NativeAllocatedCellCursor {
    pub fn reset(size_width: i32) -> Self {
        Self {
            x: 1,
            y: size_width,
            remaining: size_width.wrapping_sub(1),
        }
    }

    /// The cursor at `(x, y)` with `remaining` cells left in its row.
    pub(super) fn at(x: i32, y: i32, remaining: i32) -> Self {
        Self { x, y, remaining }
    }

    pub fn next_in_terrain(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        size_width: i32,
    ) -> Option<NativeCellIdentity> {
        let grid = terrain.cell_grid();
        let index = self.y.wrapping_shl(grid.shift()).wrapping_add(self.x);
        let selected = grid
            .coord_from_index(i64::from(index))
            .and_then(|(x, y)| terrain.canonical_cell_index(x, y))
            .map(NativeCellIdentity::Real);
        self.advance(size_width);
        selected
    }

    /// The coordinate the cursor stands on, then [`Self::advance`]: the walk
    /// without its cell lookup, for the Size diamond's walk, which knows where
    /// `Next`'s null falls (`map::playfield::SizeDiamond::allocated_cells`).
    pub(crate) fn take_coord(&mut self, size_width: i32) -> (i32, i32) {
        let at = (self.x, self.y);
        self.advance(size_width);
        at
    }

    /// Next578290's step past the current position.
    pub(super) fn advance(&mut self, size_width: i32) {
        if self.remaining != 0 {
            self.x = self.x.wrapping_add(1);
            self.y = self.y.wrapping_sub(1);
            self.remaining = self.remaining.wrapping_sub(1);
        } else {
            (self.x, self.y) = (self.y, self.x);
            if self
                .x
                .wrapping_sub(size_width)
                .wrapping_sub(1)
                .wrapping_add(self.y)
                & 1
                == 0
            {
                self.remaining = size_width.wrapping_sub(2);
                self.x = self.x.wrapping_add(1);
            } else {
                self.remaining = size_width.wrapping_sub(1);
                self.y = self.y.wrapping_add(1);
            }
        }
    }
}

impl<'a> NativeCellQuery<'a> {
    /// Simulation queries retain the map's one live fallback identity. The
    /// same nested query APIs also serve isolated ordinary input producers.
    #[inline]
    pub fn canonical(terrain: &'a ResolvedTerrainGrid) -> Self {
        Self {
            terrain,
            dummy: std::borrow::Cow::Borrowed(&terrain.shared_cell_dummy),
        }
    }

    pub fn isolated(terrain: &'a ResolvedTerrainGrid) -> Self {
        Self {
            terrain,
            dummy: std::borrow::Cow::Owned(terrain.shared_cell_dummy.fork_query_identity()),
        }
    }

    /// A simulation lookup driven by one client's input (PlayerPtr, the
    /// selection). Offline games and their replays share that input, so a
    /// miss stamps the shared Dummy (`0x00ABDC50`) as native does. VERA
    /// network adaptation: peers differ in it, so a network game stamps a
    /// fork, whose coordinate no retained target reads.
    pub fn for_local_input(terrain: &'a ResolvedTerrainGrid, network: bool) -> Self {
        if network {
            Self::isolated(terrain)
        } else {
            Self::canonical(terrain)
        }
    }

    #[inline]
    pub fn terrain(&self) -> &'a ResolvedTerrainGrid {
        self.terrain
    }
    pub fn dummy(&self) -> SharedCellDummy {
        self.dummy.as_ref().clone()
    }

    #[inline]
    pub fn lookup(&self, coord: (i16, i16)) -> NativeCellIdentity {
        self.terrain
            .native_fixed_cell_index(coord.0, coord.1)
            .map_or_else(
                || {
                    self.dummy
                        .stamp_coord(i32::from(coord.0), i32::from(coord.1));
                    NativeCellIdentity::Dummy
                },
                NativeCellIdentity::Real,
            )
    }

    #[inline]
    pub fn lookup_world(&self, x: i32, y: i32) -> NativeCellIdentity {
        if let Some(real) = self.find_world(x, y) {
            return NativeCellIdentity::Real(real);
        }
        self.dummy
            .stamp_coord(i32::from((x / 256) as i16), i32::from((y / 256) as i16));
        NativeCellIdentity::Dummy
    }

    /// The real cell [`Self::lookup_world`] answers at `(x, y)`, without the
    /// stamp its miss leaves: `None` where it would answer the Dummy. A
    /// caller learns here whether a lookup it repeats would stamp anything.
    #[inline]
    pub fn find_world(&self, x: i32, y: i32) -> Option<usize> {
        let width = self.terrain.width;
        let height = self.terrain.height;
        if x >= 0
            && y >= 0
            && width <= crate::map::cell_index::MAX_CELL_SIDE
            && height <= crate::map::cell_index::MAX_CELL_SIDE
        {
            let cx = (x >> 8) as u32;
            let cy = (y >> 8) as u32;
            if cx < u32::from(width) && cy < u32::from(height) {
                let index = (cy as usize) * usize::from(width) + (cx as usize);
                let fast = (index < self.terrain.cells.len()
                    && self
                        .terrain
                        .native_allocated
                        .as_deref()
                        .is_none_or(|mask| mask.get(index).copied().unwrap_or(false)))
                .then_some(index);
                #[cfg(debug_assertions)]
                {
                    let (dx, dy) = (x / 256, y / 256);
                    let grid = self.terrain.cell_grid();
                    let lin = dy.wrapping_shl(grid.shift()).wrapping_add(dx);
                    let slow = grid
                        .coord_from_index(i64::from(lin))
                        .and_then(|(rx, ry)| self.terrain.canonical_cell_index(rx, ry));
                    debug_assert_eq!(fast, slow, "find_world fast path mismatch at ({x}, {y})");
                }
                return fast;
            }
        }
        let (x, y) = (x / 256, y / 256);
        let grid = self.terrain.cell_grid();
        let index = y.wrapping_shl(grid.shift()).wrapping_add(x);
        let (rx, ry) = grid.coord_from_index(i64::from(index))?;
        self.terrain.canonical_cell_index(rx, ry)
    }

    #[inline]
    pub fn coord(&self, cell: NativeCellIdentity) -> (i16, i16) {
        match cell {
            NativeCellIdentity::Real(_) => self.terrain.native_cell_coord(cell),
            NativeCellIdentity::Dummy => {
                let (x, y) = self.dummy.snapshot().coord;
                (x as i16, y as i16)
            }
        }
    }

    /// CellClass::GetAdjacentCell481810: re-read the retained cell's current
    /// packed coordinate before lookup. A Dummy center can be stamped by each
    /// neighbor lookup; retaining only its initial coordinate loses that order.
    #[inline]
    pub fn neighbor(&self, cell: NativeCellIdentity, direction: usize) -> NativeCellIdentity {
        let Some(&(dx, dy)) = crate::util::direction::DIRECTION_DELTAS.get(direction) else {
            return cell;
        };
        let (x, y) = self.coord(cell);
        self.lookup((x.wrapping_add(dx as i16), y.wrapping_add(dy as i16)))
    }

    #[inline]
    pub fn ground_fields(&self, cell: NativeCellIdentity) -> (u8, u8) {
        match cell {
            NativeCellIdentity::Real(_) => self.terrain.native_cell_ground_fields(cell),
            NativeCellIdentity::Dummy => {
                let state = self.dummy.snapshot();
                (state.level as u8, state.slope_type)
            }
        }
    }

    #[inline]
    pub fn flags(&self, cell: NativeCellIdentity) -> u32 {
        match cell {
            NativeCellIdentity::Real(_) => self.terrain.native_cell_flags(cell),
            NativeCellIdentity::Dummy => self.dummy.raw_flags(),
        }
    }

    /// This query's fallback CellClass+44, without another lookup or dummy
    /// replacement. A real cell's identity belongs to the simulation's
    /// OverlayGrid.
    pub fn dummy_overlay_identity(&self) -> i32 {
        self.dummy.overlay_identity_state().0
    }

    /// CellClass+EC through an already retained allocation identity. Reading
    /// Land must not perform another lookup or replace the shared Dummy.
    #[inline]
    pub fn land_type(&self, cell: NativeCellIdentity) -> i32 {
        match cell {
            NativeCellIdentity::Real(index) => {
                i32::from(self.terrain.cells.hot_cell(index).land_type)
            }
            NativeCellIdentity::Dummy => self.dummy.land_type(),
        }
    }

    #[inline]
    pub fn projection_view(&self, x: i32, y: i32) -> CellClassProjectionView {
        let cell = self.lookup((x as i16, y as i16));
        CellClassProjectionView {
            signed_level: i32::from(self.ground_fields(cell).0 as i8),
            raw_flags_0x1180: self.flags(cell) & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
            missed: matches!(cell, NativeCellIdentity::Dummy),
        }
    }
}

const SHARED_DUMMY_DEFAULT_OVERLAY: u64 = u32::MAX as u64;

/// Constructor `0x0047BC24` (+0x48 = -1) and `0x0047BD22` (+0x11F = 0).
const SHARED_DUMMY_DEFAULT_SMUDGE: u64 = u32::MAX as u64;

impl Default for SharedCellDummy {
    fn default() -> Self {
        Self::fresh()
    }
}

impl SharedCellDummy {
    pub fn fresh() -> Self {
        Self {
            state: Arc::new(SharedCellDummyState {
                cell: AtomicU64::new(0),
                land_type: AtomicI32::new(0),
                raw_flags: AtomicU32::new(0),
                native_anchor: AtomicU64::new(0),
                overlay: AtomicU64::new(SHARED_DUMMY_DEFAULT_OVERLAY),
                smudge: AtomicU64::new(SHARED_DUMMY_DEFAULT_SMUDGE),
                tube_index: AtomicI16::new(-1),
                neighbor_count: AtomicU8::new(0),
            }),
        }
    }

    /// Input queries borrow bulk map state but must not mutate the simulation's
    /// retained fallback identity. Copy every modeled byte, not just the
    /// coordinate/height snapshot, and keep one identity for the whole query.
    pub fn fork_query_identity(&self) -> Self {
        Self {
            state: Arc::new(SharedCellDummyState {
                cell: AtomicU64::new(self.cell_word()),
                land_type: AtomicI32::new(self.land_type()),
                raw_flags: AtomicU32::new(self.state.raw_flags.load(Ordering::Relaxed)),
                native_anchor: AtomicU64::new(self.state.native_anchor.load(Ordering::Relaxed)),
                overlay: AtomicU64::new(self.state.overlay.load(Ordering::Relaxed)),
                smudge: AtomicU64::new(self.state.smudge.load(Ordering::Relaxed)),
                tube_index: AtomicI16::new(self.state.tube_index.load(Ordering::Relaxed)),
                neighbor_count: AtomicU8::new(self.neighbor_count()),
            }),
        }
    }

    pub fn saved_continuation(&self) -> SavedSharedCellDummy {
        SavedSharedCellDummy {
            // Always persist the live canonical word, never a thread-local
            // detached scratch copy (for example, a quicksave fired from a
            // detached hotkey).
            cell: self.state.cell.load(Ordering::Relaxed),
            land_type: self.land_type(),
            raw_flags: self.raw_flags(),
            native_anchor: self.native_anchor(),
            overlay: self.state.overlay.load(Ordering::Relaxed),
            smudge: self.state.smudge.load(Ordering::Relaxed),
            tube_index: self.raw_tube_index(),
            neighbor_count: self.neighbor_count(),
        }
    }

    pub fn restore_saved_continuation(
        &self,
        saved: SavedSharedCellDummy,
        terrain: &ResolvedTerrainGrid,
    ) -> Result<(), &'static str> {
        if let Some(NativeCellIdentity::Real(index)) = saved.native_anchor
            && !terrain
                .cells()
                .get(index)
                .is_some_and(|cell| terrain.cell(cell.rx, cell.ry).is_some())
        {
            return Err("fallback Cell anchor is not allocated");
        }
        if u8::try_from(saved.land_type)
            .ok()
            .and_then(LandType::from_index)
            .is_none()
        {
            return Err("fallback Cell LandType is invalid");
        }
        if ((saved.cell >> 40) as u8) > super::build::MAX_TMP_RAMP_TYPE {
            return Err("fallback Cell slope is outside the native table");
        }
        self.apply_saved_continuation(saved);
        Ok(())
    }

    /// Every modeled byte, as [`Self::fork_query_identity`] copies them: a test
    /// fixture keys a cache on the Dummy state its cached work starts from.
    #[cfg(any(test, feature = "test-support"))]
    pub fn state_words(&self) -> [u64; 8] {
        [
            self.cell_word(),
            u64::from(self.land_type() as u32),
            u64::from(self.state.raw_flags.load(Ordering::Relaxed)),
            self.state.native_anchor.load(Ordering::Relaxed),
            self.state.overlay.load(Ordering::Relaxed),
            self.state.smudge.load(Ordering::Relaxed),
            u64::from(self.raw_tube_index() as u16),
            u64::from(self.neighbor_count()),
        ]
    }

    /// Reconstruct the modeled fields in place at the native Resize boundary.
    ///
    /// `MapClass::Resize @ 0x00565C10` unconditionally calls
    /// `CellClass::Constructor @ 0x0047BBF0` on the fixed dummy object at
    /// `0x00ABDC50` (`0x005670E7..0x005670F2`). The address survives, while
    /// coordinate `+0x24`, level `+0x11B`, slope `+0x11C`, and modeled
    /// `+0x140 & 0x1180` bridge bits return to zero, while overlay identity
    /// returns to signed `-1` and OverlayData to zero. Raw Tube index+0x116
    /// returns to-1 at47BC48 (PHASE3_TUBE_HIERARCHY_20260910.md). SmudgeTypeIndex
    /// +0x48 returns to `-1` (`0x0047BC24`) and SmudgeData +0x11F to zero
    /// (`0x0047BD22`). Other constructor-owned fields are not represented by
    /// this handle yet.
    pub fn reconstruct_for_map_resize(&self) {
        if !self.require_canonical_write("reconstruct_for_map_resize") {
            return;
        }
        self.state.cell.store(0, Ordering::Relaxed);
        self.state.land_type.store(0, Ordering::Relaxed);
        // Constructor47BBF0: AND FF800000 at47BCE1; preserve upper residue.
        self.state
            .raw_flags
            .fetch_and(0xff80_0000, Ordering::Relaxed);
        self.state.native_anchor.store(0, Ordering::Relaxed);
        self.state.tube_index.store(-1, Ordering::Relaxed);
        self.state.neighbor_count.store(0, Ordering::Relaxed);
        self.state
            .overlay
            .store(SHARED_DUMMY_DEFAULT_OVERLAY, Ordering::Relaxed);
        self.state
            .smudge
            .store(SHARED_DUMMY_DEFAULT_SMUDGE, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> SharedCellDummySnapshot {
        let packed = self.cell_word();
        SharedCellDummySnapshot {
            coord: (
                i32::from((packed as u16) as i16),
                i32::from(((packed >> 16) as u16) as i16),
            ),
            level: ((packed >> 32) as u8) as i8,
            slope_type: (packed >> 40) as u8,
            bridge_flags_0x1180: self.raw_flags() & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
        }
    }

    pub fn neighbor_count(&self) -> u8 {
        self.state.neighbor_count.load(Ordering::Relaxed)
    }

    pub fn land_type(&self) -> i32 {
        self.state.land_type.load(Ordering::Relaxed)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_land_type(&self, land_type: i32) {
        self.state.land_type.store(land_type, Ordering::Relaxed);
    }

    pub fn adjust_neighbor_count(&self, add: bool) {
        if !self.require_canonical_write("adjust_neighbor_count") {
            return;
        }
        self.state
            .neighbor_count
            .fetch_add(if add { 1 } else { u8::MAX }, Ordering::Relaxed);
    }

    pub fn raw_tube_index(&self) -> i16 {
        self.state.tube_index.load(Ordering::Relaxed)
    }

    pub fn write_raw_tube_index(&self, index: i16) {
        if !self.require_canonical_write("write_raw_tube_index") {
            return;
        }
        self.state.tube_index.store(index, Ordering::Relaxed);
    }

    /// Publish an already validated post-Resize candidate onto the retained
    /// process identity. Preserve its later lookup effects; do not reset twice.
    pub fn adopt_prepared_load_state(&self, prepared: &Self) {
        self.apply_saved_continuation(prepared.saved_continuation());
    }

    fn apply_saved_continuation(&self, saved: SavedSharedCellDummy) {
        if !self.require_canonical_write("apply_saved_continuation") {
            return;
        }
        self.state
            .land_type
            .store(saved.land_type, Ordering::Relaxed);
        self.state.cell.store(saved.cell, Ordering::Relaxed);
        self.state.overlay.store(saved.overlay, Ordering::Relaxed);
        self.state.smudge.store(saved.smudge, Ordering::Relaxed);
        self.write_raw_flags(saved.raw_flags);
        self.write_native_anchor(saved.native_anchor);
        self.state
            .neighbor_count
            .store(saved.neighbor_count, Ordering::Relaxed);
        self.write_raw_tube_index(saved.tube_index);
    }

    /// Stamp only CellClass+0x24, preserving the live level and slope bytes.
    pub fn stamp_coord(&self, x: i32, y: i32) {
        #[cfg(any(test, feature = "test-support"))]
        {
            STAMP_TRACE.with_borrow_mut(|trace| {
                if let Some((address, stamps)) = trace
                    && *address == self.address()
                {
                    stamps.push((x as i16, y as i16));
                }
            });
        }
        let coord = u64::from(x as i16 as u16) | (u64::from(y as i16 as u16) << 16);
        self.update_cell_word(|current| (current & !0xffff_ffff) | coord);
    }

    /// Test builds: `work`'s result and each coordinate it stamped on this
    /// Dummy from this thread, in order and with repeats, in a detached run
    /// or not.
    #[cfg(any(test, feature = "test-support"))]
    pub fn trace_stamps<R>(&self, work: impl FnOnce() -> R) -> (R, Vec<(i16, i16)>) {
        let enclosing = STAMP_TRACE.replace(Some((self.address(), Vec::new())));
        let result = work();
        let traced = STAMP_TRACE.replace(enclosing);
        (result, traced.map(|(_, stamps)| stamps).unwrap_or_default())
    }

    /// Run `work` with this Dummy's packed coordinate/level/slope word private
    /// to the current thread: its stamps and reads use a copy of the shared
    /// word taken now, and the shared word stays as it is. Path searches and
    /// target scans running side by side (`movement::path_batch`,
    /// `techno_ai::scan_batch`, `greatest_threat::flat_scores`) stamp
    /// through it, so they neither race on the Dummy nor change what later
    /// lookups on the simulation thread see.
    ///
    /// A run starts from the shared word also inside another run on this
    /// thread: a worker waiting on nested parallel work can run another
    /// task there, so starting from the enclosing copy would make a run's
    /// start depend on where it landed. The enclosing copy resumes after.
    ///
    /// Only the coordinate/level/slope word is private to the run: work
    /// inside it may read the other words but must not write them (see the
    /// type's rules). The run finds its copy by this Dummy's address, so a
    /// query that stamps a fork ([`NativeCellQuery::isolated`]) is not
    /// redirected.
    #[inline]
    pub fn detached<R>(&self, work: impl FnOnce() -> R) -> R {
        self.detached_stamps(work).0
    }

    /// [`Self::detached`], also answering whether a stamp changed the
    /// private copy at any point, even when a later one restored it: work
    /// nested side by side in the run started from the shared word, where
    /// one by one it would have seen the change.
    #[inline]
    pub fn detached_stamps<R>(&self, work: impl FnOnce() -> R) -> (R, bool) {
        let _run = self.detach();
        let result = work();
        let changed = DETACHED_CELL.get().is_some_and(|run| run.changed);
        (result, changed)
    }

    /// [`Self::detached_stamps`], also answering whether `work` wrote the
    /// word at all, even with the value its copy held: run one by one, from
    /// whatever word the work before it left, the same write could change
    /// the shared word.
    #[inline]
    pub fn detached_touches<R>(&self, work: impl FnOnce() -> R) -> (R, bool, bool) {
        let _run = self.detach();
        let result = work();
        let run = DETACHED_CELL.get();
        (
            result,
            run.is_some_and(|run| run.changed),
            run.is_some_and(|run| run.touched),
        )
    }

    /// A [`Self::detached`] run held open until the returned value drops,
    /// for work that is several steps rather than one closure. Runs end in
    /// the reverse of the order they began.
    #[inline]
    pub fn detach(&self) -> DetachedRun {
        let address = self.address();
        let initial_word = self.state.cell.load(Ordering::Relaxed);
        let run = DetachedWord {
            address,
            word: initial_word,
            changed: false,
            touched: false,
        };
        DetachedRun {
            enclosing: DETACHED_CELL.replace(Some(run)),
            address,
            initial_word,
            _thread: std::marker::PhantomData,
        }
    }

    #[inline]
    fn address(&self) -> usize {
        Arc::as_ptr(&self.state) as usize
    }

    /// Whether this thread's open detached run ([`Self::detach`]) is this
    /// Dummy's, so a stamp made here writes the run's word, not the Dummy.
    pub fn detached_on_this_thread(&self) -> bool {
        DETACHED_CELL
            .get()
            .is_some_and(|run| run.address == self.address())
    }

    /// Arm the client-thread canonical write guard for this Dummy until the
    /// returned [`CanonicalWriteGuard`] drops. While armed on this thread,
    /// canonical writes require an explicit [`Self::attach_canonical`] scope;
    /// private [`Self::detach`] runs and [`NativeCellQuery::isolated`] forks
    /// remain permitted.
    #[inline]
    pub fn guard_canonical_writes(&self) -> CanonicalWriteGuard {
        let enclosing = CANONICAL_WRITE_GUARD.replace(Some(CanonicalGuardState {
            address: self.address(),
            attach_depth: 0,
        }));
        CanonicalWriteGuard {
            enclosing,
            _thread: std::marker::PhantomData,
        }
    }

    /// Explicitly permit canonical writes to this Dummy on the current thread
    /// for the duration of a simulation tick, map load/resize, save restore, or
    /// offline cheat. Temporarily suspends any enclosing [`Self::detach`] run on
    /// the same Dummy so canonical reads and writes target the live fallback
    /// cell instead of thread-local scratch, restoring it on drop. Nestable in
    /// LIFO order.
    #[inline]
    pub fn attach_canonical(&self) -> CanonicalAttachRun {
        let address = self.address();
        let suspended_detached = match DETACHED_CELL.get() {
            Some(run) if run.address == address => {
                DETACHED_CELL.set(None);
                Some(run)
            }
            _ => None,
        };
        let attached = match CANONICAL_WRITE_GUARD.get() {
            Some(state) if state.address == address => {
                CANONICAL_WRITE_GUARD.set(Some(CanonicalGuardState {
                    attach_depth: state.attach_depth.saturating_add(1),
                    ..state
                }));
                true
            }
            _ => false,
        };
        CanonicalAttachRun {
            address,
            attached,
            suspended_detached,
            _thread: std::marker::PhantomData,
        }
    }

    /// Whether this thread currently blocks unattached canonical writes to this
    /// Dummy.
    #[inline]
    pub fn canonical_writes_guarded_on_this_thread(&self) -> bool {
        !self.canonical_write_permitted()
    }

    #[inline]
    fn canonical_write_permitted(&self) -> bool {
        match CANONICAL_WRITE_GUARD.get() {
            Some(state) if state.address == self.address() => state.attach_depth > 0,
            _ => true,
        }
    }

    #[inline]
    fn require_canonical_write(&self, op: &'static str) -> bool {
        if self.detached_on_this_thread() {
            debug_assert!(
                false,
                "canonical-only SharedCellDummy write ({op}) inside an active \
                 SharedCellDummy::detach() run; detached runs only isolate the packed \
                 coord/level/slope word — wrap canonical simulation writes in \
                 SharedCellDummy::attach_canonical()"
            );
            if !UNGUARDED_CANONICAL_WRITE_LOGGED.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "Dropped canonical-only SharedCellDummy write ({op}) inside a detached run"
                );
            }
            return false;
        }
        if self.canonical_write_permitted() {
            return true;
        }
        debug_assert!(
            false,
            "unguarded canonical SharedCellDummy write ({op}) on guarded client thread; \
             isolate client/render/input queries with NativeCellQuery::isolated or \
             SharedCellDummy::detach(), or wrap simulation writes in \
             SharedCellDummy::attach_canonical()"
        );
        if !UNGUARDED_CANONICAL_WRITE_LOGGED.swap(true, Ordering::Relaxed) {
            log::warn!(
                "Dropped unguarded canonical SharedCellDummy write ({op}) on guarded client thread"
            );
        }
        false
    }

    #[inline]
    fn cell_word(&self) -> u64 {
        match DETACHED_CELL.get() {
            Some(run) if run.address == self.address() => run.word,
            _ => self.state.cell.load(Ordering::Relaxed),
        }
    }

    #[inline]
    fn update_cell_word(&self, update: impl Fn(u64) -> u64) {
        match DETACHED_CELL.get() {
            Some(run) if run.address == self.address() => {
                let word = update(run.word);
                DETACHED_CELL.set(Some(DetachedWord {
                    word,
                    changed: run.changed || word != run.word,
                    touched: true,
                    ..run
                }));
            }
            _ => {
                if !self.require_canonical_write("update_cell_word") {
                    return;
                }
                let _ =
                    self.state
                        .cell
                        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                            Some(update(current))
                        });
            }
        }
    }

    pub fn same_identity(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }

    pub fn raw_flags(&self) -> u32 {
        self.state.raw_flags.load(Ordering::Relaxed)
    }

    pub fn write_raw_flags(&self, flags: u32) {
        if !self.require_canonical_write("write_raw_flags") {
            return;
        }
        self.state.raw_flags.store(flags, Ordering::Relaxed);
    }

    pub fn native_anchor(&self) -> Option<NativeCellIdentity> {
        match self.state.native_anchor.load(Ordering::Relaxed) {
            0 => None,
            1 => Some(NativeCellIdentity::Dummy),
            value => Some(NativeCellIdentity::Real((value - 2) as usize)),
        }
    }

    pub fn write_native_anchor(&self, anchor: Option<NativeCellIdentity>) {
        if !self.require_canonical_write("write_native_anchor") {
            return;
        }
        let encoded = match anchor {
            None => 0,
            Some(NativeCellIdentity::Dummy) => 1,
            Some(NativeCellIdentity::Real(index)) => index as u64 + 2,
        };
        self.state.native_anchor.store(encoded, Ordering::Relaxed);
    }

    /// Read the native signed overlay identity dword and independent state byte.
    pub fn overlay_identity_state(&self) -> (i32, u8) {
        let packed = self.state.overlay.load(Ordering::Relaxed);
        (packed as u32 as i32, (packed >> 32) as u8)
    }

    pub fn write_overlay_identity(&self, identity: i32) {
        if !self.require_canonical_write("write_overlay_identity") {
            return;
        }
        let identity = u64::from(identity as u32);
        let _ = self
            .state
            .overlay
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                Some((current & !u64::from(u32::MAX)) | identity)
            });
    }

    pub fn write_overlay_state(&self, state: u8) {
        if !self.require_canonical_write("write_overlay_state") {
            return;
        }
        const STATE_MASK: u64 = 0xff << 32;
        let state = u64::from(state) << 32;
        let _ = self
            .state
            .overlay
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                Some((current & !STATE_MASK) | state)
            });
    }

    pub fn write_overlay_identity_state(&self, identity: i32, state: u8) {
        if !self.require_canonical_write("write_overlay_identity_state") {
            return;
        }
        self.state.overlay.store(
            u64::from(identity as u32) | (u64::from(state) << 32),
            Ordering::Relaxed,
        );
    }

    /// The fallback CellClass's signed SmudgeTypeIndex (+0x48) and SmudgeData
    /// (+0x11F), as smudge CanPlace reads them.
    pub fn smudge_identity_data(&self) -> (i32, u8) {
        let packed = self.state.smudge.load(Ordering::Relaxed);
        (packed as u32 as i32, (packed >> 32) as u8)
    }

    /// `SmudgeTypeClass::Place @ 0x006B6080` on the fallback cell.
    pub fn write_smudge_identity_data(&self, identity: i32, data: u8) {
        if !self.require_canonical_write("write_smudge_identity_data") {
            return;
        }
        self.state.smudge.store(
            u64::from(identity as u32) | (u64::from(data) << 32),
            Ordering::Relaxed,
        );
    }

    /// Read the fallback CellClass overlay identity/data pair as the runtime
    /// crate/Mark writers see it. `None` is the native signed `-1` sentinel,
    /// so runtime overlay index zero stays distinct from an empty dummy.
    pub fn overlay_fields(&self) -> (Option<crate::rules::overlay_types::OverlayId>, u8) {
        let (identity, state) = self.overlay_identity_state();
        (
            crate::rules::overlay_types::OverlayId::try_from(identity).ok(),
            state,
        )
    }

    /// Write only fallback `CellClass+0x44/+0x11E`, preserving every other
    /// process-global dummy field.
    pub fn set_overlay_fields(
        &self,
        overlay_id: Option<crate::rules::overlay_types::OverlayId>,
        overlay_data: u8,
    ) {
        self.write_overlay_identity_state(overlay_id.map_or(-1, i32::from), overlay_data);
    }

    /// Apply one exact `SetBridgeDirection_*` slot to the modeled flag subset
    /// without disturbing coordinate, level, or slope writers.
    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_bridge_flag_slot(&self, slot: BridgeStampSlot, set: bool) {
        let _ = self
            .state
            .raw_flags
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                let mut flags = current;
                crate::map::bridge_facts::apply_modeled_cellclass_bridge_slot(
                    &mut flags, slot, set,
                );
                Some(flags)
            });
    }

    pub fn bridge_flags_0x1180(&self) -> u32 {
        self.snapshot().bridge_flags_0x1180
    }

    pub fn retained_bridge_flags(&self) -> u32 {
        self.raw_flags() & RETAINED_CELLCLASS_BRIDGE_FLAG_MASK
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_retained_bridge_flags(&self, flags: u32) {
        self.update_retained_bridge_flags(|_| flags);
    }

    pub(super) fn update_retained_bridge_flags(&self, update: impl Fn(u32) -> u32) {
        if !self.require_canonical_write("update_retained_bridge_flags") {
            return;
        }
        let _ = self
            .state
            .raw_flags
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                let flags = update(current) & RETAINED_CELLCLASS_BRIDGE_FLAG_MASK;
                Some((current & !RETAINED_CELLCLASS_BRIDGE_FLAG_MASK) | flags)
            });
    }

    pub(crate) fn apply_retained_bridge_flag_slot(
        &self,
        slot: BridgeStampSlot,
        set: bool,
        direction: u8,
    ) {
        self.update_retained_bridge_flags(|mut flags| {
            crate::map::bridge_facts::apply_retained_cellclass_bridge_slot(
                &mut flags, slot, set, direction,
            );
            flags
        });
    }

    pub(super) fn apply_full_bridge_flag_slot(
        &self,
        slot: BridgeStampSlot,
        stamp: BridgeFlagStamp,
        family: BridgeStampFamily,
        anchor: NativeCellIdentity,
    ) {
        if !self.require_canonical_write("apply_full_bridge_flag_slot") {
            return;
        }
        let mut facts = BridgeCellFacts {
            raw_flags: self.raw_flags(),
            ..Default::default()
        };
        crate::map::bridge_facts::apply_bridge_fact_slot(
            &mut facts,
            slot,
            BridgeAnchorRelation {
                anchor: (stamp.anchor.0 as u16, stamp.anchor.1 as u16),
                slot,
                family,
                direction: stamp.direction,
            },
            stamp.set,
        );
        self.write_raw_flags(facts.raw_flags);
        if slot.writes_native_anchor() {
            self.write_native_anchor(stamp.set.then_some(anchor));
        }
        if matches!(
            slot,
            BridgeStampSlot::Anchor
                | BridgeStampSlot::Forward1
                | BridgeStampSlot::Forward2
                | BridgeStampSlot::Opposite
        ) {
            self.write_overlay_state(if stamp.set {
                crate::map::bridge_facts::bridge_setter_state(stamp.direction)
            } else {
                0
            });
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bridge_flags_0x1180(&self, flags: u32) {
        let _ = self
            .state
            .raw_flags
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                Some(
                    (current & !MODELED_CELLCLASS_BRIDGE_FLAG_MASK)
                        | (flags & MODELED_CELLCLASS_BRIDGE_FLAG_MASK),
                )
            });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_level_slope(&self, level: i8, slope_type: u8) {
        const LEVEL_SLOPE_MASK: u64 = 0xffff << 32;
        let value = (u64::from(level as u8) << 32) | (u64::from(slope_type) << 40);
        self.update_cell_word(|current| (current & !LEVEL_SLOPE_MASK) | value);
    }

    pub fn set_level(&self, level: i8) {
        const LEVEL_MASK: u64 = 0xff << 32;
        let value = u64::from(level as u8) << 32;
        self.update_cell_word(|current| (current & !LEVEL_MASK) | value);
    }
}

#[inline]
pub(super) fn native_resolved_cell_index(
    width: u16,
    height: u16,
    native_allocated: Option<&[bool]>,
    cell_count: usize,
    x: i32,
    y: i32,
) -> Option<usize> {
    if x >= 0
        && y >= 0
        && (x as u32) < u32::from(width)
        && (y as u32) < u32::from(height)
        && width <= crate::map::cell_index::MAX_CELL_SIDE
        && height <= crate::map::cell_index::MAX_CELL_SIDE
    {
        let index = (y as usize) * usize::from(width) + (x as usize);
        let fast = (index < cell_count
            && native_allocated.is_none_or(|mask| mask.get(index).copied().unwrap_or(false)))
        .then_some(index);
        #[cfg(debug_assertions)]
        {
            let grid = crate::map::cell_index::CellGrid::for_extent(width, height);
            let slow = grid.canonical_coord(x, y).and_then(|(rx, ry)| {
                canonical_resolved_cell_index(width, height, native_allocated, cell_count, rx, ry)
            });
            debug_assert_eq!(
                fast, slow,
                "native_resolved_cell_index fast path mismatch at ({x}, {y})"
            );
        }
        return fast;
    }
    let grid = crate::map::cell_index::CellGrid::for_extent(width, height);
    let (rx, ry) = grid.canonical_coord(x, y)?;
    canonical_resolved_cell_index(width, height, native_allocated, cell_count, rx, ry)
}

/// [`native_resolved_cell_index`] past its canonical step, for a coordinate
/// a fixed-grid index already gave (`CellGrid::coord_from_index`): each
/// part is below the grid's side, so the canonical step would return it
/// unchanged.
#[inline]
fn canonical_resolved_cell_index(
    width: u16,
    height: u16,
    native_allocated: Option<&[bool]>,
    cell_count: usize,
    rx: u16,
    ry: u16,
) -> Option<usize> {
    let (rx, ry) = (usize::from(rx), usize::from(ry));
    if rx >= usize::from(width) || ry >= usize::from(height) {
        return None;
    }
    let index = ry * usize::from(width) + rx;
    (index < cell_count
        && native_allocated.is_none_or(|mask| mask.get(index).copied().unwrap_or(false)))
    .then_some(index)
}

impl ResolvedTerrainGrid {
    /// Derived from this grid's existing rectangle; no global map mode is retained.
    #[inline]
    pub fn cell_grid(&self) -> crate::map::cell_index::CellGrid {
        crate::map::cell_index::CellGrid::for_extent(self.width, self.height)
    }

    pub fn shared_cell_dummy(&self) -> SharedCellDummy {
        self.shared_cell_dummy.clone()
    }

    /// A [`SharedCellDummy::detach`] run on this grid's Dummy, without
    /// cloning its handle.
    pub fn detach_cell_dummy(&self) -> DetachedRun {
        self.shared_cell_dummy.detach()
    }

    /// Give this grid its own Dummy, a copy of the one it shared: a
    /// presentation copy of the world (`Simulation::presentation_copy`) must
    /// not read the live Dummy the simulation stamps while it ticks.
    pub(crate) fn fork_cell_dummy(&mut self) {
        self.shared_cell_dummy = self.shared_cell_dummy.fork_query_identity();
    }

    /// Resolve one already-narrowed native fixed-grid coordinate to an
    /// allocated real CellClass slot. The caller owns dummy coordinate stamping
    /// on `None`, because some native probes test admission without GetCell.
    #[inline]
    pub fn native_fixed_cell_index(&self, x: i16, y: i16) -> Option<usize> {
        native_resolved_cell_index(
            self.width,
            self.height,
            self.native_allocated.as_deref().map(Vec::as_slice),
            self.cells.len(),
            i32::from(x),
            i32::from(y),
        )
    }

    /// [`Self::native_fixed_cell_index`] of a coordinate a fixed-grid index
    /// of this grid gave ([`Self::cell_grid`]'s `coord_from_index`), without
    /// normalising it again.
    fn canonical_cell_index(&self, x: u16, y: u16) -> Option<usize> {
        debug_assert!(
            x < self.cell_grid().side() && y < self.cell_grid().side(),
            "({x}, {y}) is not on the fixed grid"
        );
        canonical_resolved_cell_index(
            self.width,
            self.height,
            self.native_allocated.as_deref().map(Vec::as_slice),
            self.cells.len(),
            x,
            y,
        )
    }

    /// The real receiver's coordinate for a packed Map lookup, without stamping the Dummy.
    pub fn allocated_cell_coord(&self, (x, y): (u16, u16)) -> Option<(u16, u16)> {
        let index = self.native_fixed_cell_index(x as i16, y as i16)?;
        let (x, y) = self.native_cell_coord(NativeCellIdentity::Real(index));
        Some((x as u16, y as u16))
    }

    /// Native5657A0 lookup; retain the returned identity across callbacks.
    #[inline]
    pub fn native_cell_identity(&self, coord: (i16, i16)) -> NativeCellIdentity {
        self.native_fixed_cell_index(coord.0, coord.1).map_or_else(
            || {
                self.shared_cell_dummy
                    .stamp_coord(i32::from(coord.0), i32::from(coord.1));
                NativeCellIdentity::Dummy
            },
            NativeCellIdentity::Real,
        )
    }

    /// The index of the real cell at `coord` ([`Self::native_cell_coord`])
    /// on a regular terrain, whose real cells each have their own
    /// coordinate, the one their index gives: a real cell is at `coord`
    /// exactly when it has this index. `None` on any other terrain, or when
    /// no real cell is at `coord`.
    #[inline]
    pub fn regular_cell_index(&self, (x, y): (i16, i16)) -> Option<usize> {
        let width = usize::from(self.width);
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        let index = y * width + x;
        (x < width && index < self.cells.len() && self.is_regular()).then_some(index)
    }

    #[inline]
    pub fn native_cell_coord(&self, cell: NativeCellIdentity) -> (i16, i16) {
        match cell {
            NativeCellIdentity::Real(index) if self.is_regular() => {
                // A regular terrain's cells are stored row-major, so the
                // index gives the coordinate without reading the cell.
                assert!(index < self.cells.len(), "a real cell's index is in range");
                let width = usize::from(self.width);
                let coord = ((index % width) as i16, (index / width) as i16);
                debug_assert_eq!(
                    coord,
                    (
                        self.cells.coord(index).0 as i16,
                        self.cells.coord(index).1 as i16
                    ),
                    "a regular terrain's cells are stored row-major"
                );
                coord
            }
            NativeCellIdentity::Real(index) => {
                let (x, y) = self.cells.coord(index);
                (x as i16, y as i16)
            }
            NativeCellIdentity::Dummy => {
                let (x, y) = self.shared_cell_dummy.snapshot().coord;
                (x as i16, y as i16)
            }
        }
    }

    #[inline]
    pub fn native_cell_flags(&self, cell: NativeCellIdentity) -> u32 {
        match cell {
            NativeCellIdentity::Real(index) => self.cells.hot_cell(index).raw_flags,
            NativeCellIdentity::Dummy => self.shared_cell_dummy.raw_flags(),
        }
    }

    /// Read retained CellClass+38 without another Map lookup. The shared
    /// fallback keeps the constructor's 0xFFFF tile, independently of its
    /// mutable coordinate, level, slope and overlay fields.
    pub fn native_cell_tile_index(&self, cell: NativeCellIdentity) -> i32 {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].final_tile_index,
            NativeCellIdentity::Dummy => 0xFFFF,
        }
    }

    /// Read retained CellClass+11A, the iso sub-tile. Constructor 47BBF0
    /// gives the shared fallback 0; live dummy tile replacement is not
    /// modeled, so no malformed-map parity is claimed.
    pub fn native_cell_sub_tile(&self, cell: NativeCellIdentity) -> u8 {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].final_sub_tile,
            NativeCellIdentity::Dummy => 0,
        }
    }

    /// Read retained CellClass+4C, the `RecalcZoneType` class. Constructor
    /// 47BBF0 gives the shared fallback 0 (`0x0047BC27`); a RecalcZoneType
    /// reaching the Dummy is not modeled.
    #[inline]
    pub fn native_cell_zone_type(&self, cell: NativeCellIdentity) -> u8 {
        match cell {
            NativeCellIdentity::Real(index) => self.cells.hot_cell(index).zone_type,
            NativeCellIdentity::Dummy => 0,
        }
    }

    /// Smudge CanPlace's Morphable read (`0x006B601A..0x006B603A`) on one
    /// resolved cell: a real cell's current-tile query; the shared dummy keeps
    /// the constructor's 0xFFFF tile, which reads theater tile 0.
    pub fn native_cell_accepts_smudge(&self, cell: NativeCellIdentity) -> bool {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].accepts_smudge,
            NativeCellIdentity::Dummy => self.dummy_accepts_smudge,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_dummy_accepts_smudge(&mut self, accepts: bool) {
        self.dummy_accepts_smudge = accepts;
    }

    /// Cell47B3A0 samples the receiver's own signed level and slope; unlike
    /// Map578080 it neither resolves a new cell nor restamps the shared Dummy.
    #[inline]
    pub fn native_cell_ground_fields(&self, cell: NativeCellIdentity) -> (u8, u8) {
        match cell {
            NativeCellIdentity::Real(index) => {
                let hot = self.cells.hot_cell(index);
                (hot.level, hot.slope_type)
            }
            NativeCellIdentity::Dummy => {
                let state = self.shared_cell_dummy.snapshot();
                (state.level as u8, state.slope_type)
            }
        }
    }

    pub fn native_cell_anchor(&self, cell: NativeCellIdentity) -> Option<NativeCellIdentity> {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].bridge_facts.native_anchor,
            NativeCellIdentity::Dummy => self.shared_cell_dummy.native_anchor(),
        }
    }

    /// Literal scalar writes do not dispatch Recalc, radar or fallout. The
    /// Simulation host publishes its serialized/read projections before effects.
    pub fn write_native_cell_flags(&mut self, cell: NativeCellIdentity, flags: u32) {
        match cell {
            NativeCellIdentity::Real(index) => {
                let previous = self.cells[index].bridge_facts.raw_flags;
                self.cells[index].bridge_facts.raw_flags = flags;
                // Runtime constructor47E040/47E470 writes the orientation in
                // bit0x800. Keep the derived direction used by span rebuilding
                // current even when this cell has no authored stamp receipt.
                if flags
                    & (BRIDGE_FLAG_ANCHOR_SELF
                        | BRIDGE_FLAG_STRUCTURAL
                        | BRIDGE_FLAG_DESTROYED_OR_RAMP)
                    != 0
                {
                    self.cells[index].bridge_facts.direction =
                        Some(if flags & 0x800 != 0 { 0 } else { 6 });
                }
                // 47E040 removes the deck from stamped non-anchor cells too;
                // those cells need not carry an overlay/bridge_layer. Preserve
                // unrelated ramp projections when F3/extra only change markers.
                let structural_removed =
                    previous & BRIDGE_FLAG_STRUCTURAL != 0 && flags & BRIDGE_FLAG_STRUCTURAL == 0;
                refresh_runtime_bridge_projection(
                    &mut self.cells[index],
                    structural_removed,
                    self.original_ground,
                );
                if structural_removed
                    || (previous ^ flags) & crate::map::bridge_facts::BRIDGE_FLAG_TRANSITION != 0
                {
                    self.cells[index].bridge_transition =
                        self.cells[index].bridge_facts.has_transition_flag();
                }
                self.cells.refresh_hot();
            }
            NativeCellIdentity::Dummy => self.shared_cell_dummy.write_raw_flags(flags),
        }
    }

    /// Native568E40/569760 raw Cell+11B write, without47D2B0 Recalc.
    /// Evidence: tools/spatial_oracle/bridge_repair.{py,json}. The world owns
    /// subsequent publication to current readers; retained zone inputs stay intact.
    pub fn write_native_cell_level(&mut self, cell: NativeCellIdentity, level: u8) {
        match cell {
            NativeCellIdentity::Real(index) => {
                self.set_cell_level(index, level);
                self.cells[index].refresh_current_height_projection();
                self.cells.refresh_hot();
            }
            NativeCellIdentity::Dummy => self.shared_cell_dummy.set_level(level as i8),
        }
    }

    pub fn write_native_cell_anchor(
        &mut self,
        cell: NativeCellIdentity,
        anchor: Option<NativeCellIdentity>,
    ) {
        match cell {
            NativeCellIdentity::Real(index) => {
                self.cells[index].bridge_facts.native_anchor = anchor
            }
            NativeCellIdentity::Dummy => self.shared_cell_dummy.write_native_anchor(anchor),
        }
    }

    /// Borrow the sparse native CellClass allocation plane used by fixed-grid
    /// map lookups. Load-local owners may snapshot this once so later overlay
    /// writes do not need to keep an immutable borrow of the live terrain grid.
    pub(crate) fn native_allocation_mask(&self) -> Option<&[bool]> {
        self.native_allocated.as_deref().map(Vec::as_slice)
    }

    pub fn bind_shared_cell_dummy(&mut self, shared_cell_dummy: SharedCellDummy) {
        self.shared_cell_dummy = shared_cell_dummy;
    }

    /// One stamping lookup for FNPC's level-plus-flags projection probe.
    ///
    /// Native `MapClass::Get_CellClass @ 0x005657A0` returns one real CellClass
    /// or stamps `+0x24` on the process-global dummy before returning that same
    /// live object (`0x005657C8..0x005657D5`). `FUN_006D6410` then reads signed
    /// level `+0x11B` and, conditionally, flags `+0x140` from that one result.
    pub fn cellclass_projection_view(&self, x: i32, y: i32) -> CellClassProjectionView {
        let (x, y) = crate::map::cell_index::packed_cell_coord(x, y);
        if let Some(index) = native_resolved_cell_index(
            self.width,
            self.height,
            self.native_allocated.as_deref().map(Vec::as_slice),
            self.cells.len(),
            x,
            y,
        ) {
            let hot = self.cells.hot_cell(index);
            return CellClassProjectionView {
                signed_level: i32::from(hot.level as i8),
                raw_flags_0x1180: hot.raw_flags & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
                missed: false,
            };
        }
        self.shared_cell_dummy.stamp_coord(x, y);
        let dummy = self.shared_cell_dummy.snapshot();
        CellClassProjectionView {
            signed_level: i32::from(dummy.level),
            raw_flags_0x1180: dummy.bridge_flags_0x1180,
            missed: true,
        }
    }

    /// Stamping lookup view for later CellClass flag-only consumers.
    /// A miss updates the dummy coordinate before exposing its live `0x1180`.
    pub fn cellclass_bridge_flags_0x1180(&self, x: i32, y: i32) -> u32 {
        self.cellclass_projection_view(x, y).raw_flags_0x1180
    }

    pub fn dummy_cell_level_slope(&self) -> (i8, u8) {
        let snapshot = self.shared_cell_dummy.snapshot();
        (snapshot.level, snapshot.slope_type)
    }

    pub fn dummy_cell_requested_coord(&self) -> (i32, i32) {
        self.shared_cell_dummy.snapshot().coord
    }

    /// Stamp only the coordinate words of the shared fallback cell.
    ///
    /// Verified against `MapClass::Get_CellClass @ 0x005657A0` and the
    /// world/lepton overload at `0x00565730`: both miss paths overwrite
    /// CellClass+0x24 but preserve the independently mutable level/slope bytes.
    pub fn stamp_dummy_cell_requested_coord(&self, x: i32, y: i32) {
        self.shared_cell_dummy.stamp_coord(x, y);
    }

    /// Native `MapClass` allocation probe without dummy fallback side effects.
    ///
    /// `MapClass::Is_Cell_Allocated @ 0x005657E0` computes the signed packed
    /// `y*512+x` slot and directly tests its pointer. Its active save-table and
    /// EMP callers establish valid coordinates; Rust therefore returns `false`
    /// outside the fixed array instead of reproducing native out-of-array UB.
    #[cfg(any(test, feature = "test-support"))]
    pub fn cellclass_allocation_probe(&self, x: i32, y: i32) -> bool {
        let Some((rx, ry)) = self.cell_grid().canonical_coord(x, y) else {
            return false;
        };
        self.cell(rx, ry).is_some()
    }

    /// Update the shared fallback level without exposing an unsupported runtime
    /// slope writer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_dummy_cell_level(&self, level: i8) {
        self.shared_cell_dummy.set_level(level);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_dummy_cell_level_slope(&self, level: i8, slope_type: u8) {
        self.shared_cell_dummy.set_level_slope(level, slope_type);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_native_allocated_cells(&mut self, allocated: &[(u16, u16)]) {
        let mut mask = vec![false; usize::from(self.width) * usize::from(self.height)];
        for &(rx, ry) in allocated {
            if rx < self.width && ry < self.height {
                mask[usize::from(ry) * usize::from(self.width) + usize::from(rx)] = true;
            }
        }
        self.native_allocated = Some(mask.into());
        self.allocation_caches = Default::default();
    }

    /// `CellIterator_Init @ 0x00578350` / `Next @ 0x00578290`: advance
    /// anti-diagonals and stop at the first null pointer, without dummy lookup.
    /// The signed Size width is independent of rectangular storage dimensions.
    pub fn native_cell_iterator(
        &self,
        size_width: i32,
    ) -> impl Iterator<Item = &ResolvedTerrainCell> {
        self.native_cell_indices(size_width).map(|i| &self.cells[i])
    }

    pub fn native_cell_positions(&self, size_width: i32) -> impl Iterator<Item = (u16, u16)> {
        self.native_cell_indices(size_width)
            .map(|i| self.cells.coord(i))
    }

    fn native_cell_indices(&self, size_width: i32) -> impl Iterator<Item = usize> {
        let mut cursor = NativeAllocatedCellCursor::reset(size_width);
        let mut ended = false;
        std::iter::from_fn(move || {
            if ended {
                return None;
            }
            let selected = cursor.next_in_terrain(self, size_width);
            ended = selected.is_none();
            selected.map(|cell| match cell {
                NativeCellIdentity::Real(index) => index,
                NativeCellIdentity::Dummy => unreachable!("allocated iterator has no Dummy"),
            })
        })
    }
}

impl vera20k_values::values::target_kind::TargetTerrain for ResolvedTerrainGrid {
    #[inline]
    fn native_fixed_cell_index(&self, x: i16, y: i16) -> Option<usize> {
        ResolvedTerrainGrid::native_fixed_cell_index(self, x, y)
    }

    #[inline]
    fn shared_cell_dummy_coord(&self) -> (i32, i32) {
        self.shared_cell_dummy().snapshot().coord
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    /// `find_world` resolves the coordinate a fixed-grid index gives once:
    /// the cell it finds, and the Dummy stamp of `lookup_world`'s miss, are
    /// those of the lookup through
    /// [`ResolvedTerrainGrid::native_fixed_cell_index`], which normalises the
    /// coordinate again; `find_world` itself stamps nothing. Retail and
    /// extended grids, with unallocated cells, at their edges and far
    /// outside them.
    #[test]
    fn a_world_lookup_finds_what_the_fixed_lookup_finds() {
        for (width, height) in [(7, 5), (600, 3)] {
            let mut grid = crate::map::resolved_terrain::test_grid(
                width,
                height,
                crate::map::resolved_terrain::test_flat_cell,
            );
            let allocated: Vec<(u16, u16)> = (0..height)
                .flat_map(|ry| (0..width).map(move |rx| (rx, ry)))
                .filter(|&(rx, ry)| (rx + ry) % 3 != 0)
                .collect();
            grid.test_set_native_allocated_cells(&allocated);
            let side = i32::from(grid.cell_grid().side());
            let mut parts = vec![i32::MIN, i32::MIN + 255, i32::MAX];
            for cell in [
                -side * 2,
                -side - 1,
                -side,
                -2,
                -1,
                0,
                1,
                2,
                i32::from(height) - 1,
                i32::from(height),
                i32::from(width) - 1,
                i32::from(width),
                side - 1,
                side,
                side + 1,
                side * 2 + 3,
                0x8000,
                0x1_0000 + 1,
            ] {
                for offset in [-1, 0, 128, 255] {
                    parts.push(cell.wrapping_mul(256).wrapping_add(offset));
                }
            }
            let world = NativeCellQuery::isolated(&grid);
            let fixed = NativeCellQuery::isolated(&grid);
            for &x in &parts {
                for &y in &parts {
                    // A sentinel shows any stamp `find_world` would leave.
                    world.dummy().stamp_coord(-7, -7);
                    fixed.dummy().stamp_coord(-7, -7);
                    let real = world.find_world(x, y);
                    assert_eq!(
                        world.dummy().snapshot(),
                        fixed.dummy().snapshot(),
                        "{width}x{height} at ({x}, {y}): find_world stamped"
                    );
                    let found = world.lookup_world(x, y);
                    let (cx, cy) = (x / 256, y / 256);
                    let cells = grid.cell_grid();
                    let index = cy.wrapping_shl(cells.shift()).wrapping_add(cx);
                    let expected = match cells
                        .coord_from_index(i64::from(index))
                        .and_then(|(rx, ry)| grid.native_fixed_cell_index(rx as i16, ry as i16))
                    {
                        Some(real) => NativeCellIdentity::Real(real),
                        None => {
                            fixed
                                .dummy()
                                .stamp_coord(i32::from(cx as i16), i32::from(cy as i16));
                            NativeCellIdentity::Dummy
                        }
                    };
                    assert_eq!(found, expected, "{width}x{height} at ({x}, {y})");
                    assert_eq!(
                        real.map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real),
                        expected,
                        "{width}x{height} at ({x}, {y})"
                    );
                    assert_eq!(
                        world.dummy().snapshot(),
                        fixed.dummy().snapshot(),
                        "{width}x{height} at ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn ground_fields_at_returns_none_beyond_short_sparse_cells_len() {
        let mut cell = crate::map::resolved_terrain::test_flat_cell(0, 0);
        cell.level = 3;
        cell.slope_type = 2;
        let sparse = ResolvedTerrainGrid::from_cells(4, 4, vec![cell]);
        assert_eq!(sparse.ground_fields_at(0, 0), Some((3, 2)));
        assert_eq!(sparse.ground_fields_at(1, 0), None);
        assert_eq!(sparse.ground_fields_at(3, 3), None);
    }

    #[test]
    fn detached_run_scopes_isolate_stamps_and_reset_only_when_touched() {
        let dummy = SharedCellDummy::default();
        dummy.stamp_coord(1, 2);
        {
            let mut run = dummy.detach();

            // Untouched scope reads baseline and leaves touched/changed false.
            let (coord, changed, touched) = run.scope_touches(|| dummy.snapshot().coord);
            assert_eq!(coord, (1, 2));
            assert!(!changed);
            assert!(!touched);

            // Stamping a different coord reports changed+touched and stays private.
            let (inside, changed, touched) = run.scope_touches(|| {
                dummy.stamp_coord(9, 10);
                dummy.snapshot().coord
            });
            assert_eq!(inside, (9, 10));
            assert!(changed);
            assert!(touched);

            // Next scope on the same DetachedRun sees the baseline (no leak from
            // the previous scope); stamping the same baseline marks touched only.
            let (before, changed, touched) = run.scope_touches(|| {
                let before = dummy.snapshot().coord;
                dummy.stamp_coord(1, 2);
                before
            });
            assert_eq!(before, (1, 2));
            assert!(!changed);
            assert!(touched);

            // Restoring the baseline within a scope still reports changed=true.
            let ((), changed) = run.scope_stamps(|| {
                dummy.stamp_coord(3, 4);
                dummy.stamp_coord(1, 2);
            });
            assert!(changed);

            // A panic after stamping still resets the detached word on unwind.
            let panicking = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = run.scope_touches(|| {
                    dummy.stamp_coord(77, 88);
                    panic!("scope boom");
                });
            }));
            assert!(panicking.is_err());
            let (after_panic, changed, touched) = run.scope_touches(|| dummy.snapshot().coord);
            assert_eq!(after_panic, (1, 2));
            assert!(!changed);
            assert!(!touched);
        }
        assert_eq!(dummy.snapshot().coord, (1, 2));
    }

    #[test]
    fn canonical_write_guard_enforces_attach_and_allows_detached_and_isolated_queries() {
        let dummy = SharedCellDummy::default();
        dummy.stamp_coord(2, 3);
        let baseline = dummy.snapshot();

        {
            let _guard = dummy.guard_canonical_writes();
            assert!(dummy.canonical_writes_guarded_on_this_thread());

            // Unguarded canonical writes fail loudly in debug builds and never
            // mutate the live canonical word.
            let unguarded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                dummy.stamp_coord(9, 10);
            }));
            #[cfg(debug_assertions)]
            assert!(
                unguarded.is_err(),
                "unguarded canonical stamp must fail debug_assert on a guarded thread"
            );
            #[cfg(not(debug_assertions))]
            assert!(unguarded.is_ok());
            assert_eq!(dummy.snapshot(), baseline);

            // Detached runs stay allowed and private; `saved_continuation`
            // still captures the live canonical word rather than detached scratch.
            {
                let _detached = dummy.detach();
                dummy.stamp_coord(11, 12);
                assert_eq!(dummy.snapshot().coord, (11, 12));
                let saved = dummy.saved_continuation();
                let restored = SharedCellDummy::fresh();
                restored.apply_saved_continuation(saved);
                assert_eq!(restored.snapshot().coord, (2, 3));
            }
            assert_eq!(dummy.snapshot(), baseline);

            // Forked `isolated` queries own a distinct identity and stamp freely.
            let fork = dummy.fork_query_identity();
            fork.stamp_coord(15, 16);
            assert_eq!(fork.snapshot().coord, (15, 16));
            assert_eq!(dummy.snapshot(), baseline);

            // Explicit `attach_canonical` scopes permit live writes and nest in LIFO order.
            {
                let _outer = dummy.attach_canonical();
                assert!(!dummy.canonical_writes_guarded_on_this_thread());
                dummy.stamp_coord(4, 5);
                assert_eq!(dummy.snapshot().coord, (4, 5));
                {
                    let _inner = dummy.attach_canonical();
                    dummy.stamp_coord(6, 7);
                    assert_eq!(dummy.snapshot().coord, (6, 7));
                }
                // Inner drop leaves outer attach active.
                assert!(!dummy.canonical_writes_guarded_on_this_thread());
                dummy.stamp_coord(8, 9);
                assert_eq!(dummy.snapshot().coord, (8, 9));
            }
            assert!(dummy.canonical_writes_guarded_on_this_thread());

            // Explicit lifecycle resets, saved continuations, and field mutators
            // require `attach_canonical` too.
            let candidate = SharedCellDummy::fresh();
            candidate.stamp_coord(21, 22);
            candidate.write_raw_flags(0x1000);
            candidate.write_native_anchor(Some(NativeCellIdentity::Dummy));
            candidate.write_overlay_identity_state(7, 3);
            candidate.write_smudge_identity_data(5, 2);
            candidate.write_raw_tube_index(4);
            candidate.adjust_neighbor_count(true);
            let saved_candidate = candidate.saved_continuation();
            let before_unguarded = dummy.state_words();

            let check_rejected = |op: fn(&SharedCellDummy, SavedSharedCellDummy)| {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    op(&dummy, saved_candidate);
                }));
                #[cfg(debug_assertions)]
                assert!(result.is_err());
                #[cfg(not(debug_assertions))]
                assert!(result.is_ok());
                assert_eq!(dummy.state_words(), before_unguarded);
            };
            check_rejected(|d, _| d.reconstruct_for_map_resize());
            check_rejected(|d, s| d.apply_saved_continuation(s));
            check_rejected(|d, _| d.write_raw_flags(0x1180));
            check_rejected(|d, _| d.write_native_anchor(Some(NativeCellIdentity::Dummy)));
            check_rejected(|d, _| d.write_overlay_identity(9));
            check_rejected(|d, _| d.write_overlay_state(4));
            check_rejected(|d, _| d.write_overlay_identity_state(9, 4));
            check_rejected(|d, _| d.write_smudge_identity_data(3, 1));
            check_rejected(|d, _| d.write_raw_tube_index(6));
            check_rejected(|d, _| d.adjust_neighbor_count(true));
            check_rejected(|d, _| d.update_retained_bridge_flags(|_| 0x1180));

            // Nesting `attach_canonical()` inside an active `detach()` run
            // suspends the outer detached scratch so canonical writes, resize,
            // and restore apply cleanly to the live Dummy without tearing, and
            // resumes the outer detached scratch once `attach_canonical()` drops.
            {
                let _detached = dummy.detach();
                dummy.stamp_coord(31, 32);
                assert_eq!(dummy.snapshot().coord, (31, 32));

                {
                    let _attach = dummy.attach_canonical();
                    assert!(!dummy.detached_on_this_thread());
                    dummy.apply_saved_continuation(saved_candidate);
                    assert_eq!(dummy.snapshot().coord, (21, 22));
                    assert_eq!(dummy.raw_flags(), 0x1000);
                    assert_eq!(dummy.overlay_identity_state(), (7, 3));
                    assert_eq!(dummy.smudge_identity_data(), (5, 2));
                    assert_eq!(dummy.raw_tube_index(), 4);
                    assert_eq!(dummy.neighbor_count(), 1);

                    // Even inside `attach_canonical()`, opening an inner
                    // `detach()` permits private coord stamps while rejecting
                    // canonical-only field writes.
                    {
                        let _inner_detached = dummy.detach();
                        dummy.stamp_coord(41, 42);
                        assert_eq!(dummy.snapshot().coord, (41, 42));
                        let inner_flag_write =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                dummy.write_raw_flags(0x2000);
                            }));
                        #[cfg(debug_assertions)]
                        assert!(inner_flag_write.is_err());
                        assert_eq!(dummy.raw_flags(), 0x1000);
                    }
                    assert_eq!(dummy.snapshot().coord, (21, 22));

                    dummy.reconstruct_for_map_resize();
                    assert_eq!(dummy.snapshot().coord, (0, 0));
                    assert_eq!(dummy.raw_flags(), 0);
                    assert_eq!(dummy.neighbor_count(), 0);
                    dummy.stamp_coord(55, 56);
                }

                // Outer detached run resumed with its private scratch intact.
                assert!(dummy.detached_on_this_thread());
                assert_eq!(dummy.snapshot().coord, (31, 32));
            }
            // Live canonical state retains every attached mutation.
            assert_eq!(dummy.snapshot().coord, (55, 56));
            assert_eq!(dummy.raw_flags(), 0);
            assert_eq!(dummy.neighbor_count(), 0);
        }

        // Dropping `CanonicalWriteGuard` restores unguarded thread behavior.
        assert!(!dummy.canonical_writes_guarded_on_this_thread());
        dummy.stamp_coord(13, 14);
        assert_eq!(dummy.snapshot().coord, (13, 14));
    }
}
