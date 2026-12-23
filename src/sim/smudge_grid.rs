//! Per-cell mutable smudge state — runtime craters, scorch marks, and pre-placed map decals.
//!
//! Seeded from the map's [Smudge] section at sim init, mutated by the smudge
//! dispatcher during combat.
//!
//! Dependency rules: depends on rules/, map/, and other sim/ modules.
//! Never depends on render/, ui/, audio/, net/.

use crate::map::cell_index::NativeCellIdentity;
use crate::map::map_file::MapSmudgeEntry;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::smudge_type::SmudgeTypeRegistry;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::util::synced::{ChunkedVec, Synced};
use std::collections::BTreeMap;
use std::hash::Hash;

/// Runtime SmudgeClass identity, independently retained until the shared
/// deferred destructor. Smudge marks are CellClass state, not this lifetime.
/// Full native6B4A50/6B4BE0/6B4FA0 comparison:
/// tools/spatial_oracle/building_death_anims_joined_stock_smudges.json.
#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub struct SmudgeObject {
    stable_id: u64,
    native_unique_id: i32,
    type_id: u16,
    location: SimCoord,
    object_alive: bool,
    in_limbo: bool,
}

impl SmudgeObject {
    pub fn stable_id(&self) -> u64 {
        self.stable_id
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn type_id(&self) -> u16 {
        self.type_id
    }
    pub fn location(&self) -> SimCoord {
        self.location
    }
    pub fn object_alive(&self) -> bool {
        self.object_alive
    }
    pub fn in_limbo(&self) -> bool {
        self.in_limbo
    }
    // ObjectCtor5F3900's Health255 is unchanged by Smudge Mark/UnInit/dtor.
    pub fn health(&self) -> i32 {
        255
    }
}

/// Split borrows of the existing ID owners at one runtime constructor. The
/// dispatch commits exactly one producer request, which can construct at most
/// one Smudge. Simulation then runs the common UnInit callbacks at once
/// (`commit_smudge_request_inline`), or, for an anim's Middle, after the
/// anim's turn ([`crate::sim::anim_class::AnimFollowUp::RetireSmudge`]).
pub struct SmudgeConstruction<'a> {
    stable_ids: &'a mut crate::sim::world::substrate_state::StableIdCursor,
    entities: &'a crate::sim::entity_store::EntityStore,
    native_ids: &'a mut Option<crate::sim::native_identity_state::NativeUniqueIdCursor>,
    scenario_init_priority: bool,
    constructed_id: Option<u64>,
}

impl<'a> SmudgeConstruction<'a> {
    pub fn new(
        stable_ids: &'a mut crate::sim::world::substrate_state::StableIdCursor,
        entities: &'a crate::sim::entity_store::EntityStore,
        native_ids: &'a mut Option<crate::sim::native_identity_state::NativeUniqueIdCursor>,
        scenario_init_priority: bool,
    ) -> Self {
        Self {
            stable_ids,
            entities,
            native_ids,
            scenario_init_priority,
            constructed_id: None,
        }
    }

    pub fn constructed_id(&self) -> Option<u64> {
        self.constructed_id
    }

    fn construct(&mut self, grid: &mut SmudgeGrid, type_id: u16, location: SimCoord) {
        assert!(
            self.constructed_id.is_none(),
            "one smudge per producer request"
        );
        let stable_id = self.stable_ids.allocate(self.entities);
        let native_unique_id =
            crate::sim::native_identity_state::NativeUniqueIdCursor::assign_runtime(
                self.native_ids,
            );
        let previous = grid.objects.insert(
            stable_id,
            SmudgeObject {
                stable_id,
                native_unique_id,
                type_id,
                location,
                object_alive: true,
                in_limbo: false,
            },
        );
        assert!(previous.is_none(), "Smudge {stable_id} already exists");
        self.constructed_id = Some(stable_id);
    }
}

/// Smudge category — Burn for scorches, Crater for explosion craters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmudgeKind {
    Burn,
    Crater,
}

/// Per-cell smudge slot.
///
/// `type_id` indexes into SmudgeTypeRegistry. None = no smudge on this cell.
/// `frame_offset` is native Cell+11F: the low byte of `y * Width + x`.
/// Removal and drawing decode it with the current signed type Width. It can
/// wrap to zero inside a large footprint; no separately saved origin owns it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct SmudgeCell {
    pub type_id: Option<u16>,
    pub frame_offset: u8,
}

/// Per-cell smudge grid. Flat Vec indexed by `ry * width + rx`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SmudgeGrid {
    width: u16,
    height: u16,
    /// Synced in chunks into the presentation copy (docs/en/sim-thread.md).
    cells: ChunkedVec<SmudgeCell>,
    /// Generic Object/SmudgeClass vector membership lasts through UnInit.
    /// Never joins Logic; scalar destruction removes only the object.
    objects: Synced<BTreeMap<u64, SmudgeObject>>,
    /// Cells mutated this tick — drained per tick by the render-update path.
    /// Not part of game state; never serialized.
    #[serde(skip, default)]
    dirty_cells: Vec<(u16, u16)>,
}

impl SmudgeGrid {
    pub fn new(width: u16, height: u16) -> Self {
        let count: usize = width as usize * height as usize;
        Self {
            width,
            height,
            cells: ChunkedVec::filled(SmudgeCell::default(), count),
            objects: Synced::default(),
            dirty_cells: Vec::new(),
        }
    }

    pub fn width(&self) -> u16 {
        self.width
    }
    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn objects(&self) -> impl Iterator<Item = (u64, &SmudgeObject)> {
        self.objects.iter().map(|(&id, object)| (id, object))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_object_for_test(
        &mut self,
        stable_id: u64,
        type_id: u16,
        location: SimCoord,
    ) -> u64 {
        self.objects.insert(
            stable_id,
            SmudgeObject {
                stable_id,
                native_unique_id: 0,
                type_id,
                location,
                object_alive: true,
                in_limbo: false,
            },
        );
        stable_id
    }

    pub fn object(&self, id: u64) -> Option<&SmudgeObject> {
        self.objects.get(&id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn object_count(&self) -> usize {
        self.objects.len()
    }

    /// ObjectUnInit5F65F0/Conceal5F4D20 writes these only after both expiry
    /// broadcasts. The already-written cell footprint remains unchanged.
    pub fn finish_uninit(&mut self, id: u64) {
        let object = self.objects.get_mut(&id).expect("Smudge UnInit identity");
        object.in_limbo = true;
        object.object_alive = false;
    }

    pub fn finalize_remove(&mut self, id: u64) -> Option<SmudgeObject> {
        self.objects.remove(&id)
    }

    pub fn fold_objects(&self, hasher: &mut impl std::hash::Hasher) {
        if !self.objects.is_empty() {
            b"runtime-smudge-objects-v1".hash(hasher);
            self.objects.hash(hasher);
        }
    }

    pub fn cell(&self, rx: u16, ry: u16) -> &SmudgeCell {
        match self.index_of(rx, ry) {
            Some(i) => &self.cells[i],
            None => &DEFAULT_CELL,
        }
    }

    fn index_of(&self, rx: u16, ry: u16) -> Option<usize> {
        if rx >= self.width || ry >= self.height {
            None
        } else {
            Some(ry as usize * self.width as usize + rx as usize)
        }
    }

    /// Whether [`Self::drain_dirty`] would return any cell.
    pub fn has_dirty(&self) -> bool {
        !self.dirty_cells.is_empty()
    }

    pub fn drain_dirty(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.dirty_cells)
    }

    /// Raw CellClass Mark(1) writer: clear only this cell's native smudge slot
    /// and data byte, without decoding a surrounding footprint.
    pub fn clear_cell_slot(&mut self, rx: u16, ry: u16) -> bool {
        let Some(index) = self.index_of(rx, ry) else {
            return false;
        };
        if self.cells[index] == SmudgeCell::default() {
            return false;
        }
        self.cells[index] = SmudgeCell::default();
        self.dirty_cells.push((rx, ry));
        true
    }

    /// Map588AC0's per-source footprint removal. The origin is decoded from
    /// native Cell+11F / Type.Width, not from Rust's cached footprint origin.
    /// Each target clears only Cell+48; data and SmudgeClass lifetime survive.
    /// Original Execute1186E2C20 calls this in allocated578350/578290 order.
    pub fn clear_footprint_identity_at(
        &mut self,
        source: (i16, i16),
        registry: &SmudgeTypeRegistry,
        terrain: &ResolvedTerrainGrid,
        mut visit: impl FnMut(NativeCellIdentity, (i16, i16), bool),
    ) -> Option<usize> {
        let query = NativeCellQuery::canonical(terrain);
        let source = query.lookup(source);
        let source_coord = query.coord(source);
        let (type_id, data) = match source {
            NativeCellIdentity::Real(_) => {
                let value = self.cell(source_coord.0 as u16, source_coord.1 as u16);
                (value.type_id, value.frame_offset)
            }
            NativeCellIdentity::Dummy => {
                let (id, data) = query.dummy().smudge_identity_data();
                (
                    if id == -1 {
                        None
                    } else {
                        Some(u16::try_from(id).ok()?)
                    },
                    data,
                )
            }
        };
        let Some(type_id) = type_id else {
            return Some(0);
        };
        let definition = registry.get(type_id)?;
        // Both Map588B3D and Building43F33F/43F846 divide before testing
        // either loop bound. A zero divisor refuses this source safely.
        let (dx, dy) = definition.encoded_cell_offset(data)?;
        if definition.width <= 0 || definition.height <= 0 {
            return Some(0);
        }
        let origin = (
            source_coord.0.wrapping_sub(dx as i16),
            source_coord.1.wrapping_sub(dy as i16),
        );
        let mut changed = 0;
        for dy in 0..definition.height {
            for dx in 0..definition.width {
                //588B80..BA4: signed-word linear lookup and shared Dummy stamp.
                let selected = query.lookup((
                    origin.0.wrapping_add(dx as i16),
                    origin.1.wrapping_add(dy as i16),
                ));
                let at = query.coord(selected);
                let did_change = match selected {
                    NativeCellIdentity::Real(_) => {
                        let value = self
                            .index_of(at.0 as u16, at.1 as u16)
                            .is_some_and(|index| self.cells[index].type_id.take().is_some());
                        changed += usize::from(value);
                        value
                    }
                    NativeCellIdentity::Dummy => {
                        let dummy = query.dummy();
                        let (id, data) = dummy.smudge_identity_data();
                        dummy.write_smudge_identity_data(-1, data);
                        id != -1
                    }
                };
                // Building43F3DA/43F8DB invalidates every visited target;
                // the Map caller retains its changed-cell adapter separately.
                visit(selected, at, did_change);
            }
        }
        Some(changed)
    }

    pub fn iter_occupied(&self) -> impl Iterator<Item = (u16, u16, &SmudgeCell)> {
        self.cells.iter().enumerate().filter_map(move |(idx, c)| {
            if c.type_id.is_some() {
                let rx = (idx % self.width as usize) as u16;
                let ry = (idx / self.width as usize) as u16;
                Some((rx, ry, c))
            } else {
                None
            }
        })
    }

    /// Test-only direct cell mutation. Bypasses CanPlaceHere — use only in
    /// unit tests that need to seed a known SmudgeGrid state for hashing or
    /// snapshot round-trip verification.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_force_set(&mut self, rx: u16, ry: u16, cell: SmudgeCell) {
        if let Some(idx) = self.index_of(rx, ry) {
            self.cells[idx] = cell;
            self.dirty_cells.push((rx, ry));
        }
    }
}

const DEFAULT_CELL: SmudgeCell = SmudgeCell {
    type_id: None,
    frame_offset: 0,
};

/// Older diagnostic recordings built their starting marks with the same
/// placement checks as combat impacts. Those marks affect the state hash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapSmudgePlacement {
    #[default]
    Authored,
    LegacyReplay,
}

impl SmudgeGrid {
    pub fn from_map_entries(
        entries: &[MapSmudgeEntry],
        registry: &SmudgeTypeRegistry,
        terrain: &ResolvedTerrainGrid,
        overlay: &OverlayGrid,
        width: u16,
        height: u16,
    ) -> Self {
        Self::from_map_entries_with_mode(
            entries,
            registry,
            terrain,
            overlay,
            width,
            height,
            MapSmudgePlacement::Authored,
        )
    }

    pub fn from_map_entries_with_mode(
        entries: &[MapSmudgeEntry],
        registry: &SmudgeTypeRegistry,
        terrain: &ResolvedTerrainGrid,
        overlay: &OverlayGrid,
        width: u16,
        height: u16,
        mode: MapSmudgePlacement,
    ) -> Self {
        let mut grid = Self::new(width, height);
        for entry in entries {
            let Some(type_id) = registry.find_by_name(&entry.type_name) else {
                log::warn!(
                    "[Smudge] entry references unknown SmudgeType '{}', skipping",
                    entry.type_name
                );
                continue;
            };
            let Some(def) = registry.get(type_id) else {
                continue;
            };
            let origin = (entry.rx as i16, entry.ry as i16);
            // The stock footprints are 1x1, 1x2, 2x1 and 2x2. Stamp these
            // directly in file order, retaining the guard against aliased
            // origins. Larger custom marks keep the old overlap check so
            // repeated rows cannot queue a whole map of dirty cells each.
            let side = i32::from(terrain.cell_grid().side());
            if def.width > side || def.height > side {
                continue;
            }
            if mode == MapSmudgePlacement::Authored && def.width <= 2 && def.height <= 2 {
                // A mark can start just outside the allocated diamond yet
                // cover real cells. Reject off-grid coordinates before the
                // packed cell lookup can wrap them onto another row.
                if entry.rx >= terrain.width() || entry.ry >= terrain.height() {
                    continue;
                }
            } else if !grid.passes_placement_gates(
                origin, def.width, def.height, terrain, overlay, None, false,
            ) {
                continue;
            }
            grid.write_footprint(origin, type_id, def.width, def.height, terrain);
        }
        // Keep native construction invalidation visible; app initialization
        // publishes this queue synchronously after installing the grid.
        grid
    }
}

impl SmudgeGrid {
    /// `SmudgeTypeClass::CanPlace @ 0x006B5F80`. Each footprint cell, y outer
    /// and x inner, is `origin + (x, y)` in 16-bit sums resolved by
    /// `MapClass::GetCell @ 0x005657A0`: a real cell, or the shared dummy with
    /// its coordinate stamped. After that lookup the cell fails unless the
    /// origin is In_Bounds, the cell is unsloped and free of smudge and
    /// overlay, holds no building (skipped when `allow_building`), and its
    /// current tile is Morphable (an index outside the theater, the dummy's
    /// 0xFFFF included, reads tile 0). The first failing cell ends the check,
    /// so later cells are not looked up.
    ///
    /// `allow_building` is gamemd's force argument: when set, the building
    /// lookup is skipped entirely and a smudge may land under a structure. The
    /// spawners pass their `forceBig` flag straight through, so a
    /// building-destruction centre mark is exempt while ordinary anim and
    /// survivor marks are not.
    ///
    /// A footprint running off the Size diamond reads the dummy, and passes
    /// while the dummy is unsloped, unmarked and free of overlay, and tile 0 is
    /// Morphable (as in the retail theaters). `write_footprint` then marks the
    /// dummy, so no later footprint touching it passes until the dummy is
    /// constructed again.
    ///
    /// Residual: the dummy's ground object list (+0xE4) has no Rust owner, so
    /// the building lookup finds nothing there. Trigger: a building on that
    /// list (whether a foundation running off the diamond links one there is
    /// not traced). Effect: native refuses a non-forced mark touching the
    /// dummy; here it passes. Frequency: such a building plus a mark over one
    /// cell wide or tall on the diamond's right or bottom edge.
    fn passes_placement_gates(
        &self,
        origin: (i16, i16),
        w: i32,
        h: i32,
        terrain: &ResolvedTerrainGrid,
        overlay: &OverlayGrid,
        occupancy: Option<&OccupancyGrid>,
        allow_building: bool,
    ) -> bool {
        // CanPlace6B5F95/6B5FA9 succeeds without any cell lookup for an
        // empty signed footprint, even when its origin would be blocked.
        if w <= 0 || h <= 0 {
            return true;
        }
        let in_bounds = origin_in_bounds(terrain, origin);
        for dy in 0..h {
            for dx in 0..w {
                let cell = terrain.native_cell_identity((
                    origin.0.wrapping_add(dx as i16),
                    origin.1.wrapping_add(dy as i16),
                ));
                if !in_bounds || terrain.native_cell_ground_fields(cell).1 != 0 {
                    return false;
                }
                let clear = match cell {
                    NativeCellIdentity::Real(_) => {
                        let (x, y) = terrain.native_cell_coord(cell);
                        let (x, y) = (x as u16, y as u16);
                        self.cell(x, y).type_id.is_none()
                            && overlay.cell(x, y).overlay_id.is_none()
                            && (allow_building
                                || occupancy.is_none_or(|occ| {
                                    // 6B6011: only absence of the first ground Building admits.
                                    occ.first_building_on_layer(
                                        x,
                                        y,
                                        crate::sim::movement::locomotor::MovementLayer::Ground,
                                    )
                                    .is_none()
                                }))
                    }
                    NativeCellIdentity::Dummy => {
                        let dummy = terrain.shared_cell_dummy();
                        dummy.smudge_identity_data().0 == -1
                            && dummy.overlay_identity_state().0 == -1
                    }
                };
                if !clear || !terrain.native_cell_accepts_smudge(cell) {
                    return false;
                }
            }
        }
        true
    }

    /// `SmudgeTypeClass::Place @ 0x006B6080`: each footprint cell, in
    /// CanPlace's order and through GetCell again, takes the type (+0x48) and
    /// SmudgeData `y * Width + x` in byte arithmetic (+0x11F). The dummy's
    /// slot belongs to [`SharedCellDummy`](crate::map::resolved_terrain::SharedCellDummy);
    /// a later dummy cell of the same footprint overwrites an earlier one.
    fn write_footprint(
        &mut self,
        origin: (i16, i16),
        type_id: u16,
        w: i32,
        h: i32,
        terrain: &ResolvedTerrainGrid,
    ) {
        // Place6B6090/6B60A4 has no writes for either nonpositive bound.
        if w <= 0 || h <= 0 {
            return;
        }
        for dy in 0..h {
            for dx in 0..w {
                let data = (dy as u8).wrapping_mul(w as u8).wrapping_add(dx as u8);
                let cell = terrain.native_cell_identity((
                    origin.0.wrapping_add(dx as i16),
                    origin.1.wrapping_add(dy as i16),
                ));
                if cell == NativeCellIdentity::Dummy {
                    terrain
                        .shared_cell_dummy()
                        .write_smudge_identity_data(i32::from(type_id), data);
                    continue;
                }
                let (x, y) = terrain.native_cell_coord(cell);
                let (x, y) = (x as u16, y as u16);
                let Some(index) = self.index_of(x, y) else {
                    continue;
                };
                self.cells[index] = SmudgeCell {
                    type_id: Some(type_id),
                    frame_offset: data,
                };
                self.dirty_cells.push((x, y));
            }
        }
    }
}

/// `MapClass::In_Bounds @ 0x00568300` on CanPlace's origin. Map load
/// allocates a CellClass for exactly the Size diamond's cells (the terrain
/// grid's allocation plane), so an origin in the diamond is an allocated
/// slot; an x outside 0..512 is excluded because the 512-wide stride would
/// alias it onto another row's slot.
fn origin_in_bounds(terrain: &ResolvedTerrainGrid, origin: (i16, i16)) -> bool {
    (0..terrain.cell_grid().side() as i16).contains(&origin.0)
        && terrain
            .native_fixed_cell_index(origin.0, origin.1)
            .is_some()
}

impl SmudgeGrid {
    /// Try to place a smudge of the given kind at `coord` (lepton-space).
    ///
    /// Mirrors the two-pass selection both gamemd smudge spawners share.
    /// Pass 1 walks every SmudgeType carrying the requested Crater/Burn flag
    /// and runs the placement check (`CanPlaceHere`) on each candidate *at the
    /// target cell*, keeping only the types whose W×H footprint actually fits —
    /// this is the *placeable* list. Pass 2 applies the size preference over
    /// that placeable list. The random pick then runs over a list every entry
    /// of which is already known to fit, so the pick can never fail: if any
    /// type fits, a smudge is placed.
    ///
    /// Two consequences of that ordering, both load-bearing:
    /// - a cell that already carries one smudge, or sits under a structure on
    ///   the `force_big` path, still receives a mark whenever *some* smaller or
    ///   offset-free type fits, instead of silently dropping the mark because
    ///   the drawn type happened not to fit;
    /// - when nothing fits at all the function returns before touching the RNG,
    ///   so the shared scenario cursor does not advance on a no-op.
    ///
    /// `force_big` doubles as gamemd's `allowBuilding` argument to the
    /// placement check, so building-destruction centre marks skip the
    /// building-occupancy gate.
    ///
    /// Returns true if a smudge was placed, false otherwise. Native execution
    /// of both placers over MapClass's cell table, through Place's writes:
    /// `tools/spatial_oracle/smudge_can_place.py` (`placer`).
    /// Ore mutation is caller-specific: `AnimClass::Middle @ 0x00424F00`
    /// reduces tiberium before its crater attempt, even on placement failure;
    /// direct `BuildingClass::DestructionEffects @ 0x004415F0` and
    /// `BuildingClass::SpawnSurvivors @ 0x00442D90` callers do not.
    pub fn try_place(
        &mut self,
        kind: SmudgeKind,
        coord: SimCoord,
        dmg: i32,
        dmg2: i32,
        force_big: bool,
        registry: &SmudgeTypeRegistry,
        terrain: &ResolvedTerrainGrid,
        overlay: &OverlayGrid,
        occupancy: &OccupancyGrid,
        rng: &mut SimRng,
        construction: Option<&mut SmudgeConstruction<'_>>,
    ) -> bool {
        // The placers' cell: the coordinate over 256 toward zero (`cdq; and edx,
        // 0xFF; add; sar 8`) in 16-bit words. Cell (0, 0), the sentinel
        // `0x00B0B788` (zeroed by `0x006B5210`), places nothing without a draw;
        // a cell off the map, negative included, fails every candidate's origin
        // check after its lookups.
        let origin = ((coord.x / 256) as i16, (coord.y / 256) as i16);
        if origin == (0, 0) {
            return false;
        }

        // Pass 1 — flag filter and per-candidate placement check.
        let mut placeable: Vec<(u16, i32, i32)> = Vec::new();
        for (id, def) in registry.iter_with_id() {
            let flagged = match kind {
                SmudgeKind::Burn => def.burn,
                SmudgeKind::Crater => def.crater,
            };
            if !flagged {
                continue;
            }
            if self.passes_placement_gates(
                origin,
                def.width,
                def.height,
                terrain,
                overlay,
                Some(occupancy),
                force_big,
            ) {
                placeable.push((id, def.width, def.height));
            }
        }
        let Some(chosen_id) = pick_smudge_candidate(&placeable, dmg, dmg2, force_big, rng) else {
            return false;
        };
        let chosen = registry.get(chosen_id).unwrap();
        if let Some(construction) = construction {
            // Actual constructor assigns/registers ID before Mark6B4BE0.
            // Its Mark1 repeats CanPlace6B5F80 with allowBuilding1, unless
            // the shared Scenario-init priority bracket skips that check.
            construction.construct(self, chosen_id, coord);
            if !construction.scenario_init_priority
                && !self.passes_placement_gates(
                    origin,
                    chosen.width,
                    chosen.height,
                    terrain,
                    overlay,
                    Some(occupancy),
                    true,
                )
            {
                return false;
            }
        } else {
            // Existing primitive oracles hook the full constructor and check
            // only numeric placement. Production always owns its lifetime.
            #[cfg(not(any(test, feature = "test-support")))]
            panic!("runtime Smudge requires the shared ID owners");
        }
        self.write_footprint(origin, chosen_id, chosen.width, chosen.height, terrain);
        true
    }
}

/// The pick of `0x006B59A0` / `0x006B5C90` over the `placeable` candidates
/// (type id, width, height, in registry order):
/// - nothing placeable: no pick and no draw;
/// - the preferred list: with `force_big`, types at least 2x2; otherwise 1x1
///   types, or every type when the anim frame is wider than 0x3C and taller
///   than 0x32;
/// - one `RandomRanged(0, n - 1)` over the preferred list, or over the whole
///   placeable list when none is preferred (no draw when `n` is 1).
///
/// Native execution: `tools/spatial_oracle/anim_middle.py` and
/// `smudge_can_place.py` (`placer`, `centre_mark`).
pub fn pick_smudge_candidate(
    placeable: &[(u16, i32, i32)],
    width: i32,
    height: i32,
    force_big: bool,
    rng: &mut SimRng,
) -> Option<u16> {
    if placeable.is_empty() {
        return None;
    }
    let preferred: Vec<u16> = placeable
        .iter()
        .filter(|&&(_, w, h)| {
            if force_big {
                w >= 2 && h >= 2
            } else {
                (w == 1 && h == 1) || crate::rules::art_data::smudge_frame_is_large(width, height)
            }
        })
        .map(|&(id, _, _)| id)
        .collect();
    let all: Vec<u16> = placeable.iter().map(|&(id, _, _)| id).collect();
    let pool = if preferred.is_empty() {
        &all
    } else {
        &preferred
    };
    Some(pool[rng.next_range_u32(pool.len() as u32) as usize])
}

/// Lepton-space coord (256 leptons = 1 cell, matches gamemd's CoordStruct).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SimCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// `tools/spatial_oracle/smudge_can_place.json`: native CanPlace, placer and
/// DestructionEffects step 7 rows over a synthetic MapClass cell table, and
/// that table rebuilt in the Rust owners.
#[cfg(any(test, feature = "test-support"))]
pub mod oracle_fixture {
    use super::*;
    use crate::map::playfield::size_diamond_contains;
    use crate::map::resolved_terrain::{current_tile_permissions, test_flat_cell};
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::occupancy::CellListInsertion;
    use serde_json::Value;
    use std::sync::OnceLock;

    /// The grid around the rows' Size 6x4 diamond (x and y 1..=9): its right
    /// column is allocated, so a cell past it is off the grid.
    pub const SIDE: u16 = 10;

    pub fn corpus() -> &'static Value {
        static CORPUS: OnceLock<Value> = OnceLock::new();
        CORPUS.get_or_init(|| {
            serde_json::from_str(crate::test_fixture::text(
                "tools/spatial_oracle/smudge_can_place.json",
            ))
            .unwrap()
        })
    }

    pub fn int(value: &Value) -> i64 {
        value.as_i64().unwrap()
    }

    pub struct OracleMap {
        pub terrain: ResolvedTerrainGrid,
        pub overlay: OverlayGrid,
        pub smudges: SmudgeGrid,
        pub occupancy: OccupancyGrid,
    }

    /// `maps.<name>`: the allocated Size diamond and each cell's current tile
    /// (Morphable through the production query over a one-tile-per-set theater
    /// INI and the production reader; the constructor's 0xFFFF where unset),
    /// slope, overlay, smudge and ground objects; the shared dummy's smudge
    /// slot, its 0xFFFF tile's Morphable and `dummy_coord_before`.
    pub fn map(name: &str) -> OracleMap {
        let spec = &corpus()["maps"][name];
        let size: Vec<i32> = spec["size"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| int(v) as i32)
            .collect();
        let lookup = tile_lookup(spec);
        let cells = spec["cells"].as_array().unwrap();
        let spec_cell = |rx: u16, ry: u16| {
            cells
                .iter()
                .find(|cell| int(&cell["x"]) == i64::from(rx) && int(&cell["y"]) == i64::from(ry))
        };
        let mut terrain_cells = Vec::new();
        for ry in 0..SIDE {
            for rx in 0..SIDE {
                let field = |key: &str| spec_cell(rx, ry).and_then(|cell| cell[key].as_i64());
                let mut cell = test_flat_cell(rx, ry);
                cell.final_tile_index = field("tile").unwrap_or(0xFFFF) as i32;
                cell.slope_type = field("slope").unwrap_or(0) as u8;
                cell.accepts_smudge = current_tile_permissions(&lookup, cell.final_tile_index).0;
                terrain_cells.push(cell);
            }
        }
        let mut terrain = ResolvedTerrainGrid::from_cells(SIDE, SIDE, terrain_cells);
        let diamond: Vec<(u16, u16)> = (0..SIDE)
            .flat_map(|ry| (0..SIDE).map(move |rx| (rx, ry)))
            .filter(|&(rx, ry)| size_diamond_contains(size[0], size[1], (rx as i16, ry as i16)))
            .collect();
        assert_eq!(diamond.len(), 44);
        terrain.test_set_native_allocated_cells(&diamond);
        terrain.test_set_dummy_accepts_smudge(current_tile_permissions(&lookup, 0xFFFF).0);
        let dummy = &spec["dummy"];
        if let Some(smudge) = dummy["smudge"].as_i64() {
            terrain
                .shared_cell_dummy()
                .write_smudge_identity_data(smudge as i32, int(&dummy["smudge_data"]) as u8);
        }
        reset_dummy_coord(&terrain);
        let mut overlay = OverlayGrid::new(SIDE, SIDE);
        let mut smudges = SmudgeGrid::new(SIDE, SIDE);
        let mut occupancy = OccupancyGrid::new();
        let mut entity_id = 0;
        for cell in cells {
            let (rx, ry) = (int(&cell["x"]) as u16, int(&cell["y"]) as u16);
            if let Some(id) = cell["overlay"].as_i64() {
                let slot = overlay.cell_mut_for_test(rx, ry);
                slot.overlay_id = Some(id as u16);
                slot.overlay_data = int(&cell["overlay_data"]) as u8;
            }
            if let Some(id) = cell["smudge"].as_i64() {
                smudges.test_force_set(
                    rx,
                    ry,
                    SmudgeCell {
                        type_id: Some(id as u16),
                        frame_offset: int(&cell["smudge_data"]) as u8,
                    },
                );
            }
            for kind in cell["objects"].as_array().into_iter().flatten() {
                entity_id += 1;
                let insertion = if kind == "building" {
                    CellListInsertion::AppendBuilding
                } else {
                    CellListInsertion::PrependNonBuilding
                };
                occupancy.add(rx, ry, entity_id, MovementLayer::Ground, None, insertion);
            }
        }
        let _ = smudges.drain_dirty();
        OracleMap {
            terrain,
            overlay,
            smudges,
            occupancy,
        }
    }

    /// A map spec's IsoTileType Morphable bits as a theater INI of one tile per
    /// set, through the production reader.
    pub fn tile_lookup(spec: &Value) -> crate::map::theater::TilesetLookup {
        let tile_count = int(&spec["tile_count"]) as usize;
        let morphable: Vec<i64> = spec["morphable"]
            .as_array()
            .unwrap()
            .iter()
            .map(int)
            .collect();
        let ini: String = (0..tile_count)
            .map(|tile| {
                let morph = if morphable.contains(&(tile as i64)) {
                    "yes"
                } else {
                    "no"
                };
                format!(
                    "[TileSet{tile:04}]\nTilesInSet=1\nFileName=tile{tile}\nMorphable={morph}\n"
                )
            })
            .collect();
        let lookup = crate::map::theater::parse_tileset_ini(ini.as_bytes(), "tem").unwrap();
        assert_eq!(lookup.len(), tile_count);
        lookup
    }

    /// The rows' [SmudgeTypes] through the production reader; its ids are the
    /// native ArrayIndex (`+0x294`, list order) that Place writes.
    pub fn registry() -> SmudgeTypeRegistry {
        let types = corpus()["smudge_types"].as_array().unwrap();
        let name = |def: &Value| def["name"].as_str().unwrap().to_string();
        let flag = |def: &Value, key: &str| if int(&def[key]) != 0 { "yes" } else { "no" };
        let mut ini = String::from("[SmudgeTypes]\n");
        for (index, def) in types.iter().enumerate() {
            ini += &format!("{}={}\n", index + 1, name(def));
        }
        for def in types {
            ini += &format!(
                "[{}]\nBurn={}\nCrater={}\nWidth={}\nHeight={}\n",
                name(def),
                flag(def, "burn"),
                flag(def, "crater"),
                int(&def["width"]),
                int(&def["height"])
            );
        }
        let registry = SmudgeTypeRegistry::from_rules_ini(
            &crate::rules::ini_parser::IniFile::from_bytes(ini.as_bytes()).unwrap(),
        );
        for (index, def) in types.iter().enumerate() {
            assert_eq!(registry.find_by_name(&name(def)), Some(index as u16));
        }
        registry
    }

    /// A row's Scenario RNG as seeded, checked against the native state.
    pub fn seeded_rng(row: &Value) -> SimRng {
        let seed = row["input"]["seed"].as_u64().unwrap();
        let rng = SimRng::new(seed);
        assert_eq!(
            rng.native_state_hex(),
            corpus()["seed_states"][seed.to_string()].as_str().unwrap()
        );
        rng
    }

    /// The shared dummy's coordinate as the harness sets it before a row.
    pub fn reset_dummy_coord(terrain: &ResolvedTerrainGrid) {
        let coord = corpus()["dummy_coord_before"].as_array().unwrap();
        terrain
            .shared_cell_dummy()
            .stamp_coord(int(&coord[0]) as i32, int(&coord[1]) as i32);
    }

    pub fn dummy_coord(terrain: &ResolvedTerrainGrid) -> Value {
        let (x, y) = terrain.shared_cell_dummy().snapshot().coord;
        serde_json::json!([x, y])
    }

    /// Place's writes to real cells as (cell, SmudgeTypeIndex, SmudgeData), in
    /// its y-outer order, against `after`'s marks that `before` lacks; then the
    /// shared dummy's coordinate, SmudgeTypeIndex and SmudgeData afterwards.
    pub fn assert_marks(
        before: &SmudgeGrid,
        after: &SmudgeGrid,
        terrain: &ResolvedTerrainGrid,
        row: &Value,
    ) {
        let native: Vec<_> = row["marked"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|mark| mark["dummy"] == false)
            .map(|mark| {
                let cell = mark["cell"].as_array().unwrap();
                (
                    (int(&cell[1]) as u16, int(&cell[0]) as u16),
                    Some(int(&mark["type"]) as u16),
                    int(&mark["data"]) as u8,
                )
            })
            .collect();
        let mut actual: Vec<_> = after
            .iter_occupied()
            .filter(|&(rx, ry, cell)| before.cell(rx, ry) != cell)
            .map(|(rx, ry, cell)| ((ry, rx), cell.type_id, cell.frame_offset))
            .collect();
        actual.sort();
        assert_eq!(actual, native, "{}", row["input"]);
        let (smudge, smudge_data) = terrain.shared_cell_dummy().smudge_identity_data();
        assert_eq!(
            serde_json::json!({
                "coord": dummy_coord(terrain),
                "smudge": smudge,
                "smudge_data": smudge_data,
            }),
            row["dummy"],
            "{}",
            row["input"]
        );
    }
}

impl SmudgeGrid {
    /// Bring `mirror`, the presentation copy of the world's grid, up to
    /// this one (docs/en/sim-thread.md).
    pub fn sync_into(&mut self, mirror: &mut Self) {
        let Self {
            width,
            height,
            cells,
            objects,
            dirty_cells,
        } = self;
        mirror.width = *width;
        mirror.height = *height;
        cells.sync_into(&mut mirror.cells);
        objects.sync_into(&mut mirror.objects);
        mirror.dirty_cells.clone_from(dirty_cells);
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::ResolvedTerrainCell;

    fn make_terrain(w: u16, h: u16, accepts: bool) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(w, h, |rx, ry| ResolvedTerrainCell {
            filled_clear: true,
            accepts_smudge: accepts,
            ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
        })
    }

    fn registry_1x1_and_2x2_craters() -> SmudgeTypeRegistry {
        let ini = crate::rules::ini_parser::IniFile::from_bytes(
            b"[SmudgeTypes]\n1=CR1\n2=CR2\n\
              [CR1]\nCrater=yes\nWidth=1\nHeight=1\n\
              [CR2]\nCrater=yes\nWidth=2\nHeight=2\n",
        )
        .unwrap();
        SmudgeTypeRegistry::from_rules_ini(&ini)
    }

    #[test]
    fn authored_marks_replace_cells_in_order_and_block_later_impact_draws() {
        let registry =
            SmudgeTypeRegistry::from_rules_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[SmudgeTypes]\n1=CRATER01\n2=CRATER11\n3=BURNT01\n\
             [CRATER01]\nCrater=yes\n[CRATER11]\nCrater=yes\nWidth=2\nHeight=2\n\
             [BURNT01]\nBurn=yes\n",
            ));
        let small = ["CRATER01"];
        let big = ["CRATER11"];
        let single = [Some(0), None, None, None];
        let burn = [Some(2), None, None, None];
        let square = [Some(1); 4];
        let replaced = [Some(2), Some(1), Some(1), Some(1)];
        let cells = [(3, 3), (4, 3), (3, 4), (4, 4)];
        // Each case first loads a map, then simulates an explosion at the
        // origin after any obstruction has been removed.
        for (names, wall, slope, morphable, expected) in [
            (small.as_slice(), None, 0, true, single),
            (&small, Some(0), 0, true, single),
            (&["CRATER01", "BURNT01"], None, 0, true, burn),
            (&big, None, 0, true, square),
            (&big, Some(3), 0, true, square),
            (&["CRATER11", "BURNT01"], None, 0, true, replaced),
            (&small, None, 1, true, single),
            (&small, None, 0, false, single),
            (&[], None, 0, true, [None; 4]),
        ] {
            let terrain = crate::map::resolved_terrain::test_grid(8, 8, |x, y| {
                let mut cell = crate::map::resolved_terrain::test_smudge_cell(x, y);
                if (x, y) == cells[0] {
                    cell.slope_type = slope;
                    cell.accepts_smudge = morphable;
                }
                cell
            });
            let mut overlay = OverlayGrid::new(8, 8);
            if let Some(index) = wall {
                let (x, y) = cells[index];
                overlay.place_overlay(x, y, 2, 0);
            }
            let rows: Vec<_> = names
                .iter()
                .map(|name| MapSmudgeEntry {
                    type_name: (*name).into(),
                    rx: 3,
                    ry: 3,
                })
                .collect();
            let mut grid = SmudgeGrid::from_map_entries(&rows, &registry, &terrain, &overlay, 8, 8);
            for (i, (x, y)) in cells.into_iter().enumerate() {
                let mark = grid.cell(x, y);
                assert_eq!(
                    mark.type_id, expected[i],
                    "{names:?} cell {i}, wall {wall:?}"
                );
                assert_eq!(
                    mark.frame_offset,
                    if expected[i].is_some() { i as u8 } else { 0 }
                );
            }
            let mut dirty = Vec::new();
            for &name in names {
                dirty.extend_from_slice(if name == "CRATER11" {
                    &cells[..]
                } else {
                    &cells[..1]
                });
            }
            assert_eq!(grid.drain_dirty(), dirty);
            if let Some(index) = wall {
                let (x, y) = cells[index];
                assert_eq!(overlay.clear_overlay(x, y), Some(2));
            }
            let mut rng = SimRng::new(9);
            let mut control = rng.clone();
            let placed = grid.try_place(
                SmudgeKind::Crater,
                SimCoord {
                    x: 3 * 256 + 128,
                    y: 3 * 256 + 128,
                    z: 0,
                },
                100,
                100,
                false,
                &registry,
                &terrain,
                &overlay,
                &OccupancyGrid::new(),
                &mut rng,
                None,
            );
            assert_eq!(placed, names.is_empty());
            if names.is_empty() {
                // Both crater sizes are candidates for a large impact.
                control.next_range_u32(2);
            }
            assert_eq!(rng.next_u32(), control.next_u32());
        }
    }

    #[test]
    fn authored_mark_across_the_map_edge_keeps_each_surviving_offset() {
        let registry = registry_1x1_and_2x2_craters();
        let mut terrain = make_terrain(8, 8, true);
        let cells = [(4, 3), (3, 4), (4, 4)];
        terrain.test_set_native_allocated_cells(&cells);
        let mut grid = SmudgeGrid::from_map_entries(
            &[MapSmudgeEntry {
                type_name: "CR2".into(),
                rx: 3,
                ry: 3,
            }],
            &registry,
            &terrain,
            &OverlayGrid::new(8, 8),
            8,
            8,
        );
        assert_eq!(grid.drain_dirty(), cells);
        assert_eq!(grid.cell(3, 3).type_id, None);
        assert_eq!(terrain.shared_cell_dummy().smudge_identity_data(), (1, 0));
        for (offset, (x, y)) in cells.into_iter().enumerate() {
            assert_eq!(
                *grid.cell(x, y),
                SmudgeCell {
                    type_id: Some(1),
                    frame_offset: offset as u8 + 1
                }
            );
        }
    }

    #[test]
    fn repeated_large_custom_marks_keep_the_existing_overlap_check() {
        let registry =
            SmudgeTypeRegistry::from_rules_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[SmudgeTypes]\n1=LARGE\n[LARGE]\nWidth=32\nHeight=32\n",
            ));
        let terrain = make_terrain(40, 40, true);
        let rows = vec![
            MapSmudgeEntry {
                type_name: "LARGE".into(),
                rx: 3,
                ry: 3
            };
            128
        ];
        let mut grid = SmudgeGrid::from_map_entries(
            &rows,
            &registry,
            &terrain,
            &OverlayGrid::new(40, 40),
            40,
            40,
        );
        assert_eq!(grid.iter_occupied().count(), 32 * 32);
        assert_eq!(grid.drain_dirty().len(), 32 * 32);
    }

    #[test]
    fn invalid_map_smudges_cannot_alias_a_row_or_expand_into_an_unbounded_walk() {
        let registry =
            SmudgeTypeRegistry::from_rules_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[SmudgeTypes]\n1=CRATER01\n2=INVALID\n[INVALID]\nWidth=2147483647\n",
            ));
        let terrain = make_terrain(8, 8, true);
        let side = terrain.cell_grid().side();
        let rows = [
            ("MISSING", 3, 3),
            ("CRATER01", side + 3, 2),
            ("CRATER01", 3u16.wrapping_sub(side), 4),
            ("INVALID", 3, 3),
        ]
        .map(|(name, rx, ry)| MapSmudgeEntry {
            type_name: name.into(),
            rx,
            ry,
        });
        let grid =
            SmudgeGrid::from_map_entries(&rows, &registry, &terrain, &OverlayGrid::new(8, 8), 8, 8);
        assert_eq!(grid.iter_occupied().count(), 0);
        assert!(!grid.has_dirty());
    }

    #[test]
    fn gsi_04_11_runtime_zero_zero_sentinel_is_not_an_axis_wide_gate() {
        let registry = registry_1x1_and_2x2_craters();
        let terrain = make_terrain(8, 8, true);
        let overlay = OverlayGrid::new(8, 8);
        let occupancy = OccupancyGrid::new();

        let mut origin_grid = SmudgeGrid::new(8, 8);
        let mut origin_rng = SimRng::new(9);
        let origin_state = origin_rng.logical_state();
        assert!(!origin_grid.try_place(
            SmudgeKind::Crater,
            SimCoord {
                x: 128,
                y: 128,
                z: 0,
            },
            100,
            100,
            false,
            &registry,
            &terrain,
            &overlay,
            &occupancy,
            &mut origin_rng,
            None,
        ));
        assert_eq!(origin_rng.logical_state(), origin_state);

        for (rx, ry) in [(0_u16, 1_u16), (1, 0)] {
            let mut grid = SmudgeGrid::new(8, 8);
            let mut rng = SimRng::new(9);
            assert!(grid.try_place(
                SmudgeKind::Crater,
                SimCoord {
                    x: i32::from(rx) * 256 + 128,
                    y: i32::from(ry) * 256 + 128,
                    z: 0,
                },
                100,
                100,
                false,
                &registry,
                &terrain,
                &overlay,
                &occupancy,
                &mut rng,
                None,
            ));
            assert_ne!(rng.logical_state(), SimRng::new(9).logical_state());
        }

        let mut loaded = SmudgeGrid::from_map_entries(
            &[MapSmudgeEntry {
                type_name: "CR1".to_string(),
                rx: 0,
                ry: 0,
            }],
            &registry,
            &terrain,
            &overlay,
            8,
            8,
        );
        assert!(loaded.cell(0, 0).type_id.is_some());
        let _ = loaded.drain_dirty();
    }

    /// `SmudgeTypeClass::CanPlace @ 0x006B5F80` executed over MapClass's cell
    /// table (`tools/spatial_oracle/smudge_can_place.py`, `can_place`): every
    /// origin of a Size 6x4 map and seven off it, six footprints, both force
    /// values, on three variants of the map (tile 0 Morphable or not, the
    /// dummy already marked), with the dummy's coordinate afterwards.
    #[test]
    fn can_place_matches_the_original_over_the_cell_table() {
        use oracle_fixture::{corpus, int};
        let rows = corpus()["can_place"].as_array().unwrap();
        let mut maps = std::collections::HashMap::new();
        for row in rows {
            let name = row["map"].as_str().unwrap();
            let map = maps
                .entry(name)
                .or_insert_with(|| oracle_fixture::map(name));
            let origin = row["origin"].as_array().unwrap();
            oracle_fixture::reset_dummy_coord(&map.terrain);
            let actual = map.smudges.passes_placement_gates(
                (int(&origin[0]) as i16, int(&origin[1]) as i16),
                int(&row["width"]) as i32,
                int(&row["height"]) as i32,
                &map.terrain,
                &map.overlay,
                Some(&map.occupancy),
                int(&row["force"]) == 1,
            );
            assert_eq!(actual, int(&row["result"]) == 1, "{row}");
            assert_eq!(
                oracle_fixture::dummy_coord(&map.terrain),
                row["dummy_coord"],
                "{row}"
            );
        }
        let passed_on_dummy = rows
            .iter()
            .filter(|row| row["dummy_read"] == true && int(&row["result"]) == 1)
            .count();
        assert_eq!((rows.len(), passed_on_dummy), (1836, 156));
    }

    /// The Burn/Crater placers `0x006B59A0` / `0x006B5C90` executed over the
    /// same cell table (`smudge_can_place.py`, `placer`) against `try_place`:
    /// the truncated cell, the (0, 0) sentinel, cells off the map, the CanPlace
    /// sweep, the preference and pick, Place's footprint (type and SmudgeData
    /// per cell, the shared dummy's included) and the Scenario RNG afterwards.
    #[test]
    fn placers_match_the_original_over_the_cell_table() {
        use oracle_fixture::{corpus, int};
        let registry = oracle_fixture::registry();
        let rows = corpus()["placer"].as_array().unwrap();
        for row in rows {
            let input = &row["input"];
            let mut map = oracle_fixture::map(input["map"].as_str().unwrap());
            let before = map.smudges.clone();
            let mut rng = oracle_fixture::seeded_rng(row);
            let coord = input["coord"].as_array().unwrap();
            let kind = if input["kind"] == "burn" {
                SmudgeKind::Burn
            } else {
                SmudgeKind::Crater
            };
            let placed = map.smudges.try_place(
                kind,
                SimCoord {
                    x: int(&coord[0]) as i32,
                    y: int(&coord[1]) as i32,
                    z: int(&coord[2]) as i32,
                },
                int(&input["width"]) as i32,
                int(&input["height"]) as i32,
                int(&input["force"]) == 1,
                &registry,
                &map.terrain,
                &map.overlay,
                &map.occupancy,
                &mut rng,
                None,
            );
            oracle_fixture::assert_marks(&before, &map.smudges, &map.terrain, row);
            assert_eq!(placed, !row["marked"].as_array().unwrap().is_empty());
            assert_eq!(
                rng.native_state_hex(),
                row["rng_after"].as_str().unwrap(),
                "{input}"
            );
        }
        let marked_dummy = rows
            .iter()
            .filter(|row| {
                row["marked"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m["dummy"] == true)
            })
            .count();
        assert_eq!((rows.len(), marked_dummy), (132, 4));
    }
}
