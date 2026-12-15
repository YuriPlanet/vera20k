//! Deterministic fog/shroud visibility state computed from unit vision radii.
//!
//! Each cell has two independent flags: "revealed" (seen at least once) and
//! "visible" (inside a source's current sight). State is stored in a flat
//! Vec<u8> grid per owner for O(1) lookup.
//!
//! A source's sight opens, moves and closes only at native events, each
//! through Simulation's sight owner (`sim/world/shroud_refresh.rs`):
//! `UpdateReveal @ 0x0070AF50` opens it and `ReReveal @ 0x0070B1D0` takes it
//! back.
//! - Unlimbo reveals it (`0x006F6D27`); Limbo releases it (`0x006F6B06`,
//!   `0x006F6B16`), and so does the start of VERA's SHP death sequence,
//!   which stands for the UnInit it defers.
//! - `Simulation::refresh_object_sight` moves it: Unit and Infantry cell
//!   arrivals, the Jumpjet descent, Fly's landing, the high-flyer refresh and
//!   the Spy Plane.
//! - An owner change releases it before the owner store (`0x0070172F`) and
//!   reveals it for the new owner (`0x0070187B`).
//! - An alliance change (MakeAlly, MakeEnemy) releases and reveals an ally's
//!   Buildings on the map whose ally bit changed (`0x004ADEE0`,
//!   `0x004ADCD0`), as the whole-map transitions do on their map.
//! - The parasite's AttachTo refusal releases the sight its Unlimbo opened
//!   (`0x0062AA51`).
//!
//! Between events a footprint stays where the last one put it; the frame
//! pass only ends the frame's derived sight and marks the footprints again.
//!
//! The events draw no RNG. The high-flyer refresh reloads each refreshed
//! viewer's countdown (`SightRefreshTimers`) after its release and reveal.
//! Every walk runs RevealArea's per-cell writer (`0x004A9CA0`), whose
//! discovery callbacks run synchronously and can raise Tags. The Limbo,
//! UnInit, owner change and parasite refusal that release sight keep their
//! own detach calls.
//!
//! ## Performance
//! Direct source-aware writes publish viewer knowledge. Queries use a cached
//! visibility grid so each cell lookup is O(1) instead of iterating all owners.

mod cell_reveal;
mod fog_objects;
pub use fog_objects::{FoggedDrawKind, FoggedDrawRecord, FrozenBuilding};
mod map_journal;
mod map_reveal;
pub(crate) use map_reveal::MapTransition;
mod planes;
use planes::PlaneWrite;
pub use planes::Planes;
mod reveal_viewers;
pub(crate) use reveal_viewers::RevealViewers;
mod shroud_knowledge;
mod sight_sources;
use sight_sources::SightSourceTable;
pub use cell_reveal::SHROUD_EDGE_LUT;
#[cfg(any(test, feature = "test-support"))]
pub use cell_reveal::cell_reveal_fixture::{
    assert_native_cell_history, discovery_corpus, native_map_cell_fixture,
};
use cell_reveal::{CellBounds, DummyVisibility, EdgeCells, MapCellEdgeCache, StaleFrames};
pub use cell_reveal::{ListedEdgeCells, MapCellNotification, MapRevealProjection};
use shroud_knowledge::ShroudKnowledge;
pub use shroud_knowledge::SightAdmission;
pub(crate) use shroud_knowledge::{SightFacts, SightRefreshTimers, SightSource};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::map::houses::HouseAllianceMap;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::movement::ground_pose;
use crate::sim::pathfinding::PathGrid;

/// Bit flag: cell has been seen at least once (persists across ticks).
/// [`OwnerVisibility::cells_raw`] readers such as the radar's GPU
/// composition test this, [`FLAG_GAP_COVERED`] and [`FLAG_GAP_FOG`].
pub const FLAG_REVEALED: u8 = 0x01;
/// Bit flag: cell is currently in line of sight (rebuilt each tick).
const FLAG_VISIBLE: u8 = 0x02;
/// Bit flag: cell is covered by an enemy gap generator (rebuilt each tick).
/// Entities on gap-covered cells are hidden from the local player; terrain
/// renders black (treated as unrevealed).
pub const FLAG_GAP_COVERED: u8 = 0x04;
/// Cell+13C's positive signed count, consumed by the radar's half-bright fog.
/// CreateGap/DestroyGap update it; ordinary frame projection preserves it.
pub const FLAG_GAP_FOG: u8 = 0x08;
// Native70AF50/70B1D0 contribute/remove sustained sight via MapCell4A9CA0.
// Fire4876F0 and Psychic6CD773/6CD79C do not leave that contribution alive.
const FLAG_SUSTAINED_SIGHT: u8 = 0x10;
// Pending native Cell+140 bit20, consumed by578100 on the120-frame Logic rung.
// This is the live bitmap authority; the ground bits must not drive this
// transition.
const FLAG_PENDING_GAP_CONCEAL: u8 = 0x20;
const FLAG_HOSTILE_GAP_PRESENT: u8 = 0x40;
// Effective viewer sight is never re-exported as a local allied source.
const FLAG_EFFECTIVE_GAP_SIGHT: u8 = 0x80;

/// CellClass `+0x12C` ground bits as VERA's sight cache and the cell writers
/// keep them: ground visible (`0x08`) and ground open (`0x10`). Sight sets
/// both; `0x004A9CA0` sets or clears both with `ShroudKnowledge::open`;
/// `0x004AA050` sets `0x08`, and `0x10` where its frame is open. Every
/// writer, including the gap writers (`add_gap_cell`,
/// `remove_gap_cell`) and the whole-map stores, moves `0x08`
/// together with `ShroudKnowledge::open`. `MapClass::IsShrouded` reads that
/// published copy ([`cell_ground_mapped`]); the edge frames and the aircraft
/// fire-location query ([`FogState::is_ground_open`]) read this one.
const GROUND_VISIBLE: u8 = 0x08;
const GROUND_OPEN: u8 = 0x10;

/// The cell flags [`ShroudKnowledge::published_flags`] derives from retained knowledge.
const PUBLISHED_FLAGS: u8 = FLAG_REVEALED
    | FLAG_VISIBLE
    | FLAG_GAP_COVERED
    | FLAG_SUSTAINED_SIGHT
    | FLAG_EFFECTIVE_GAP_SIGHT
    | FLAG_PENDING_GAP_CONCEAL
    | FLAG_HOSTILE_GAP_PRESENT
    | FLAG_GAP_FOG;

/// Map5678E0 clamps its visited disc to10. Native source cached260 retains
/// the raw effective radius; the independent border traversal clamps to11.
pub const MAX_SIGHT_RANGE: u16 = 10;

/// Limit the map walk only. The source keeps its uncapped effective sight.
pub fn sight_radius(radius: i32, ares: bool) -> u16 {
    let limit = if ares {
        crate::sim::cell_rect::MAX_CELL_SPREAD
    } else {
        MAX_SIGHT_RANGE
    };
    radius.clamp(0, i32::from(limit)) as u16
}

/// Moving sources refresh three rings on either side of the cached
/// sight radius. Bound the extended walk before computing either edge.
pub(crate) fn moving_sight_border(radius: i32, ares: bool) -> (i32, i32) {
    if ares {
        let radius = i32::from(sight_radius(radius, true));
        (radius + 3, radius - 3)
    } else {
        (radius.wrapping_add(3), radius.wrapping_sub(3))
    }
}

/// World height of one terrain level, in leptons. Same retail value the
/// coordinate-Z evaluator uses (`util::lepton::LEPTONS_PER_LEVEL`); kept local
/// because the reveal kernel's input is a height, not a bridge or range query.
const LEPTONS_PER_HEIGHT_LEVEL: i32 = 104;

/// Screen height of one isometric cell, in pixels. The reveal centre is pushed
/// toward isometric north by however many whole cells of screen lift the
/// viewer's height buys, so the revealed disc sits under the sprite rather than
/// under its ground shadow.
const CELL_HEIGHT_PX: i32 = crate::map::terrain::TILE_HEIGHT as i32;

/// Percentage of base sight added per elevation step.
///
/// Original: `TechnoClass::UpdateReveal` derives the step count by dividing the
/// object's world Z in leptons by `[General] LeptonsPerSightIncrease`, scales it
/// by ten, then computes `Sight * (1 + 0.01 * that)` — so the combination is
/// multiplicative off world Z, not an additive per-terrain-level bonus, and one
/// step is +10%. Verified 2026-08-04.
const ELEVATION_SIGHT_PERCENT_PER_STEP: i32 = 10;

/// Screen lift, in whole pixels, for an object at `height_leptons` above the
/// map plane. Reproduces the engine's height→screen conversion including its
/// extra-pixel threshold and the `+0.5` that precedes a truncating float→int.
fn height_lift_px(height_leptons: i32) -> i32 {
    crate::util::native_x87::adjust_for_z_standard(height_leptons)
}

/// Cells the reveal spiral's centre is shifted toward isometric north.
///
/// For a ground object standing on terrain level `L` this is `L / 2`, matching
/// the shorthand this used to be written as; for an airborne object it is
/// driven by its lepton altitude instead, which at stock `FlightLevel=1500`
/// works out to 7 cells — the same distance its sprite is drawn above its
/// ground cell.
fn iso_height_shift_cells(height_leptons: i32) -> i32 {
    height_lift_px(height_leptons) / CELL_HEIGHT_PX
}

/// The Cell a conceal circle centres on for `coord`: AdjustForZ6D20E0 of Z
/// divided by -30 with signed truncation, applied in leptons to X and Y
/// before signed /256 and WORD storage, so a ground object on terrain level
/// L lands L/2 Cells north. Original567F70's conceal and the gap
/// generator's CreateGap/DestroyGap (`0x006FB1CB..0x006FB254`,
/// `0x006FB4B1..0x006FB542`) share it.
pub(crate) fn conceal_area_centre(coord: [i32; 3]) -> (i16, i16) {
    let shift = crate::util::native_x87::adjust_for_z_standard(coord[2]) / -30;
    (
        (coord[0].wrapping_add(shift.wrapping_shl(8)) / 256) as i16,
        (coord[1].wrapping_add(shift.wrapping_shl(8)) / 256) as i16,
    )
}

/// Original567F70 conceal geometry, distinct from RevealArea's spiral and
/// sight-height geometry, around [`conceal_area_centre`].
/// DX is the outer loop and the strict signed squared-radius test wraps32.
/// Executed geometry/counter controls: trigger_conceal_area.json (Steam
/// gamemd); no RNG, timer or detach in this traversal.
pub(crate) fn conceal_area_cells(coord: [i32; 3], radius: i32) -> Vec<(u16, u16)> {
    let (x, y) = conceal_area_centre(coord);
    let lower = (-2i32).wrapping_sub(radius);
    let upper = radius.wrapping_add(2);
    let squared_radius = radius.wrapping_add(1).wrapping_mul(radius.wrapping_add(1));
    let mut cells = Vec::new();
    for dx in lower..upper {
        for dy in lower..upper {
            if dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy)) < squared_radius {
                cells.push((
                    x.wrapping_add(dx as i16) as u16,
                    y.wrapping_add(dy as i16) as u16,
                ));
            }
        }
    }
    cells
}

/// Per-owner visibility stored as a flat grid of flag bytes.
///
/// Indexed by `ry * width + rx`. Each byte holds public visibility plus
/// sustained-sight, current hostile coverage and pending-conceal provenance. This gives O(1) per-cell lookups instead of O(log n)
/// with the previous BTreeSet design.
#[derive(Debug, Serialize, Deserialize, Default)]
pub struct OwnerVisibility {
    cells: Vec<u8>,
    width: u16,
    height: u16,
    /// [`GROUND_VISIBLE`] / [`GROUND_OPEN`] per cell, aligned with `cells`.
    ground_flags: Vec<u8>,
    /// Chunked so the presentation copy takes only the chunks a write
    /// touched ([`Self::sync_presentation_into`]).
    shroud_knowledge: crate::util::synced::ChunkedVec<ShroudKnowledge>,
    map_cell_edge_cache: Vec<MapCellEdgeCache>,
    /// Packed ground/fog inputs for Tactical6D8700; rebuilt after loading.
    #[serde(skip)]
    edge_inputs_cache: crate::util::synced::DerivedCache<Vec<u16>>,
    dummy_visibility: DummyVisibility,
    /// The cells the per-frame passes must visit; never saved or hashed.
    #[serde(skip)]
    tracked: TrackedCells,
    /// The cells the next shroud-edge update must visit; never saved or
    /// hashed.
    #[serde(skip)]
    edge_cells: EdgeCells,
    /// The cells whose ground frame a sight border must recompute; never
    /// saved or hashed.
    #[serde(skip)]
    stale_frames: StaleFrames,
}

// `clone_from` keeps the target's arrays: the presentation copy of the world
// (`FogState::presentation_copy`) copies a plane into the previous copy's.
impl Clone for OwnerVisibility {
    fn clone(&self) -> Self {
        let mut copy = Self::default();
        copy.clone_from(self);
        copy
    }

    fn clone_from(&mut self, source: &Self) {
        let Self {
            cells,
            width,
            height,
            ground_flags,
            shroud_knowledge,
            map_cell_edge_cache,
            edge_inputs_cache,
            dummy_visibility,
            tracked,
            edge_cells,
            stale_frames,
        } = source;
        self.cells.clone_from(cells);
        self.width = *width;
        self.height = *height;
        self.ground_flags.clone_from(ground_flags);
        self.shroud_knowledge.clone_from(shroud_knowledge);
        self.map_cell_edge_cache.clone_from(map_cell_edge_cache);
        self.edge_inputs_cache.clone_from(edge_inputs_cache);
        self.dummy_visibility.clone_from(dummy_visibility);
        self.tracked.clone_from(tracked);
        self.edge_cells.clone_from(edge_cells);
        self.stale_frames.clone_from(stale_frames);
    }
}

impl OwnerVisibility {
    /// Bring `mirror`, this plane's presentation copy, up to this plane: as
    /// `mirror.clone_from(self)`, but the shroud knowledge copies only the
    /// chunks written since this plane last synced into `mirror`.
    pub(super) fn sync_presentation_into(&mut self, mirror: &mut Self) {
        let Self {
            cells,
            width,
            height,
            ground_flags,
            shroud_knowledge,
            map_cell_edge_cache,
            edge_inputs_cache,
            dummy_visibility,
            tracked,
            edge_cells,
            stale_frames,
        } = self;
        mirror.cells.clone_from(cells);
        mirror.width = *width;
        mirror.height = *height;
        mirror.ground_flags.clone_from(ground_flags);
        shroud_knowledge.sync_into(&mut mirror.shroud_knowledge);
        mirror.map_cell_edge_cache.clone_from(map_cell_edge_cache);
        mirror.edge_inputs_cache.clone_from(edge_inputs_cache);
        mirror.dummy_visibility.clone_from(dummy_visibility);
        mirror.tracked.clone_from(tracked);
        mirror.edge_cells.clone_from(edge_cells);
        mirror.stale_frames.clone_from(stale_frames);
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests turn this on to run the frame passes over every cell and every
    /// footprint, the reference the tracked passes must match. It is
    /// per-thread: fog work moved to worker threads would not see it.
    pub(crate) static VISIT_EVERY_CELL: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Whether the frame passes skip [`TrackedCells`] (tests only).
pub(crate) fn visit_every_cell() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    return VISIT_EVERY_CELL.get();
    #[cfg(not(any(test, feature = "test-support")))]
    false
}

/// The cells [`OwnerVisibility::clear_frame_sight`] changes, so a frame's
/// work follows what changed rather than the map size.
/// Derived from the grids: when `complete`, every cell's published bits match
/// its knowledge (`publish_knowledge`) and each list holds every cell of its
/// kind, perhaps more than once. A load or a writer that bypasses publishing
/// clears `complete`, and the next clear rebuilds by visiting every cell.
#[derive(Debug, Clone, Default)]
struct TrackedCells {
    complete: bool,
    /// Cells whose `transient_visible` was set.
    transient: Vec<u32>,
    /// Cells published visible while their ground bits lacked
    /// `GROUND_VISIBLE | GROUND_OPEN`.
    unground: Vec<u32>,
    /// Cells whose ground bits a cell writer took off since the last frame
    /// pass (a conceal, a shroud-edge sweep or a reveal that leaves the cell
    /// closed). A pass that marks every retained footprint gives them back
    /// under the footprints that cover them; a tracked pass does that for
    /// these cells alone ([`FogState::mark_cleared_cells`]).
    cleared: Vec<u32>,
}

impl OwnerVisibility {
    /// Create a new zeroed visibility grid of the given dimensions.
    pub fn new(width: u16, height: u16) -> Self {
        let len: usize = (width as usize) * (height as usize);
        Self {
            cells: vec![0u8; len],
            width,
            height,
            ground_flags: vec![0; len],
            shroud_knowledge: crate::util::synced::ChunkedVec::filled(
                ShroudKnowledge::default(),
                len,
            ),
            map_cell_edge_cache: vec![MapCellEdgeCache::default(); len],
            edge_inputs_cache: Default::default(),
            dummy_visibility: DummyVisibility::default(),
            // Every zeroed cell already matches its default knowledge.
            tracked: TrackedCells {
                complete: true,
                ..TrackedCells::default()
            },
            edge_cells: EdgeCells::complete(),
            stale_frames: StaleFrames::current(len),
        }
    }

    /// Index into the flat grid, or None if out of bounds.
    fn index(&self, rx: u16, ry: u16) -> Option<usize> {
        if rx < self.width && ry < self.height {
            Some((ry as usize) * (self.width as usize) + (rx as usize))
        } else {
            None
        }
    }

    /// Returns true if the cell is currently visible (in line of sight).
    pub fn is_visible(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .is_some_and(|i| self.cells[i] & FLAG_VISIBLE != 0)
    }

    /// Returns true if the cell has been revealed at least once.
    pub fn is_revealed(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .is_some_and(|i| self.cells[i] & FLAG_REVEALED != 0)
    }

    /// Returns true if the cell is covered by an enemy gap generator this tick.
    pub fn is_gap_covered(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .is_some_and(|i| self.cells[i] & FLAG_GAP_COVERED != 0)
    }

    /// Returns true if the cell is covered by a friendly gap generator this tick.
    pub fn is_gap_fog(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .is_some_and(|i| self.cells[i] & FLAG_GAP_FOG != 0)
    }

    /// Mark a cell as both visible and revealed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_visible(&mut self, rx: u16, ry: u16) {
        self.mark_sight(rx, ry);
        if let Some(index) = self.index(rx, ry) {
            self.shroud_knowledge[index].mark_visible_for_test();
            self.set_transient_visible(index);
            self.publish_knowledge(index);
        }
    }

    /// Give `index` this frame's transient sight, which the next clear ends.
    fn set_transient_visible(&mut self, index: usize) {
        self.shroud_knowledge[index].see_this_frame();
        self.tracked.transient.push(index as u32);
    }

    /// Mark a cell visible and revealed in this frame's sight, and set its
    /// ground bits.
    /// Production MapCell mapping delivers CleanFog after its synchronous
    /// notification through the world sight owner; this derived frame mark
    /// changes no native Cell visibility or fog-object lifecycle.
    fn mark_sight(&mut self, rx: u16, ry: u16) {
        if let Some(i) = self.index(rx, ry) {
            self.set_ground_bits(i, self.ground_flags[i] | GROUND_VISIBLE | GROUND_OPEN);
            self.cells[i] |= FLAG_VISIBLE | FLAG_REVEALED;
        }
    }

    /// Count a retained footprint in, with `add`, or out of each of its
    /// `cells`' source counts: the local ones for its owner's own plane
    /// (`local`), else the allied ones ([`FogState::retain_sight_admission`]).
    fn count_sources(&mut self, cells: &[(u16, u16)], local: bool, add: bool) {
        for &(x, y) in cells {
            let Some(index) = self.index(x, y) else {
                continue;
            };
            self.shroud_knowledge[index].count_source(local, add);
        }
    }

    /// Clear this frame's sight as the sight pass does, visiting every cell.
    /// The grid stays untracked, so the next pass marks every footprint again.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_all_visible(&mut self) {
        self.clear_every_cell();
        self.tracked.complete = false;
    }

    /// The sight pass's clear, preserving revealed flags: a visible cell
    /// first gets its ground bits; transient sight ends and its published
    /// bits follow the retained knowledge, including friendly gap counts.
    ///
    /// Returns whether the grid was tracked ([`TrackedCells`]): then only
    /// the listed cells can change, and only they are visited.
    fn clear_frame_sight(&mut self) -> bool {
        if !self.tracked.complete || visit_every_cell() {
            self.clear_every_cell();
            return false;
        }
        for unground in 0..self.tracked.unground.len() {
            let index = self.tracked.unground[unground] as usize;
            if self.cells[index] & FLAG_VISIBLE != 0 {
                self.set_ground_bits(
                    index,
                    self.ground_flags[index] | GROUND_VISIBLE | GROUND_OPEN,
                );
            }
        }
        self.tracked.unground.clear();
        let mut transient = std::mem::take(&mut self.tracked.transient);
        for &index in &transient {
            self.shroud_knowledge[index as usize].end_frame_sight();
        }
        // Every other cell's knowledge is unchanged, so publishing it would
        // put back the bits a full clear takes off.
        for &index in &transient {
            self.publish_knowledge(index as usize);
        }
        transient.clear();
        self.tracked.transient = transient;
        true
    }

    /// [`Self::clear_frame_sight`] over every cell, which also makes the
    /// grid tracked: afterwards no cell is transient, every
    /// visible cell has its ground bits, and publishing lists the rest.
    fn clear_every_cell(&mut self) {
        for knowledge in self.shroud_knowledge.iter_mut() {
            knowledge.end_frame_sight();
        }
        for index in 0..self.cells.len() {
            if self.cells[index] & FLAG_VISIBLE != 0 {
                self.set_ground_bits(
                    index,
                    self.ground_flags[index] | GROUND_VISIBLE | GROUND_OPEN,
                );
            }
            self.cells[index] &= !(FLAG_VISIBLE
                | FLAG_GAP_COVERED
                | FLAG_GAP_FOG
                | FLAG_SUSTAINED_SIGHT
                | FLAG_EFFECTIVE_GAP_SIGHT);
        }
        self.tracked.transient.clear();
        self.tracked.unground.clear();
        // This pass marks every retained footprint.
        self.tracked.cleared.clear();
        self.tracked.complete = true;
        for index in 0..self.cells.len() {
            self.publish_knowledge(index);
        }
    }

    /// Set `index`'s published bits from its knowledge, and list it when it
    /// is visible without its ground bits ([`TrackedCells::unground`]).
    fn publish_knowledge(&mut self, index: usize) {
        let cell = &mut self.cells[index];
        let was_pending = *cell & FLAG_PENDING_GAP_CONCEAL != 0;
        *cell = *cell & !PUBLISHED_FLAGS | self.shroud_knowledge[index].published_flags();
        // Every pending writer publishes, so the bit's rise lists the cell.
        if *cell & FLAG_PENDING_GAP_CONCEAL != 0 && !was_pending {
            self.edge_cells.pending.push(index as u32);
        }
        if *cell & FLAG_VISIBLE != 0
            && self.ground_flags[index] & (GROUND_VISIBLE | GROUND_OPEN)
                != GROUND_VISIBLE | GROUND_OPEN
        {
            self.tracked.unground.push(index as u32);
        }
    }

    /// CreateGap6FB170 updates the counter and both ground bits together.
    /// Preserve cache/frame/pending state; later Map5673A0 fire disclosure
    /// must see the erased ground bits and reach its ordinary reveal leaf.
    /// Ares TechnoClass_CreateGap_Optimize (1004D360, hook 0x6FB306) and
    /// DeleteGap_Optimize (1004D3A0, hook 0x6FB5F0) rewrite these cell
    /// updates with fewer GetCellAt calls and the same writes.
    fn add_gap_cell(&mut self, index: usize) {
        if self.shroud_knowledge[index].add_gap() {
            self.set_ground_bits(
                index,
                self.ground_flags[index] & !(GROUND_VISIBLE | GROUND_OPEN),
            );
        }
        self.publish_knowledge(index);
    }

    /// DestroyGap6FB470 restores ground18 only on its SpySat/counter branch.
    fn remove_gap_cell(&mut self, index: usize, spy_sat_active: bool) {
        if self.shroud_knowledge[index].remove_gap(spy_sat_active) {
            self.set_ground_bits(
                index,
                self.ground_flags[index] | GROUND_VISIBLE | GROUND_OPEN,
            );
        }
        self.publish_knowledge(index);
    }

    /// The friendly native +13C event leaf; every published flag has one owner.
    fn count_friendly_gap_cell(&mut self, index: usize, active: bool) {
        self.shroud_knowledge[index].count_friendly_gap(active);
        self.publish_knowledge(index);
    }

    /// Panics unless a tracked grid holds what [`TrackedCells`] promises.
    #[cfg(any(test, feature = "test-support"))]
    fn assert_tracked(&self) {
        if !self.tracked.complete {
            return;
        }
        let listed = |list: &[u32]| {
            let mut listed = vec![false; self.cells.len()];
            for &index in list {
                listed[index as usize] = true;
            }
            listed
        };
        let transient = listed(&self.tracked.transient);
        let unground = listed(&self.tracked.unground);
        for (index, (&cell, knowledge)) in self.cells.iter().zip(&self.shroud_knowledge).enumerate()
        {
            assert_eq!(
                cell & PUBLISHED_FLAGS,
                knowledge.published_flags(),
                "cell {index}: published bits"
            );
            assert!(
                !knowledge.transient_visible() || transient[index],
                "cell {index}: unlisted transient sight"
            );
            assert!(
                cell & FLAG_VISIBLE == 0
                    || self.ground_flags[index] & (GROUND_VISIBLE | GROUND_OPEN)
                        == GROUND_VISIBLE | GROUND_OPEN
                    || unground[index],
                "cell {index}: unlisted visible cell without ground bits"
            );
        }
    }

    /// Borrow the published row-major flags for presentation.
    pub fn cell_flags(&self) -> &[u8] {
        &self.cells
    }

    /// The raw cell flags in row-major order.
    pub fn cells_raw(&self) -> Vec<u8> {
        self.cells.to_vec()
    }

    /// The ground bits in the same row-major order as `cells`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ground_flags_raw(&self) -> Vec<u8> {
        self.ground_flags.to_vec()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn shroud_knowledge_raw(&self) -> Vec<ShroudKnowledge> {
        self.shroud_knowledge.to_vec()
    }

    /// Fold every per-cell grid and the Dummy's state into `hasher`, for the
    /// simulation state hash.
    pub fn hash_cells(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.cells.hash(hasher);
        crate::util::state_hasher::hash_record_iter(
            self.shroud_knowledge.len(),
            self.shroud_knowledge.iter(),
            hasher,
            ShroudKnowledge::hash_record,
        );
        // Cell+13C can be negative while its rendered bit is clear; retain it
        // in the hash because it changes later gap events. Keep zero planes'
        // existing hash stream.
        if self
            .shroud_knowledge
            .iter()
            .any(|cell| cell.friendly_gap_counter() != 0)
        {
            b"friendly-gap-counts-v1".hash(hasher);
            for cell in &self.shroud_knowledge {
                cell.friendly_gap_counter().hash(hasher);
            }
        }
        // The CellClass ground bits the aircraft queries read.
        self.ground_flags.hash(hasher);
        self.hash_map_cell_edge_cache(hasher);
    }

    /// The digest of [`Self::hash_cells`] alone: this viewer's leaf of the
    /// world hash.
    pub fn cells_digest(&self) -> u64 {
        let mut hasher = crate::util::state_hasher::FrameHasher::new();
        self.hash_cells(&mut hasher);
        std::hash::Hasher::finish(&hasher)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn resized_preserving_state(&self, width: u16, height: u16) -> Self {
        let mut expanded = Self::new(width, height);
        expanded.dummy_visibility = self.dummy_visibility;
        for ry in 0..self.height.min(height) {
            for rx in 0..self.width.min(width) {
                let old = ry as usize * self.width as usize + rx as usize;
                let new = ry as usize * width as usize + rx as usize;
                expanded.cells[new] = self.cells[old];
                expanded.shroud_knowledge[new] =
                    self.shroud_knowledge.get(old).copied().unwrap_or_default();
                expanded.ground_flags[new] = self.ground_flags[old];
                expanded.map_cell_edge_cache[new] = self.map_cell_edge_cache[old];
            }
        }
        // The copied transient cells are not listed.
        expanded.tracked.complete = false;
        expanded.edge_cells = EdgeCells::default();
        expanded.stale_frames = StaleFrames::default();
        expanded
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    /// Merge revealed bits from a previous tick's grid into this one.
    /// Cells that were revealed before stay revealed even if no unit sees them now.
    #[cfg(any(test, feature = "test-support"))]
    pub fn merge_revealed_from(&mut self, other: &OwnerVisibility) {
        // A published bit written without its knowledge.
        self.tracked.complete = false;
        // If dimensions differ, fall back to per-cell copy for the overlapping region.
        if self.width == other.width && self.height == other.height {
            for (dst, src) in self.cells.iter_mut().zip(other.cells.iter()) {
                *dst |= *src & FLAG_REVEALED;
            }
        } else {
            let overlap_w: u16 = self.width.min(other.width);
            let overlap_h: u16 = self.height.min(other.height);
            for ry in 0..overlap_h {
                for rx in 0..overlap_w {
                    if other.is_revealed(rx, ry)
                        && let Some(i) = self.index(rx, ry)
                    {
                        self.cells[i] |= FLAG_REVEALED;
                    }
                }
            }
        }
    }
}

/// Stable Rust identity for one native FoggedObjectClass allocation.
pub type FoggedObjectId = u64;

/// One shared FoggedObjectClass allocation and its ordered Cell links.
/// The diagnostic source ID never controls the snapshot lifetime.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FoggedObjectFootprintRecord {
    pub id: FoggedObjectId,
    /// VERA's per-house projection of native `CurrentPlayer` fog state.
    pub viewer: InternedId,
    pub source_entity_id: u64,
    /// Occupy-list order, with the anchor already applied and invalid cells
    /// omitted by the caller that owns map bounds.
    pub occupied_cells: Vec<(u16, u16)>,
    #[serde(default)]
    pub drawing: Option<FrozenBuilding>,
}

/// Last admitted generator identity/geometry, retained to distinguish a new
/// native6FB170 write from repeat Rust view materialization. Not a second map
/// authority: production always supplies the live entity's identity and facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub(crate) struct GapGeneratorSource {
    pub stable_id: u64,
    pub owner: InternedId,
    /// The circle's centre Cell ([`conceal_area_centre`]), as its WORDs.
    pub rx: u16,
    pub ry: u16,
    pub radius: i32,
}

/// What a fire check (GetFireError and its range and line-of-fire questions)
/// reads of the houses and their fog: the ally graph
/// (`Simulation::house_alliances`) and the sensor counts, borrowed live
/// ([`FogState::fire_view`]).
#[derive(Clone, Copy)]
pub struct FireFog<'a> {
    pub(crate) alliances: &'a HouseAlliances,
    sensors_by_house: &'a BTreeMap<InternedId, Vec<i16>>,
    width: u16,
    height: u16,
}

impl FireFog<'_> {
    /// Whether `house` holds a sensor count on cell (`rx`, `ry`)
    /// ([`FogState::has_sensor_for_house`]).
    pub(crate) fn has_sensor_for_house(&self, house: InternedId, rx: u16, ry: u16) -> bool {
        sensor_counted(
            self.sensors_by_house,
            self.width,
            self.height,
            house,
            rx,
            ry,
        )
    }
}

/// Whether `house`'s sensor count on cell (`rx`, `ry`) is positive.
fn sensor_counted(
    sensors_by_house: &BTreeMap<InternedId, Vec<i16>>,
    width: u16,
    height: u16,
    house: InternedId,
    rx: u16,
    ry: u16,
) -> bool {
    if rx >= width || ry >= height {
        return false;
    }
    let index = usize::from(ry) * usize::from(width) + usize::from(rx);
    sensors_by_house
        .get(&house)
        .and_then(|counters| counters.get(index))
        .is_some_and(|count| *count > 0)
}

/// Global fog/shroud state keyed by owner name.
///
/// Stores per-viewer knowledge grids. Direct alliance admission happens at
/// fresh source writers, never by merging derived viewer knowledge, so every
/// query reads the viewer's own plane.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FogState {
    width: u16,
    height: u16,
    by_owner: Planes,
    /// Pure geometry only; keyed by every argument and never saved/hashed.
    #[serde(skip)]
    border_geometry: BorderGeometry,
    #[serde(skip)]
    gap_geometry: GapGeometry,
    /// A derived per-viewer active contribution index. Its serialized
    /// `latched` bit indicates that this viewer's cell counts are still held;
    /// this logical client's native +250/+254/+260 authority is
    /// `sight_sources`.
    /// Private to the sight owner: its reveal and release events
    /// (`crate::sim::world::object_sight::update_object_sight_in_view`,
    /// `Simulation::release_object_sight_with_context`) are the only writers.
    sight_admissions: BTreeMap<(u64, InternedId), SightAdmission>,
    /// One native Techno+250/+254/+260 cache per logical PlayerPtr client.
    /// The exe runs one such object for each client; the source cache is keyed
    /// by source and viewer, while `sight_admissions` separately tracks the
    /// map contribution accepted by that viewer's RevealArea house gate.
    sight_sources: SightSourceTable,
    /// Admissions `TechnoClass::UpdateReveal @ 0x0070AF50` makes for an
    /// alternate house (`RevealToAll=`;
    /// `crate::sim::world::house_sight::reveal_sight_to_current_house`), keyed like
    /// `sight_admissions`. Kept apart so the source's own release never
    /// takes them, and a viewer that also shares the source's ordinary
    /// sight holds both contributions, as native does.
    /// Native keeps no record: each call reveals and each release
    /// (the Simulation source release) leaves the counters. VERA
    /// retains the first per viewer, which holds its source count until a
    /// release takes it.
    alternate_sight_admissions: BTreeMap<(u64, InternedId), SightAdmission>,
    /// Native local House+240: whole-map reveal guard, distinct from the
    /// checksum's map-clear byte+241 and SpySatActive+577A. TAction17 at
    ///6E0FE0 reads this guard without writing it; Map577D90 and gap writers
    ///own its transitions (tools/spatial_oracle/trigger_action_values).
    whole_map_revealed_owners: std::collections::BTreeSet<InternedId>,
    /// Per-viewer hostile admission receipts; preserved across save/load so a
    /// continuing generator does not become a fresh write after restoration.
    gap_sources: BTreeMap<InternedId, std::collections::BTreeSet<GapGeneratorSource>>,
    /// Synthetic input latches for tests that supply sources without Buildings.
    /// Production admission remains Building+269; these drive its event owner.
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    gap_source_inputs: BTreeMap<InternedId, std::collections::BTreeSet<GapGeneratorSource>>,
    /// Bumps each time presentation prepares a view (F10); the fog mask
    /// renderer and minimap dirty-gate on it. Runtime only: never saved or
    /// hashed, so it restarts at 0 after a load.
    #[serde(skip)]
    view_generation: u64,
    /// A native regrowth writer ran during this scenario. The radar now
    /// needs its retained pixel visibility instead of the current plane.
    #[serde(skip)]
    radar_regrowth: bool,
    /// Full RefreshRadar requests issued by map and gap visibility writers.
    #[serde(skip)]
    radar_refreshes: std::collections::BTreeSet<InternedId>,
    /// Native CellClass::FoggedObjects vectors, keyed by viewer and cell. IDs
    /// may be shared across every cell in one building footprint.
    #[serde(default)]
    fogged_object_cells: BTreeMap<(InternedId, u16, u16), Vec<FoggedObjectId>>,
    /// Owning allocation table for shared fogged-object IDs.
    #[serde(default)]
    fogged_objects: BTreeMap<FoggedObjectId, FoggedObjectFootprintRecord>,
    /// Building+6E7 / attached Anim+199, projected per viewer. Native freeze
    /// and reveal cleanup own these independently of the remembered picture.
    #[serde(default)]
    fogged_live_objects: std::collections::BTreeSet<(InternedId, u64)>,
    /// Allocation cursor for the Rust-stable counterpart of native pointers.
    #[serde(default)]
    next_fogged_object_id: FoggedObjectId,
    /// Native signed-word SensorsOfHouses counters, row-major per house.
    #[serde(default)]
    sensors_by_house: BTreeMap<InternedId, Vec<i16>>,
    /// The cell where each active unit's `SensorsSight=` circle sits, so VERA
    /// moves and removes a Jumpjet's where it is (`sim::sensor_lifecycle`):
    /// gamemd re-stamps a unit's circle only from PerCell, which a Jumpjet
    /// reaches at touchdown alone. The signed
    /// counters above stay the authority for what a house senses. Saved with
    /// a default so older saves load; not hashed. Drawing never reads it, so
    /// the presentation copy leaves it empty.
    #[serde(default)]
    unit_sensor_centers: BTreeMap<u64, (u16, u16)>,
    /// NPATCH (#2972): the sensor and disguise-detect circle each building's
    /// opening actually stamped, keyed by its stable id. Limbo removes
    /// exactly this owner/centre/radius pair instead of re-reading the live
    /// owner and `CloakRadiusInCells=`. Owned by `sim::sensor_lifecycle`.
    #[serde(default)]
    npatch_sensor_deposits: BTreeMap<u64, crate::sim::sensor_lifecycle::BuildingSensorDeposit>,
    /// Native `CellClass+0xAC[house]` signed-word disguise-detect counters,
    /// row-major per house. Only `BuildingClass::AddDetectDisguiseAt @
    /// 0x00455A80` / `RemoveDetectDisguiseAt @ 0x00455980` write them, and
    /// `FUN_004870F0` (`+0xAC[house] > 0`) is the only reader — consumed by
    /// `UnitClass::IsDisguisedTo @ 0x00746750` and
    /// `InfantryClass::IsDisguisedTo @ 0x005227F0`.
    #[serde(default)]
    disguise_detect_by_house: BTreeMap<InternedId, Vec<i16>>,
    /// Native CellClass::CloakedByHouses words, row-major by cell. House
    /// selection uses the original x86-masked bit index (`h & 31`).
    #[serde(default)]
    cloaked_by_houses: Vec<u32>,
    /// While journaling ([`Self::journal`]), what each map held before its
    /// first write. Never saved or hashed.
    #[serde(skip)]
    journal: Option<Box<map_journal::MapJournal>>,
    /// The cell buffer an area reveal walks (`Simulation::reveal_area`),
    /// kept so a cell arrival's walks allocate none. Taken out for a walk
    /// and put back empty after it ([`Self::take_reveal_cells`]); a nested
    /// walk inside a receiver finds it taken and uses its own. Never saved
    /// or hashed.
    #[serde(skip)]
    reveal_cells: Vec<(u16, u16)>,
    /// The viewer buffer a sight reveal admits its maps into
    /// (`crate::sim::world::object_sight::update_object_sight_in_view`), lent the same way
    /// ([`Self::take_admitted_viewers`]). Never saved or hashed.
    #[serde(skip)]
    admitted_viewers: Vec<InternedId>,
    /// A released sight footprint's cell buffer, kept for the next admission
    /// to fill ([`Self::take_footprint`]), so a cell arrival's release and
    /// re-admission allocate no footprint. Never saved or hashed.
    #[serde(skip)]
    spare_footprint: Vec<(u16, u16)>,
    /// VERA-only: whether `sight_source_viewers_seen` is a complete superset of
    /// every viewer currently present in `sight_sources`. Never saved or hashed.
    #[serde(skip)]
    sight_source_viewers_seeded: bool,
    /// VERA-only: distinct viewer ids inserted into `sight_sources` since seeding,
    /// allowing `release_viewers` to skip `sight_sources.range(source_keys(id))`
    /// when every seen viewer is already in `clients`. Never saved or hashed.
    #[serde(skip)]
    sight_source_viewers_seen: Vec<InternedId>,
    /// Derived runtime flag: whether every key currently in `sight_admissions`
    /// has its `has_admission` bit set in `sight_sources`, allowing non-admitted
    /// releases to skip searching `sight_admissions`. Never saved or hashed.
    #[serde(skip)]
    sight_admissions_tracked: bool,
}

impl FogState {
    /// The area-reveal cell buffer, empty, for one walk; hand it back with
    /// [`Self::restore_reveal_cells`].
    pub(crate) fn take_reveal_cells(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.reveal_cells)
    }

    /// Return the buffer [`Self::take_reveal_cells`] lent, emptied.
    pub(crate) fn restore_reveal_cells(&mut self, mut cells: Vec<(u16, u16)>) {
        cells.clear();
        self.reveal_cells = cells;
    }

    /// The sight-reveal viewer buffer, empty, for one reveal; hand it back
    /// with [`Self::restore_admitted_viewers`].
    pub(crate) fn take_admitted_viewers(&mut self) -> Vec<InternedId> {
        std::mem::take(&mut self.admitted_viewers)
    }

    /// Return the buffer [`Self::take_admitted_viewers`] lent, emptied.
    pub(crate) fn restore_admitted_viewers(&mut self, mut viewers: Vec<InternedId>) {
        viewers.clear();
        self.admitted_viewers = viewers;
    }

    /// The spare footprint buffer, empty, for one [`sight_admission`]; a
    /// nested admission finds it taken and starts its own.
    pub(crate) fn take_footprint(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.spare_footprint)
    }

    /// Keep a released admission's cell buffer for the next admission, when
    /// it holds more room than the one already kept.
    pub(crate) fn recycle_footprint(&mut self, mut cells: Vec<(u16, u16)>) {
        if cells.capacity() > self.spare_footprint.capacity() {
            cells.clear();
            self.spare_footprint = cells;
        }
    }

    /// What drawing reads of the fog, for the presentation copy of the world
    /// (`Simulation::presentation_copy`): `viewer`'s plane, fogged objects,
    /// sensors and disguise detection, the cloak words and the reveal guard.
    /// The other houses' planes and the sight sources stay with the live
    /// world. A copy for no viewer holds no plane. `reuse`, the previous
    /// copy, lends its plane's arrays when it was copied for `viewer`, and
    /// its cloak words and sensor and disguise counts always.
    pub(crate) fn presentation_copy(&mut self, viewer: Option<InternedId>, reuse: Self) -> Self {
        let mine = |house: &InternedId| Some(*house) == viewer;
        let Self {
            by_owner: old,
            sensors_by_house: mut old_sensors,
            disguise_detect_by_house: mut old_disguise,
            mut cloaked_by_houses,
            ..
        } = reuse;
        // The previous copy's whole-map arrays take the new values in place
        // (`clone_from`), so a copy per tick allocates none of them again.
        let reuse_counts = |old: &mut BTreeMap<InternedId, Vec<i16>>,
                            live: &BTreeMap<InternedId, Vec<i16>>|
         -> BTreeMap<InternedId, Vec<i16>> {
            live.iter()
                .filter(|(house, _)| mine(house))
                .map(|(house, counts)| {
                    let mut kept = old.remove(house).unwrap_or_default();
                    kept.clone_from(counts);
                    (*house, kept)
                })
                .collect()
        };
        let sensors_by_house = reuse_counts(&mut old_sensors, &self.sensors_by_house);
        let disguise_detect_by_house =
            reuse_counts(&mut old_disguise, &self.disguise_detect_by_house);
        cloaked_by_houses.clone_from(&self.cloaked_by_houses);
        let mut by_owner = Planes::default();
        if let Some(viewer) = viewer
            && self.by_owner.contains_key(&viewer)
        {
            if old.keys().eq([&viewer]) {
                by_owner = old;
                let mirror = by_owner
                    .get_mut(&viewer)
                    .expect("the previous copy's plane");
                self.by_owner.sync_presentation_into(&viewer, mirror);
            } else {
                let mut mirror = OwnerVisibility::default();
                self.by_owner.sync_presentation_into(&viewer, &mut mirror);
                by_owner.insert(viewer, mirror);
            }
        }
        Self {
            width: self.width,
            height: self.height,
            by_owner,
            whole_map_revealed_owners: self
                .whole_map_revealed_owners
                .iter()
                .copied()
                .filter(mine)
                .collect(),
            view_generation: self.view_generation,
            radar_regrowth: self.radar_regrowth,
            radar_refreshes: Default::default(),
            fogged_object_cells: self
                .fogged_object_cells
                .iter()
                .filter(|((house, _, _), _)| mine(house))
                .map(|(key, ids)| (*key, ids.clone()))
                .collect(),
            fogged_objects: self
                .fogged_objects
                .iter()
                .filter(|(_, record)| mine(&record.viewer))
                .map(|(id, record)| (*id, record.clone()))
                .collect(),
            fogged_live_objects: self
                .fogged_live_objects
                .iter()
                .copied()
                .filter(|(house, _)| mine(house))
                .collect(),
            next_fogged_object_id: self.next_fogged_object_id,
            sensors_by_house,
            disguise_detect_by_house,
            cloaked_by_houses,
            ..Self::default()
        }
    }

    /// An empty viewer domain with the allocated map dimensions. Reveal and
    /// gap admission always initialize their own private House+240 state.
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            ..Self::default()
        }
    }

    /// The viewer domain's width in cells; zero until the map is allocated.
    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    /// Each viewer's visibility plane.
    pub fn by_owner(&self) -> &Planes {
        &self.by_owner
    }

    /// During the object pass, leave the source writes to every plane but
    /// `kept`'s waiting until [`Self::settle_plane_writes`]; the presentation
    /// boundary reads the kept planes mid-pass.
    pub(crate) fn defer_plane_writes(&mut self, kept: Vec<InternedId>) {
        self.by_owner.defer(kept);
    }

    /// Apply every plane's waiting writes once the object pass ends.
    pub(crate) fn settle_plane_writes(&mut self) {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::VISION);
        self.by_owner.settle();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn by_owner_mut_for_test(&mut self) -> &mut Planes {
        &mut self.by_owner
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_width_for_test(&mut self, value: u16) {
        self.width = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_height_for_test(&mut self, value: u16) {
        self.height = value;
    }

    /// `viewer`'s plane, made empty on first use: a normal scenario
    /// constructs its viewer Houses before any Techno writes their fog.
    pub(crate) fn ensure_viewer(&mut self, viewer: InternedId) {
        let (width, height) = (self.width, self.height);
        self.by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(width, height));
    }

    /// Native CellClass::FoggedObjects vectors, keyed by viewer and cell.
    pub fn fogged_object_cells(&self) -> &BTreeMap<(InternedId, u16, u16), Vec<FoggedObjectId>> {
        &self.fogged_object_cells
    }

    /// The shared fogged-object allocations.
    pub fn fogged_objects(&self) -> &BTreeMap<FoggedObjectId, FoggedObjectFootprintRecord> {
        &self.fogged_objects
    }

    /// Native signed-word SensorsOfHouses counters, row-major per house.
    pub fn sensors_by_house(&self) -> &BTreeMap<InternedId, Vec<i16>> {
        &self.sensors_by_house
    }

    /// The cell this build last deposited a unit's `SensorsSight=` circle at.
    /// `None` means the deposit predates the bookkeeping (an older save) and
    /// the caller falls back to the native `Foot+55C` neighbour cell.
    pub(crate) fn unit_sensor_center(&self, id: u64) -> Option<(u16, u16)> {
        self.unit_sensor_centers.get(&id).copied()
    }

    pub(crate) fn set_unit_sensor_center(&mut self, id: u64, cell: (u16, u16)) {
        self.unit_sensor_centers.insert(id, cell);
    }

    pub(crate) fn clear_unit_sensor_center(&mut self, id: u64) {
        self.unit_sensor_centers.remove(&id);
    }

    /// NPATCH (#2972): the circle a building's opening stamped, if any.
    pub(crate) fn npatch_sensor_deposit(
        &self,
        id: u64,
    ) -> Option<crate::sim::sensor_lifecycle::BuildingSensorDeposit> {
        self.npatch_sensor_deposits.get(&id).copied()
    }

    pub(crate) fn set_npatch_sensor_deposit(
        &mut self,
        id: u64,
        deposit: crate::sim::sensor_lifecycle::BuildingSensorDeposit,
    ) {
        self.npatch_sensor_deposits.insert(id, deposit);
    }

    pub(crate) fn clear_npatch_sensor_deposit(&mut self, id: u64) {
        self.npatch_sensor_deposits.remove(&id);
    }

    /// Native `CellClass+0xAC[house]` disguise-detect counters.
    pub fn disguise_detect_by_house(&self) -> &BTreeMap<InternedId, Vec<i16>> {
        &self.disguise_detect_by_house
    }

    /// Native CellClass::CloakedByHouses words, row-major by cell.
    pub fn cloaked_by_houses(&self) -> &[u32] {
        &self.cloaked_by_houses
    }

    /// Per-viewer hostile gap admission receipts.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn gap_sources(
        &self,
    ) -> &BTreeMap<InternedId, std::collections::BTreeSet<GapGeneratorSource>> {
        &self.gap_sources
    }

    /// One digest per viewer's grids, in viewer order, as the world hash
    /// folds them ([`OwnerVisibility::cells_digest`]).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn plane_digests(&self) -> Vec<u64> {
        self.by_owner
            .values()
            .map(OwnerVisibility::cells_digest)
            .collect()
    }

    /// The fog's part of the world hash begins with the map size and each
    /// viewer with its grids' digest ([`OwnerVisibility::cells_digest`]);
    /// [`Self::hash_sight`] and [`Self::hash_memory`] digest the rest apart.
    pub(crate) fn hash_planes(&self, plane_digests: &[u64], hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.width.hash(hasher);
        self.height.hash(hasher);
        debug_assert_eq!(plane_digests.len(), self.by_owner.len());
        for (owner, digest) in self.by_owner.keys().zip(plane_digests) {
            owner.hash(hasher);
            digest.hash(hasher);
        }
    }

    /// The gap sources, the sight sources and admissions and the whole-map
    /// reveals, for the world hash.
    pub(crate) fn hash_sight(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.gap_sources.hash(hasher);
        self.hash_sight_admissions(hasher);
        self.hash_whole_map_reveal_state(hasher);
    }

    /// The fogged objects' footprints and each House's sensor,
    /// disguise-detect and cloak counters, for the world hash.
    pub(crate) fn hash_memory(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        b"fogged-object-footprints-v1".hash(hasher);
        self.next_fogged_object_id.hash(hasher);
        self.fogged_object_cells.hash(hasher);
        self.fogged_objects.hash(hasher);
        if !self.fogged_live_objects.is_empty() {
            b"fogged-live-objects-v1".hash(hasher);
            self.fogged_live_objects.hash(hasher);
        }
        self.sensors_by_house.hash(hasher);
        if !self.npatch_sensor_deposits.is_empty() {
            b"npatch-building-sensor-deposits-v1".hash(hasher);
            self.npatch_sensor_deposits.hash(hasher);
        }
        // Each House's disguise-detect counters per cell. Like the sensor
        // counters above they change play: they decide whether a disguise
        // holds against that House, so which targets it acquires and which
        // orders follow, not just what is drawn.
        self.disguise_detect_by_house.hash(hasher);
        self.cloaked_by_houses.hash(hasher);
    }

    /// Publish one viewer's derived contribution before Map5678E0 can call a
    /// receiver. The native client cache is stored separately with
    /// `retain_source_sight`; these counts are neither native Cell counters nor
    /// ground knowledge. The per-cell writer publishes them.
    pub(crate) fn retain_sight_admission(
        &mut self,
        id: u64,
        viewer: InternedId,
        mut admission: SightAdmission,
        alternate: bool,
    ) {
        // In this map `latched` means only that this viewer's derived source
        // counts are active. Its native +250 lives in `sight_sources`.
        self.note_sight(id, viewer);
        admission.latched = true;
        self.adjust_sight_sources(viewer, &admission, true);
        let old = if alternate {
            self.alternate_sight_admissions
                .insert((id, viewer), admission)
        } else {
            if !self.sight_admissions_tracked && self.sight_admissions.is_empty() {
                self.sight_admissions_tracked = true;
            }
            if !self.sight_sources.set_has_admission(id, viewer, true) {
                self.sight_admissions_tracked = false;
            }
            self.sight_admissions.insert((id, viewer), admission)
        };
        assert!(
            old.is_none_or(|old| !old.latched),
            "source already retained"
        );
    }

    /// One logical client's native +0x250/+0x254/+0x260 cache.
    #[inline]
    pub fn source_sight(&self, id: u64, viewer: InternedId) -> Option<SightSource> {
        self.sight_sources.get(id, viewer)
    }

    /// Whether this logical client's native UpdateReveal +0x250 is set. This
    /// is separate from [`Self::sight_is_latched`], which asks whether the
    /// viewer currently owns an accepted derived map contribution.
    #[inline]
    pub fn source_sight_is_latched(&self, id: u64, viewer: InternedId) -> bool {
        self.sight_sources
            .get(id, viewer)
            .is_some_and(|source| source.latched)
    }

    /// Publish one logical client's native cache before its RevealArea
    /// callback, including when that viewer's house gate rejects the map
    /// write, unless its +0x250 is already set
    /// ([`Self::source_sight_is_latched`]). Whether it published.
    pub(crate) fn retain_source_sight(
        &mut self,
        id: u64,
        viewer: InternedId,
        source_owner: InternedId,
        source: impl Into<SightSource>,
    ) -> bool {
        if !self.sight_source_viewers_seeded && self.sight_sources.is_empty() {
            self.sight_source_viewers_seeded = true;
            self.sight_source_viewers_seen.clear();
        }
        if self.journal.is_some() {
            if self.source_sight_is_latched(id, viewer) {
                return false;
            }
            self.note_sight(id, viewer);
        }
        let mut source = source.into();
        source.owner = source_owner;
        let (published, inserted) = self.sight_sources.retain_if_unlatched(id, viewer, source);
        if inserted
            && self.sight_source_viewers_seeded
            && !self.sight_source_viewers_seen.contains(&viewer)
        {
            self.sight_source_viewers_seen.push(viewer);
        }
        published
    }

    /// Whether a cell-arrival sight refresh for an unadmitted source `id`
    /// owned by `owner` can safely fold release + re-admission into a direct
    /// source-cache update without touching `sight_admissions` or walking cells.
    #[inline]
    pub(crate) fn can_fast_refresh_unadmitted(&self, id: u64, owner: InternedId) -> bool {
        (self.sight_admissions.is_empty() || self.sight_admissions_tracked)
            && self.sight_sources.can_fast_refresh_unadmitted(id, owner)
    }

    /// Direct source-cache update for a moving source admitted by no active
    /// client map: equivalent to clearing each client's latch and re-retaining
    /// `geometry` for `source_owner`.
    #[inline]
    pub(crate) fn fast_refresh_unadmitted_source_sight(
        &mut self,
        id: u64,
        clients: &[InternedId],
        source_owner: InternedId,
        geometry: SightGeometry,
    ) {
        if !self.sight_source_viewers_seeded && self.sight_sources.is_empty() {
            self.sight_source_viewers_seeded = true;
            self.sight_source_viewers_seen.clear();
        }
        let mut source = SightSource::from(geometry);
        source.owner = source_owner;
        for &viewer in clients {
            if self.sight_sources.upsert_source(id, viewer, source)
                && self.sight_source_viewers_seeded
                && !self.sight_source_viewers_seen.contains(&viewer)
            {
                self.sight_source_viewers_seen.push(viewer);
            }
        }
    }

    /// Native ReReveal clears this logical client's +0x250 before its final
    /// RevealArea walk and retains cached +0x254/+0x260. A cleared cache stays
    /// available through `source_sight` for later client-specific callbacks.
    pub(crate) fn clear_source_sight_latch(
        &mut self,
        id: u64,
        viewer: InternedId,
    ) -> Option<SightSource> {
        self.note_sight(id, viewer);
        self.sight_sources.clear_latch(id, viewer)
    }

    /// Remove one viewer's active contribution and its derived counts. The
    /// that client's source latch is cleared separately by
    /// `clear_source_sight_latch` before release callbacks; its +254/+260
    /// remain cached.
    pub(crate) fn take_sight_admission(
        &mut self,
        id: u64,
        viewer: InternedId,
        alternate: bool,
    ) -> Option<SightAdmission> {
        self.note_sight(id, viewer);
        let map = if alternate {
            &mut self.alternate_sight_admissions
        } else {
            &mut self.sight_admissions
        };
        let admission = if alternate {
            map.remove(&(id, viewer))?
        } else {
            let retained = map.get_mut(&(id, viewer)).filter(|source| source.latched)?;
            retained.latched = false;
            //Only254/260 survive; the derived active-footprint index moves
            //out with the released admission.
            SightAdmission {
                latched: retained.latched,
                owner: retained.owner,
                origin: retained.origin,
                radius: retained.radius,
                cells: std::mem::take(&mut retained.cells),
            }
        };
        self.adjust_sight_sources(viewer, &admission, false);
        Some(admission)
    }

    /// Drop a viewer's active contribution index when its RevealArea release
    /// is rejected by the native house gate. The map's retained ShroudKnowledge
    /// counters deliberately remain, matching the rejected native cell writes.
    pub(crate) fn abandon_sight_admission(
        &mut self,
        id: u64,
        viewer: InternedId,
    ) -> Option<SightAdmission> {
        if self.journal.is_none()
            && (self.sight_admissions.is_empty()
                || (self.sight_admissions_tracked && !self.sight_sources.has_admission(id, viewer)))
        {
            debug_assert!(
                !self.sight_admissions.contains_key(&(id, viewer)),
                "tracked sight admission missing has_admission bit for ({id}, {viewer:?})"
            );
            return None;
        }
        self.note_sight(id, viewer);
        let removed = self.sight_admissions.remove(&(id, viewer));
        if removed.is_some() {
            self.sight_sources.set_has_admission(id, viewer, false);
        }
        removed
    }

    fn adjust_sight_sources(&mut self, viewer: InternedId, admission: &SightAdmission, add: bool) {
        let local = viewer == admission.owner;
        self.by_owner.write(
            viewer,
            (self.width, self.height),
            PlaneWrite::Sources { local, add },
            &admission.cells,
            None,
        );
    }

    /// Whether every viewer currently holding any entry in `sight_sources` is
    /// guaranteed to be in `clients`, letting `release_viewers` skip the
    /// `BTreeMap::range` scan on `sight_sources`.
    #[inline]
    pub(crate) fn all_source_sight_viewers_in(&self, clients: &[InternedId]) -> bool {
        self.sight_sources.is_empty()
            || (self.sight_source_viewers_seeded
                && self
                    .sight_source_viewers_seen
                    .iter()
                    .all(|viewer| clients.contains(viewer)))
    }

    /// The logical clients holding a source cache for `id`, ascending.
    pub(crate) fn source_sight_viewers(&self, id: u64) -> impl Iterator<Item = InternedId> + '_ {
        self.sight_sources.viewers(id)
    }

    /// Existing maps holding an alternate `RevealToAll=` contribution for
    /// `id`; lifecycle events use these keys to retire only recorded planes.
    pub(crate) fn alternate_sight_viewers(&self, id: u64) -> Vec<InternedId> {
        self.alternate_sight_admissions
            .range(source_keys(id))
            .map(|(&(_, viewer), _)| viewer)
            .collect()
    }

    /// Whether one viewer currently has an active derived cell contribution.
    /// This intentionally does not answer this client's native +250 latch.
    pub fn sight_is_latched(&self, id: u64, viewer: InternedId) -> bool {
        self.sight_admissions
            .get(&(id, viewer))
            .is_some_and(|source| source.latched)
    }

    /// Destructor cleanup of cached250/254/260 and per-viewer derived indexes.
    /// Native UnInit/Limbo must have released their live contributions first.
    pub fn forget_sight_source(&mut self, id: u64) {
        self.note_shared_write();
        let had_admission = self.sight_sources.remove_source(id);
        if !self.sight_admissions.is_empty() && (!self.sight_admissions_tracked || had_admission) {
            while let Some((&key, _)) = self.sight_admissions.range(source_keys(id)).next() {
                self.sight_admissions.remove(&key);
            }
        } else {
            debug_assert!(
                self.sight_admissions.range(source_keys(id)).next().is_none(),
                "tracked sight admission left behind on forget_sight_source({id})"
            );
        }
        if !self.alternate_sight_admissions.is_empty() {
            while let Some((&key, _)) = self
                .alternate_sight_admissions
                .range(source_keys(id))
                .next()
            {
                self.alternate_sight_admissions.remove(&key);
            }
        }
    }

    /// Rebuild the derived current-sight projection without emitting another
    /// native reveal or changing Cell cache bytes.
    /// An associated function over the planes, so that the caller can walk
    /// the admissions, a separate field, while it marks.
    fn mark_sight_admission(
        by_owner: &mut Planes,
        (width, height): (u16, u16),
        viewer: InternedId,
        admission: &SightAdmission,
    ) {
        let vis = by_owner.get_or_insert_with(viewer, || OwnerVisibility::new(width, height));
        for &(x, y) in &admission.cells {
            let Some(index) = vis.index(x, y) else {
                continue;
            };
            vis.mark_sight(x, y);
            vis.publish_knowledge(index);
        }
    }

    /// Mark every latched footprint on the maps whose frame clear visited
    /// every cell (`untracked`, [`Self::begin_sight_frame`]) as current
    /// sight, where its last reveal left it. Bookkeeping only: which sources
    /// hold a footprint is decided at their reveal and release events.
    pub(crate) fn mark_untracked_sight(
        &mut self,
        untracked: &std::collections::BTreeSet<InternedId>,
    ) {
        if untracked.is_empty() {
            return;
        }
        let size = (self.width, self.height);
        for (&(_, viewer), admission) in self
            .sight_admissions
            .iter()
            .filter(|&(&(_, viewer), source)| source.latched && untracked.contains(&viewer))
        {
            Self::mark_sight_admission(&mut self.by_owner, size, viewer, admission);
        }
    }

    /// `viewer`'s accepted map contribution for source `id`. Native
    /// +0x250/+0x254/+0x260 metadata is kept by [`Self::source_sight`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn sight_admission(&self, id: u64, viewer: InternedId) -> Option<&SightAdmission> {
        self.sight_admissions.get(&(id, viewer))
    }

    /// Whether `viewer` holds source `id`'s alternate (`RevealToAll=`)
    /// admission.
    pub(crate) fn holds_alternate_sight(&self, id: u64, viewer: InternedId) -> bool {
        self.alternate_sight_admissions.contains_key(&(id, viewer))
    }

    /// Fold the source caches into the simulation state hash. The alternate
    /// ones are folded only when present, so hashes without a `RevealToAll=`
    /// opening keep their composition.
    pub(crate) fn hash_sight_admissions(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.sight_sources.is_empty() {
            b"client-sight-sources-v1".hash(hasher);
            self.sight_sources.hash(hasher);
        }
        self.sight_admissions.hash(hasher);
        if !self.alternate_sight_admissions.is_empty() {
            b"alternate-sight-admissions-v1".hash(hasher);
            self.alternate_sight_admissions.hash(hasher);
        }
    }

    /// Every source cache, for fixtures that inspect them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn sight_admissions_for_test(&self) -> &BTreeMap<(u64, InternedId), SightAdmission> {
        &self.sight_admissions
    }

    /// Every alternate (`RevealToAll=`) admission, for fixtures that inspect
    /// them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn alternate_sight_admissions_for_test(
        &self,
    ) -> &BTreeMap<(u64, InternedId), SightAdmission> {
        &self.alternate_sight_admissions
    }

    /// Every alternate (`RevealToAll=`) admission, for fixtures that edit
    /// them.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn alternate_sight_admissions_mut_for_test(
        &mut self,
    ) -> &mut BTreeMap<(u64, InternedId), SightAdmission> {
        &mut self.alternate_sight_admissions
    }

    /// Mark each tracked map's cleared cells ([`TrackedCells::cleared`]) that
    /// a retained footprint covers, after the frame pass's sources, as the
    /// pass's marks of every retained footprint would on an untracked map.
    /// A cell's source counts count its retained footprints, alternate ones
    /// too (the alternate source registry), which the pass does not mark.
    pub(crate) fn mark_cleared_cells(&mut self) {
        for (&viewer, vis) in self.by_owner.iter_mut() {
            if vis.tracked.cleared.is_empty() {
                continue;
            }
            let mut alternate: Vec<usize> = self
                .alternate_sight_admissions
                .iter()
                .filter(|&(&(_, alternate_viewer), _)| alternate_viewer == viewer)
                .flat_map(|(_, admission)| &admission.cells)
                .filter_map(|&(x, y)| vis.index(x, y))
                .collect();
            alternate.sort_unstable();
            let mut cleared = std::mem::take(&mut vis.tracked.cleared);
            for &index in &cleared {
                let index = index as usize;
                let knowledge = vis.shroud_knowledge[index];
                let sources =
                    u64::from(knowledge.local_sources()) + u64::from(knowledge.allied_sources());
                let alternates = alternate.partition_point(|&cell| cell <= index)
                    - alternate.partition_point(|&cell| cell < index);
                if sources > alternates as u64 {
                    let width = usize::from(vis.width);
                    vis.mark_sight((index % width) as u16, (index / width) as u16);
                    vis.publish_knowledge(index);
                }
            }
            cleared.clear();
            vis.tracked.cleared = cleared;
        }
    }

    /// Alternate ReReveal drops the preferred client's ordinary source index
    /// without a native leave on that plane. Its native counters remain held.
    pub(crate) fn clear_sight_latch(
        &mut self,
        stable_id: u64,
        preferred_viewer: InternedId,
    ) -> Option<SightAdmission> {
        let footprint = self
            .source_sight(stable_id, preferred_viewer)
            .map(|source| SightAdmission {
                latched: source.latched,
                owner: source.owner,
                origin: source.origin,
                radius: source.radius,
                cells: Vec::new(),
            })
            .or_else(|| {
                self.sight_admissions
                    .get(&(stable_id, preferred_viewer))
                    .cloned()
            });
        self.clear_source_sight_latch(stable_id, preferred_viewer);
        if self.sight_is_latched(stable_id, preferred_viewer) {
            if let Some(admission) = self.take_sight_admission(stable_id, preferred_viewer, false) {
                let viewer = preferred_viewer;
                if let Some(vis) = self.by_owner.get_mut(&viewer) {
                    for &(x, y) in &admission.cells {
                        if let Some(index) = vis.index(x, y) {
                            vis.publish_knowledge(index);
                        }
                    }
                }
            }
        }
        footprint
    }

    /// Building457AA0 / FoggedObject4D0EF0: one remembered picture shared by
    /// its foundation cells. No Scenario unique ID or RNG draw is consumed.
    pub(crate) fn insert_frozen_building(
        &mut self,
        viewer: InternedId,
        source_entity_id: u64,
        occupied_cells: Vec<(u16, u16)>,
        drawing: FrozenBuilding,
    ) -> FoggedObjectId {
        self.insert_fogged_object(viewer, source_entity_id, occupied_cells, Some(drawing))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_fogged_object_footprint(
        &mut self,
        viewer: InternedId,
        source_entity_id: u64,
        occupied_cells: Vec<(u16, u16)>,
    ) -> FoggedObjectId {
        self.insert_fogged_object(viewer, source_entity_id, occupied_cells, None)
    }

    fn insert_fogged_object(
        &mut self,
        viewer: InternedId,
        source_entity_id: u64,
        occupied_cells: Vec<(u16, u16)>,
        drawing: Option<FrozenBuilding>,
    ) -> FoggedObjectId {
        self.note_shared_write();
        let id = self.next_fogged_object_id.max(1);
        self.next_fogged_object_id = id.wrapping_add(1);
        let record = FoggedObjectFootprintRecord {
            id,
            viewer,
            source_entity_id,
            occupied_cells,
            drawing,
        };
        for &(rx, ry) in &record.occupied_cells {
            self.fogged_object_cells
                .entry((viewer, rx, ry))
                .or_default()
                .push(id);
        }
        self.fogged_objects.insert(id, record);
        id
    }

    /// Native live fog flag, independent of a snapshot's source identity.
    pub fn is_object_fogged(&self, viewer: InternedId, id: u64) -> bool {
        self.fogged_live_objects.contains(&(viewer, id))
    }

    pub(crate) fn set_object_fogged(&mut self, viewer: InternedId, id: u64, fogged: bool) {
        self.note_shared_write();
        if fogged {
            self.fogged_live_objects.insert((viewer, id));
        } else {
            self.fogged_live_objects.remove(&(viewer, id));
        }
    }

    /// Set the live fog flag the way a freeze or reveal would, for client
    /// fixtures that cannot reach the FogOfWar cell walk.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_object_fogged_for_test(&mut self, viewer: InternedId, id: u64, fogged: bool) {
        self.set_object_fogged(viewer, id, fogged);
    }

    pub(crate) fn forget_fogged_live_object(&mut self, id: u64) {
        if self.fogged_live_objects.is_empty() {
            return;
        }
        self.note_shared_write();
        self.fogged_live_objects
            .retain(|(_, candidate)| *candidate != id);
    }

    /// Drop every picture `viewer`'s fog froze, and the cell stamps that go
    /// with them. `MapClass::Reveal` (0x00577D90) leaves that whole map
    /// visible, so no object under it may stay frozen in fog, and no cell may
    /// keep claiming that a fogged picture stands on it. Another viewer's map
    /// keeps its own records.
    ///
    /// The store writes cells as scalars and dispatches no occupied-object
    /// callbacks, so `CellClass::CleanFog` (0x00486BF0) never runs on this
    /// path; it is the only native code that clears either half, the live flag
    /// through the FoggedObject destructor and Cell140 bit400000 at 0x486C25.
    ///
    /// VERA-only: clearing the stamp keeps `IsAllFogged` (0x00457A10) false for
    /// the thawed buildings. `translucent_fog_conceals` reads it to build the
    /// tactical draw plan, and `FogCell` reads it to admit a later freeze, so a
    /// stamp left behind would hide the live picture the reveal just restored
    /// and stop the returning fog from ever freezing the building again.
    pub(crate) fn thaw_all_fogged_objects(&mut self, viewer: InternedId) {
        self.note_shared_write();
        self.fogged_live_objects
            .retain(|(owner, _)| *owner != viewer);
        self.fogged_object_cells
            .retain(|(owner, _, _), _| *owner != viewer);
        self.fogged_objects
            .retain(|_, record| record.viewer != viewer);
        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            vis.clear_objects_fogged();
        }
    }

    /// The other half of [`Self::thaw_all_fogged_objects`], after a reset
    /// store: every cell `viewer`'s map no longer knows carries the object
    /// stamp again, so the fog that returns over a building freezes it once
    /// its whole foundation is covered. VERA-only, as the thaw is.
    pub(crate) fn stamp_unmapped_objects_fogged(&mut self, viewer: InternedId) {
        self.note_shared_write();
        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            vis.stamp_unmapped_objects_fogged();
        }
    }

    /// Building4519A8..B2 copies its fog flag to a replacement slot Anim.
    pub(crate) fn inherit_object_fog(&mut self, parent: u64, child: u64) {
        let viewers: Vec<_> = self
            .fogged_live_objects
            .iter()
            .filter_map(|&(viewer, id)| (id == parent).then_some(viewer))
            .collect();
        for viewer in viewers {
            self.set_object_fogged(viewer, child, true);
        }
    }

    /// Clear one cell's vector in native reverse order. Each shared record is
    /// first unlinked by exact ID from all footprint cells, then returned to
    /// the caller in destruction/invalidation order. Other empty vectors stay
    /// allocated.
    ///
    /// Original CellClass::ClearFoggedObjects486C50, reached from
    /// CleanFog486BF0; shared references unlink before the allocation dies.
    pub fn clear_fogged_objects_at(
        &mut self,
        viewer: InternedId,
        rx: u16,
        ry: u16,
    ) -> Vec<FoggedObjectFootprintRecord> {
        self.note_shared_write();
        let Some(mut ids) = self.fogged_object_cells.remove(&(viewer, rx, ry)) else {
            return Vec::new();
        };
        let mut removed = Vec::with_capacity(ids.len());
        while let Some(id) = ids.pop() {
            let Some(record) = self.fogged_objects.remove(&id) else {
                continue;
            };
            for &(record_rx, record_ry) in &record.occupied_cells {
                if (record_rx, record_ry) == (rx, ry) {
                    continue;
                }
                if let Some(cell_ids) = self
                    .fogged_object_cells
                    .get_mut(&(viewer, record_rx, record_ry))
                {
                    cell_ids.retain(|candidate| *candidate != id);
                }
            }
            removed.push(record);
        }
        removed
    }

    /// Recreate CellClass sensor storage for current map bounds. Production
    /// deposits are owned by `sim::sensor_lifecycle`; this remains the explicit
    /// map-storage recreation edge.
    pub fn reset_sensor_counts(&mut self) {
        self.note_shared_write();
        self.sensors_by_house.clear();
        self.unit_sensor_centers.clear();
        self.npatch_sensor_deposits.clear();
        self.disguise_detect_by_house.clear();
    }

    /// Recreate the serialized CellClass cloak-owner words for current map
    /// bounds without inventing a cloak-generator mask producer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reset_cloaked_by_houses(&mut self) {
        self.cloaked_by_houses.clear();
        self.cloaked_by_houses
            .resize(usize::from(self.width) * usize::from(self.height), 0);
    }

    /// Native `FUN_00487110 (unlabelled; name not a symbol)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cloaked_by_house(&mut self, house_index: u8, rx: u16, ry: u16) -> bool {
        let Some(word) = self.cloak_word_mut(rx, ry) else {
            return false;
        };
        let bit = 1_u32 << (u32::from(house_index) & 31);
        let changed = *word & bit == 0;
        *word |= bit;
        changed
    }

    /// Native `FUN_00487130 (unlabelled; name not a symbol)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_cloaked_by_house(&mut self, house_index: u8, rx: u16, ry: u16) -> bool {
        let Some(word) = self.cloak_word_mut(rx, ry) else {
            return false;
        };
        let bit = 1_u32 << (u32::from(house_index) & 31);
        let changed = *word & bit != 0;
        *word &= !bit;
        changed
    }

    /// Tests bit `house` of `CellClass+0x78` — the word
    /// `CellClass::IsVisibleToHouse @ 0x004870B0` reads, whose body is exactly
    /// `return (this->dwVisibleToHouses & 1 << (house & 0x1F)) != 0;`.
    ///
    /// **The Ghidra label is drift and the field is NOT shroud visibility.**
    /// `get_xrefs_to 0x00487110 / 0x00487130` (the only OR/AND-NOT writers of
    /// `+0x78`) returns exactly two callsites, both inside
    /// `BuildingClass::UpdateGapGenerator_Tick @ 0x004551B9 / 0x004553B3`, and
    /// that write branch is gated on `BuildingType+0x16C7`
    /// (`BuildingTypeClass::ReadINI @ 0x00460C06`, key string `0x0081A998` =
    /// `CloakGenerator`). This is YRpp's `CloakedByHouses` — the cloak-field
    /// footprint of a `CloakGenerator=yes` building. **No stock YR building
    /// sets `CloakGenerator=`** (`grep -c '^CloakGenerator' ini/rulesmd.ini`
    /// is zero), so gamemd itself never sets the bit in an ordinary skirmish.
    ///
    /// VERA therefore keeps this plane write-dead ON PURPOSE — that is parity,
    /// not a gap. Its three consumers (`TechnoClass::ShouldUncloak @
    /// 0x006FBDA2`, `CanAutoCloak @ 0x006FBE90`, and the vt+0x420 cloak-field
    /// entry hook at `0x006F4F46`) all read a constantly-false bit in stock,
    /// and VERA's counterparts must read this and not cell visibility.
    /// `cloaked_by_houses` is folded into the world hash, so wiring a producer
    /// (a mod with a cloak generator) would shift every golden.
    pub fn is_cloaked_by_house(&self, house_index: u8, rx: u16, ry: u16) -> bool {
        let Some(word) = self.cloak_word(rx, ry) else {
            return false;
        };
        let bit = 1_u32 << (u32::from(house_index) & 31);
        word & bit != 0
    }

    fn cloak_word(&self, rx: u16, ry: u16) -> Option<u32> {
        if rx >= self.width || ry >= self.height {
            return None;
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        self.cloaked_by_houses.get(index).copied()
    }

    #[cfg(any(test, feature = "test-support"))]
    fn cloak_word_mut(&mut self, rx: u16, ry: u16) -> Option<&mut u32> {
        if rx >= self.width || ry >= self.height {
            return None;
        }
        let cell_count = usize::from(self.width) * usize::from(self.height);
        if self.cloaked_by_houses.len() != cell_count {
            self.reset_cloaked_by_houses();
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        self.cloaked_by_houses.get_mut(index)
    }

    /// Native `FootClass::AddSensorsAt @ 0x004DE7B0`: outer-Y/inner-X strict
    /// circle and signed-word increment. Returned cells are the exact ordered
    /// boundary where native forces resident objects through virtual `+0x420`.
    /// RESIDUAL (GSI-12.06) — the deposit walk is right; everything around it is
    /// missing, and the radius pass 1 named is the wrong key.
    /// - The radius is `SensorsSight=` (`TechnoTypeClass+0x5F0`), not `Sensors=`.
    ///   `Sensors=` is a separate rule: an adjacent enemy carrying it forces a
    ///   cloaked object to surface.
    /// - The callers are FootClass-only: `Unlimbo @ 0x004D7318`, `Limbo @
    ///   0x004DB376`, `PerCellProcess` removing the old cell at `0x004D8611` and
    ///   adding the new one at `0x004D8621`, and `ChangeOwner @ 0x004DBEFB` /
    ///   `0x004DBF81`. Buildings deposit through their own
    ///   `BuildingClass::AddSensorArrayAt @ 0x00455820`. VERA's production
    ///   lifecycle now routes these writers through `sim::sensor_lifecycle`.
    /// - The detection rule is: a cloaked object is visible to house H when H
    ///   has a sensor count at the object's OWN cell, or when H and the owner
    ///   are mutually allied. `DetectDisguise=` is a separate predicate and is
    ///   not parsed.
    /// - Trigger: any `SensorsSight=` unit near a submerged submarine.
    /// - Player effect: live radar registration consumes this plane; tactical
    ///   cloak rendering still has separately owned presentation work.
    /// - Frequency: continuous around stock submarines and detector units.
    /// - Downstream risk: sensor-driven resident-object `+0x420` reevaluation
    ///   and cloak-generator ownership remain separate mechanisms.
    #[cfg(any(test, feature = "test-support"))]
    pub fn sensors_add_at(
        &mut self,
        house: InternedId,
        center: (u16, u16),
        radius: u16,
    ) -> Vec<(u16, u16)> {
        let touched: Vec<_> = self.sensor_circle_cells(center, radius).collect();
        for &(rx, ry) in &touched {
            self.increment_sensor_at(house, rx, ry);
        }
        touched
    }

    /// Paired `FootClass::RemoveSensorsAt` @ `0x004DE940` decrement walk.
    #[cfg(any(test, feature = "test-support"))]
    pub fn sensors_remove_at(
        &mut self,
        house: InternedId,
        center: (u16, u16),
        radius: u16,
    ) -> Vec<(u16, u16)> {
        let touched: Vec<_> = self.sensor_circle_cells(center, radius).collect();
        for &(rx, ry) in &touched {
            let _ = self.decrement_sensor_at_if_positive(house, rx, ry);
        }
        touched
    }

    /// Exact outer-Y / inner-X strict-circle cell order shared by the four
    /// active sensor writers. Mutation stays separate so Simulation can issue
    /// each native resident callback immediately after that cell's counter.
    /// The cells take no borrow of the fog, so the caller may change each
    /// cell's counters as it reaches it.
    pub fn sensor_circle_cells(
        &self,
        center: (u16, u16),
        radius: u16,
    ) -> impl Iterator<Item = (u16, u16)> + use<> {
        let radius = i32::from(radius);
        let (width, height) = (i32::from(self.width), i32::from(self.height));
        (-radius..radius)
            .flat_map(move |dy| (-radius..radius).map(move |dx| (dx, dy)))
            .filter(move |&(dx, dy)| dx * dx + dy * dy < radius * radius)
            .map(move |(dx, dy)| (i32::from(center.0) + dx, i32::from(center.1) + dy))
            .filter(move |&(x, y)| (0..width).contains(&x) && (0..height).contains(&y))
            .map(|(x, y)| (x as u16, y as u16))
    }

    fn sensor_counter_mut(&mut self, house: InternedId, rx: u16, ry: u16) -> &mut i16 {
        let cell_count = usize::from(self.width) * usize::from(self.height);
        let counters = self
            .sensors_by_house
            .entry(house)
            .or_insert_with(|| vec![0; cell_count]);
        if counters.len() != cell_count {
            counters.clear();
            counters.resize(cell_count, 0);
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        &mut counters[index]
    }

    pub fn increment_sensor_at(&mut self, house: InternedId, rx: u16, ry: u16) {
        let counter = self.sensor_counter_mut(house, rx, ry);
        *counter = counter.wrapping_add(1);
    }

    /// Unit `RemoveSensorsAt @ 0x004DE940` queries `count > 0` before both the
    /// decrement and resident callbacks. Returns whether native entered them.
    pub(crate) fn decrement_sensor_at_if_positive(
        &mut self,
        house: InternedId,
        rx: u16,
        ry: u16,
    ) -> bool {
        let counter = self.sensor_counter_mut(house, rx, ry);
        if *counter <= 0 {
            return false;
        }
        *counter = counter.wrapping_sub(1);
        true
    }

    /// BuildingClass::RemoveSensorArrayAt @ 0x004556D0 decrements the signed
    /// word unconditionally. Its asymmetric remove radius therefore creates
    /// active negative fringe counts.
    pub(crate) fn decrement_sensor_at_unconditional(
        &mut self,
        house: InternedId,
        rx: u16,
        ry: u16,
    ) {
        let counter = self.sensor_counter_mut(house, rx, ry);
        *counter = counter.wrapping_sub(1);
    }

    pub fn has_sensor_for_house(&self, house: InternedId, rx: u16, ry: u16) -> bool {
        sensor_counted(
            &self.sensors_by_house,
            self.width,
            self.height,
            house,
            rx,
            ry,
        )
    }

    /// `TechnoClass::IsSensorVisibleToPlayer @ 0x0070D420` (vt+0x328) for
    /// `house`: its sensors cover the cell of the object's GetCoords (vt+0x48),
    /// which is a building's foundation centre. A coordinate off the map reads
    /// the dummy cell, which no sensor counts.
    pub fn senses_object_for_house(
        &self,
        house: InternedId,
        entity: &crate::sim::game_entity::GameEntity,
    ) -> bool {
        let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
        let cell = |v| u16::try_from(crate::util::lepton::lepton_to_cell(v));
        match (cell(x), cell(y)) {
            (Ok(rx), Ok(ry)) => self.has_sensor_for_house(house, rx, ry),
            _ => false,
        }
    }

    /// What a fire check reads of this fog and the houses' ally graph.
    pub(crate) fn fire_view<'a>(&'a self, alliances: &'a HouseAlliances) -> FireFog<'a> {
        FireFog {
            alliances,
            sensors_by_house: &self.sensors_by_house,
            width: self.width,
            height: self.height,
        }
    }

    fn disguise_detect_counter_mut(&mut self, house: InternedId, rx: u16, ry: u16) -> &mut i16 {
        let cell_count = usize::from(self.width) * usize::from(self.height);
        let counters = self
            .disguise_detect_by_house
            .entry(house)
            .or_insert_with(|| vec![0; cell_count]);
        if counters.len() != cell_count {
            counters.clear();
            counters.resize(cell_count, 0);
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        &mut counters[index]
    }

    /// `BuildingClass::AddDetectDisguiseAt @ 0x00455A80` — the same strict
    /// outer-Y/inner-X circle the sensor deposit walks, incrementing
    /// `CellClass+0xAC[house]` (`CellClass::IncrementDisguiseDetectCount`).
    /// The caller owns the Is_Operational gate (native vt+0x350).
    pub fn disguise_detect_add_at(&mut self, house: InternedId, center: (u16, u16), radius: u16) {
        for (rx, ry) in self.sensor_circle_cells(center, radius) {
            let counter = self.disguise_detect_counter_mut(house, rx, ry);
            *counter = counter.wrapping_add(1);
        }
    }

    /// `BuildingClass::RemoveDetectDisguiseAt @ 0x00455980`. Unlike the sensor
    /// array's remove, this one reads the SAME `DetectDisguiseRange=` field
    /// (`0x00455991` loads `+0x5F4`) that the add used, so the walk is
    /// symmetric and leaves no fringe residue.
    pub fn disguise_detect_remove_at(
        &mut self,
        house: InternedId,
        center: (u16, u16),
        radius: u16,
    ) {
        for (rx, ry) in self.sensor_circle_cells(center, radius) {
            let counter = self.disguise_detect_counter_mut(house, rx, ry);
            *counter = counter.wrapping_sub(1);
        }
    }

    /// `FUN_004870F0` — `CellClass+0xAC[house] > 0`. The observer-side half of
    /// `IsDisguisedTo`: a house covering the cell sees through the disguise.
    pub fn detects_disguise_for_house(&self, house: InternedId, rx: u16, ry: u16) -> bool {
        if rx >= self.width || ry >= self.height {
            return false;
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        self.disguise_detect_by_house
            .get(&house)
            .and_then(|counters| counters.get(index))
            .is_some_and(|count| *count > 0)
    }

    /// Native `CellClass::DrawObjectsCloaked`: no observer-mode bypass.
    #[cfg(any(test, feature = "test-support"))]
    pub fn draw_objects_cloaked(
        &self,
        current_player: Option<InternedId>,
        object_owner: InternedId,
        object_owner_index: u8,
        rx: u16,
        ry: u16,
    ) -> bool {
        let Some(current_player) = current_player else {
            return false;
        };
        if !self.is_cloaked_by_house(object_owner_index, rx, ry) {
            return false;
        }
        current_player == object_owner || !self.has_sensor_for_house(current_player, rx, ry)
    }

    /// Presentation prepared a view (F10): bump the runtime generation the
    /// fog mask renderer and minimap dirty-gate on. Queries read the viewer
    /// plane directly, so there is nothing to copy.
    pub fn bump_view_generation(&mut self) {
        self.view_generation = self.view_generation.wrapping_add(1);
    }

    /// The runtime view generation render dirty-gates on (F10). Restarts at 0
    /// on every load.
    pub fn view_generation(&self) -> u64 {
        self.view_generation
    }

    pub fn radar_regrowth(&self) -> bool {
        self.radar_regrowth
    }

    pub(crate) fn refresh_radar(&mut self, viewer: InternedId) {
        self.radar_refreshes.insert(viewer);
    }

    pub(crate) fn has_radar_refreshes(&self) -> bool {
        !self.radar_refreshes.is_empty()
    }

    pub(crate) fn take_radar_refreshes(&mut self) -> std::collections::BTreeSet<InternedId> {
        std::mem::take(&mut self.radar_refreshes)
    }

    /// Store a recorded native `Cell+0x12C` ground byte for `owner`: its
    /// `0x08`/`0x10` in [`GROUND_VISIBLE`]/[`GROUND_OPEN`], and its `0x08` as
    /// the mapped knowledge that [`cell_ground_mapped`] reads.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ground_bits_for_test(&mut self, owner: InternedId, rx: u16, ry: u16, bits: u8) {
        let (width, height) = (self.width, self.height);
        let vis = self
            .by_owner
            .get_or_insert_with(owner, || OwnerVisibility::new(width, height));
        let index = vis.index(rx, ry).expect("ground byte cell in bounds");
        vis.set_ground_bits(index, bits & (GROUND_VISIBLE | GROUND_OPEN));
        vis.shroud_knowledge[index].set_open_for_test(bits & GROUND_VISIBLE != 0);
        // Cleared ground bits are restored by the sight that covers them.
        vis.tracked.complete = false;
        vis.publish_knowledge(index);
    }

    /// The ground-visible bit (`Cell+0x12C & 0x08`) as [`GROUND_VISIBLE`]
    /// holds it, for checking what the cell writers stored.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_ground_unshrouded(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner.get(&owner).is_some_and(|view| {
            view.index(rx, ry)
                .and_then(|i| view.ground_flags.get(i))
                .is_some_and(|&flags| flags & GROUND_VISIBLE != 0)
        })
    }

    /// Aircraft FindFireLocation419986 and the PixelFX sparkles (`0x006D7A4F`)
    /// read Cell+12C bit16 directly. This is independent of bit8.
    pub fn is_ground_open(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner.get(&owner).is_some_and(|view| {
            view.index(rx, ry)
                .and_then(|i| view.ground_flags.get(i))
                .is_some_and(|&flags| flags & GROUND_OPEN != 0)
        })
    }

    /// Either `Cell+0x12C` ground bit (`& 0x18`), as `VocClass::CalcVolumeAndPan`
    /// tests it for a `Type=SHROUD` sound (`0x00750B94`).
    pub fn has_ground_bits(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner.get(&owner).is_some_and(|view| {
            view.index(rx, ry)
                .and_then(|i| view.ground_flags.get(i))
                .is_some_and(|&flags| flags & (GROUND_VISIBLE | GROUND_OPEN) != 0)
        })
    }

    /// Returns true if the owner (or a friendly ally) currently sees the cell.
    pub fn is_cell_visible(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner
            .get(&owner)
            .is_some_and(|s| s.is_visible(rx, ry))
    }

    /// Returns true if the owner (or a friendly ally) has revealed the cell.
    pub fn is_cell_revealed(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner
            .get(&owner)
            .is_some_and(|s| s.is_revealed(rx, ry))
    }

    /// Returns true if the cell is covered by an enemy gap generator for this owner.
    pub fn is_cell_gap_covered(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner
            .get(&owner)
            .is_some_and(|s| s.is_gap_covered(rx, ry))
    }

    /// Whether the viewer sees objects at this map cell. Sight and hostile
    /// gaps are written to the flat shroud lattice. Look up the cell at its
    /// floor height, as MapClass::IsShrouded (0x00586360) does. Under fog of
    /// war the translucent draw and its consumers also require current sight.
    pub fn shows_objects_to(
        &self,
        viewer: InternedId,
        rx: u16,
        ry: u16,
        current_sight_only: bool,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> bool {
        let Some(view) = self.by_owner.get(&viewer) else {
            return false;
        };
        let required = if current_sight_only {
            FLAG_VISIBLE
        } else {
            FLAG_REVEALED
        };
        let shown = |x, y| {
            view.index(x, y)
                .is_some_and(|i| view.cells[i] & (required | FLAG_GAP_COVERED) == required)
        };
        let Some(terrain) = terrain else {
            return shown(rx, ry);
        };
        let (first, next) = cell_shroud_lattice(terrain, (rx, ry));
        let sees = |cell| match cell {
            crate::map::cell_index::NativeCellIdentity::Real(index) => {
                let cell = &terrain.cells()[index];
                shown(cell.rx, cell.ry)
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => {
                !current_sight_only && self.is_dummy_ground_unshrouded(viewer)
            }
        };
        sees(first) || next.is_some_and(sees)
    }

    /// Returns true if the cell is covered by a friendly gap generator for this owner.
    pub fn is_cell_gap_fog(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner
            .get(&owner)
            .is_some_and(|s| s.is_gap_fog(rx, ry))
    }

    /// Shroud `owner`'s whole buffer again for fog-only fixtures, re-admitting
    /// only its own admitted sight: no live callbacks, gap pass or map-clear
    /// byte. The game resets a map through `Simulation::reset_shroud_for_owner`
    /// (`MapClass::Reset_Shroud @ 0x00577AB0`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn reset_explored_for_owner(&mut self, owner: InternedId) {
        let cells = self.rectangular_cells();
        self.transition_whole_map_for_owner(owner, cells, true, false);
    }

    /// Fog-only test adapter for Logic55B29A's signed modulo120. Production
    /// uses Simulation's shared578100 traversal so occupied callbacks and
    /// the actual allocated cursor execute between individual cell writes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn flush_pending_gap_conceal(&mut self, native_frame: i32) {
        if native_frame % 120 != 0 {
            return;
        }
        let viewers: Vec<_> = self.by_owner.keys().copied().collect();
        let cells = self.rectangular_cells();
        for viewer in viewers {
            for &cell in &cells {
                self.sweep_pending_map_cell(viewer, cell, None);
            }
            for &cell in &cells {
                self.refresh_map_cell_ground_frame(viewer, cell, None);
            }
        }
    }

    /// Explore `owner`'s whole buffer for fog-only fixtures, without granting
    /// current sight. The game reveals a map through
    /// `Simulation::reveal_map_for_owner` (`MapClass::Reveal @ 0x00577D90`) or
    /// `Simulation::reveal_entire_map` (`MapClass::RevealEntireMap @
    /// 0x00577F30`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn reveal_all_for_owner(&mut self, owner: InternedId) {
        let cells = self.rectangular_cells();
        self.transition_whole_map_for_owner(owner, cells, false, false);
    }

    /// [`Self::reveal_all_for_owner`] over the given cells only. Repeated
    /// materialization is suppressed by the native House240 counterpart.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reveal_cells_for_owner<I>(&mut self, owner: InternedId, cells: I)
    where
        I: IntoIterator<Item = (u16, u16)>,
    {
        self.transition_whole_map_for_owner(owner, cells.into_iter().collect(), false, false);
    }

    pub(crate) fn rectangular_cells(&self) -> Vec<(u16, u16)> {
        (0..self.height)
            .flat_map(|y| (0..self.width).map(move |x| (x, y)))
            .collect()
    }

    /// 4-bit neighbor mask for shroud edge rendering.
    ///
    /// Returns a mask where each bit indicates that the corresponding iso
    /// edge-sharing neighbor is ALSO shrouded (never revealed). A set bit means
    /// the neighbor is in the same state (shrouded), so no edge fade is needed
    /// on that side.
    ///
    /// Bit layout matches the diamond's 4 edges (same as LAT adjacency):
    /// Bit 0 = NE (rx, ry-1), Bit 1 = SE (rx+1, ry), Bit 2 = SW (rx, ry+1),
    /// Bit 3 = NW (rx-1, ry).
    ///
    /// Out-of-bounds neighbors are treated as shrouded (bit set).
    #[cfg(any(test, feature = "test-support"))]
    pub fn shroud_edge_mask(&self, owner: InternedId, rx: u16, ry: u16) -> u8 {
        let mut mask: u8 = 0;
        if ry == 0 || !self.is_cell_revealed(owner, rx, ry - 1) {
            mask |= 0x01;
        }
        if !self.is_cell_revealed(owner, rx + 1, ry) {
            mask |= 0x02;
        }
        if !self.is_cell_revealed(owner, rx, ry + 1) {
            mask |= 0x04;
        }
        if rx == 0 || !self.is_cell_revealed(owner, rx - 1, ry) {
            mask |= 0x08;
        }
        mask
    }

    /// 8-bit neighbor mask for SHROUD.SHP edge rendering.
    ///
    /// Each bit is SET when that neighbor IS shrouded (unexplored).
    /// The 8-bit value indexes directly into the 256-byte frame lookup table
    /// to select which SHROUD.SHP frame to render.
    ///
    /// Only meaningful for cells that ARE revealed — call on explored cells only.
    ///
    /// Bit layout (cell-relative dx,dy):
    /// ```text
    ///   NW(-1,-1)=bit6   N(0,-1)=bit7   NE(+1,-1)=bit0
    ///   W(-1, 0)=bit5       *            E(+1, 0)=bit1
    ///   SW(-1,+1)=bit4   S(0,+1)=bit3   SE(+1,+1)=bit2
    /// ```
    ///
    /// Out-of-bounds neighbors are treated as shrouded (bit set).
    pub fn shroud_edge_mask_8bit(&self, owner: InternedId, rx: u16, ry: u16) -> u8 {
        let mut mask: u8 = 0;
        // bit 0 = NE (+1, -1)
        if ry == 0 || !self.is_cell_revealed(owner, rx + 1, ry - 1) {
            mask |= 0x01;
        }
        // bit 1 = E (+1, 0)
        if !self.is_cell_revealed(owner, rx + 1, ry) {
            mask |= 0x02;
        }
        // bit 2 = SE (+1, +1)
        if !self.is_cell_revealed(owner, rx + 1, ry + 1) {
            mask |= 0x04;
        }
        // bit 3 = S (0, +1)
        if !self.is_cell_revealed(owner, rx, ry + 1) {
            mask |= 0x08;
        }
        // bit 4 = SW (-1, +1)
        if rx == 0 || !self.is_cell_revealed(owner, rx - 1, ry + 1) {
            mask |= 0x10;
        }
        // bit 5 = W (-1, 0)
        if rx == 0 || !self.is_cell_revealed(owner, rx - 1, ry) {
            mask |= 0x20;
        }
        // bit 6 = NW (-1, -1)
        if rx == 0 || ry == 0 || !self.is_cell_revealed(owner, rx - 1, ry - 1) {
            mask |= 0x40;
        }
        // bit 7 = N (0, -1)
        if ry == 0 || !self.is_cell_revealed(owner, rx, ry - 1) {
            mask |= 0x80;
        }
        mask
    }

    /// Test helper: mark a cell visible for the given owner.
    /// Auto-expands the grid dimensions if needed so tests don't need to
    /// pre-set width/height.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_visible_for_owner(&mut self, owner: InternedId, rx: u16, ry: u16) {
        let needed_w: u16 = rx.saturating_add(1);
        let needed_h: u16 = ry.saturating_add(1);
        if self.width < needed_w {
            self.width = needed_w;
        }
        if self.height < needed_h {
            self.height = needed_h;
        }
        let w = self.width;
        let h = self.height;
        let state = self
            .by_owner
            .get_or_insert_with(owner, || OwnerVisibility::new(w, h));
        if state.width() < w || state.height() < h {
            *state = state.resized_preserving_state(w, h);
        }
        state.mark_visible(rx, ry);
    }
}

/// The settings a reveal reads, from the rules, the map and the game
/// ([`VisionConfig::new`]; production builds it in
/// `Simulation::sight_reveal_config`).
#[derive(Debug, Clone, PartialEq)]
pub struct VisionConfig {
    ares: bool,
    only_outline: bool,
    /// When true, Techno reveal/update readers require the canonical stored
    /// TechnoClass+0x3D5 membership byte. Headless fixtures without live
    /// MapClass authority leave this false.
    require_playfield_membership: bool,
    /// `[General] VeteranSight=` (`RulesClass+0x680`), the multiplier a
    /// `SIGHT`-ability holder applies to its elevation-scaled sight. Stock
    /// `0.0` disables it (see `veterancy::veteran_sight_cells`).
    veteran_sight: f64,
    /// Leptons of elevation per +1 sight cell (from [General] LeptonsPerSightIncrease=).
    /// 256 leptons = 1 z-level. 0 disables the elevation bonus.
    leptons_per_sight_increase: i32,
    /// Height-based LOS obstruction (from [General] RevealByHeight=).
    /// When true, terrain 4+ levels above the viewer at the midpoint blocks sight.
    /// Default true (the standard RA2/YR setting).
    reveal_by_height: bool,
    /// The map `Size=` diamond (`MapClass+0xF4/+0xF8`) that bounds a reveal's
    /// lifted centre and each of its cells ([`extend_reveal_cells`]). A
    /// headless fixture without a map has none; the fog grid bounds it alone.
    map_size: Option<(i32, i32)>,
    /// `[AudioVisual] AllyReveal=`: an allied house's reveals map this
    /// house's cells too ([`direct_reveal_viewers`]).
    ally_reveal: bool,
    /// The houses whose type is `MultiplayPassive=` (HouseType `+0x1A6`):
    /// no reveal of theirs passes its gates ([`holds_sight`]).
    passive_owners: PassiveOwners,
}

/// The `MultiplayPassive=` houses, in house order. A config is read for every
/// cell arrival, so the first [`Self::INLINE`] are held inline; only a map
/// or mod with more passive houses than that puts the rest on the heap.
#[derive(Debug, Clone, Default, PartialEq)]
struct PassiveOwners {
    inline: [Option<InternedId>; Self::INLINE],
    more: Vec<InternedId>,
}

impl PassiveOwners {
    /// VERA's own bound: room for the retail Neutral and Special houses and
    /// a few a map adds.
    const INLINE: usize = 8;

    fn contains(&self, owner: InternedId) -> bool {
        self.inline.contains(&Some(owner)) || self.more.contains(&owner)
    }
}

impl FromIterator<InternedId> for PassiveOwners {
    fn from_iter<I: IntoIterator<Item = InternedId>>(owners: I) -> Self {
        let mut held = Self::default();
        let mut owners = owners.into_iter();
        for (slot, owner) in held.inline.iter_mut().zip(&mut owners) {
            *slot = Some(owner);
        }
        held.more.extend(owners);
        held
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Default for VisionConfig {
    fn default() -> Self {
        Self {
            ares: false,
            only_outline: false,
            require_playfield_membership: false,
            veteran_sight: 0.0,
            leptons_per_sight_increase: 0,
            reveal_by_height: true,
            map_size: None,
            ally_reveal: true,
            passive_owners: PassiveOwners::default(),
        }
    }
}

impl VisionConfig {
    /// The rules' sight keys, the map's `Size=` diamond, whether a Techno
    /// needs the stored playfield byte, and the `MultiplayPassive=` houses.
    pub(crate) fn new(
        rules: &crate::rules::ruleset::RuleSet,
        map_size: Option<(i32, i32)>,
        require_playfield_membership: bool,
        passive_owners: impl IntoIterator<Item = InternedId>,
    ) -> Self {
        Self {
            ares: rules.ares(),
            only_outline: false,
            require_playfield_membership,
            veteran_sight: rules.general.veteran_sight,
            leptons_per_sight_increase: rules.general.leptons_per_sight_increase,
            reveal_by_height: rules.general.reveal_by_height,
            map_size,
            ally_reveal: rules.general.ally_reveal,
            passive_owners: passive_owners.into_iter().collect(),
        }
    }

    /// Whether `owner`'s house type is `MultiplayPassive=`, which stops
    /// both reveal functions (`0x0070AF66..0x0070AF77`,
    /// `0x0070B1DF..0x0070B1F0`).
    pub(crate) fn passive_owner(&self, owner: InternedId) -> bool {
        self.passive_owners.contains(owner)
    }

    /// Whether `entity`'s reveal under this configuration applies the
    /// `SIGHT` ability ([`entity_has_sight_ability`]). The ability changes
    /// the radius only through a nonzero `VeteranSight=`
    /// (`veteran_sight_cells`, `0x0070B082..0x0070B0A4`), so under retail's
    /// `0.0` its rules lookup is skipped.
    pub(crate) fn sight_ability(
        &self,
        entity: &crate::sim::game_entity::GameEntity,
        interner: &StringInterner,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        self.veteran_sight != 0.0 && entity_has_sight_ability(entity, interner, rules)
    }

    /// `[General] RevealByHeight=`: whether a sight reveal tests its cells'
    /// line of sight, so whether the caller needs the height grid.
    pub(crate) fn reveal_by_height(&self) -> bool {
        self.reveal_by_height
    }

    pub(crate) fn require_playfield_membership(&self) -> bool {
        self.require_playfield_membership
    }

    pub(crate) fn walk_radius(&self, radius: i32) -> u16 {
        sight_radius(radius, self.ares)
    }

    pub(crate) fn with_outline(mut self, incremental: bool) -> Self {
        self.only_outline = self.ares && incremental && !self.reveal_by_height;
        self
    }

    /// The direct reveal updates shroud at the original radius in Ares.
    /// The separate moving-object refresh still adds three cells.
    pub(crate) fn area_border_radius(&self, radius: i32) -> i32 {
        if self.ares {
            radius
        } else {
            radius.wrapping_add(3)
        }
    }

    /// The admitted local XYZ of the MapClass area route; `None` for a
    /// rejected zero/Size call, which differs from an admitted empty LOS walk.
    pub(crate) fn area_origin(
        &self,
        cell: (u16, u16),
        radius: u16,
        z: i32,
    ) -> Option<(u16, u16, i32)> {
        // The Ares shroud walk translates the original location only once.
        if self.ares {
            return Some((cell.0, cell.1, z));
        }
        reveal_area_origin((cell.0, cell.1, z), radius, self.map_size)
            .map(|(x, y)| (x as u16, y as u16, z))
    }

    /// The area route's ordered geometry ([`extend_reveal_cells`]), appended
    /// to `cells`. The world owns synchronous receivers and current-player
    /// admission.
    pub(crate) fn extend_area_cells(
        &self,
        cells: &mut Vec<(u16, u16)>,
        cell: (u16, u16),
        radius: u16,
        z: i32,
        line_of_sight: Option<CellLevels<'_>>,
        dimensions: (u16, u16),
    ) {
        extend_reveal_cells(
            cells,
            cell.0,
            cell.1,
            radius,
            z,
            self.reveal_by_height,
            line_of_sight,
            dimensions,
            self.map_size,
            self.ares,
            self.only_outline,
        );
    }
}

/// The `SIGHT`-ability half of `TechnoClass::UpdateReveal @ 0x0070AF50`'s
/// veteran gate (`0x0070B01E..0x0070B07A`), resolved off the type's ability
/// arrays through the shared `HasWeaponAbility` predicate.
fn entity_has_sight_ability(
    entity: &crate::sim::game_entity::GameEntity,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| {
            crate::sim::combat::veterancy::has_weapon_ability(
                entity.veterancy.rank_kind(),
                object,
                crate::rules::object_type::Ability::Sight,
            )
        })
}

/// What [`FogState::begin_sight_frame`] did to the planes.
#[derive(Debug, Default)]
pub(crate) struct SightFrame {
    /// The viewers whose clear visited every cell: the frame pass marks every
    /// footprint on their maps again ([`FogState::mark_untracked_sight`]).
    pub(crate) untracked: std::collections::BTreeSet<InternedId>,
    /// VERA-only: this frame sized the fog of a simulation built without a
    /// map descriptor ([`FogState::begin_sight_frame`]), dropping every plane
    /// and cache. Only fixtures reach it, so only their builds read it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) sized: bool,
}

impl FogState {
    /// Begin the projection frame without manufacturing a source event.
    /// Source reveal/release and synchronous receivers belong to Simulation.
    pub(crate) fn begin_sight_frame(
        &mut self,
        entities: &EntityStore,
        path_grid: Option<&PathGrid>,
    ) -> SightFrame {
        // Construction-seeded session bounds are authoritative; the lazy
        // derivation stays only as the fallback for fixture sims built without a
        // descriptor (zero-dim fog).
        let (width, height) = if self.width > 0 && self.height > 0 {
            (self.width, self.height)
        } else {
            resolve_bounds(entities, path_grid)
        };
        if width == 0 || height == 0 {
            *self = FogState::default();
            return SightFrame::default();
        }

        // First tick or dimension change: recreate all grids (cold path). A grid
        // whose clear visited every cell re-marks every footprint this frame.
        let mut frame = SightFrame::default();
        if self.width != width || self.height != height {
            self.note_shared_write();
            #[cfg(any(test, feature = "test-support"))]
            {
                frame.sized = true;
                self.gap_source_inputs.clear();
            }
            self.by_owner.clear();
            self.gap_sources.clear();
            self.sight_admissions.clear();
            self.sight_sources.clear();
            self.sight_source_viewers_seeded = true;
            self.sight_source_viewers_seen.clear();
            self.sight_admissions_tracked = true;
            self.alternate_sight_admissions.clear();
            self.whole_map_revealed_owners.clear();
            self.fogged_object_cells.clear();
            self.fogged_objects.clear();
            self.fogged_live_objects.clear();
            self.next_fogged_object_id = 0;
            self.reset_sensor_counts();
            self.width = width;
            self.height = height;
        } else {
            if !self.sight_source_viewers_seeded {
                self.sight_source_viewers_seen.clear();
                self.sight_sources.for_each_viewer(|viewer| {
                    if !self.sight_source_viewers_seen.contains(&viewer) {
                        self.sight_source_viewers_seen.push(viewer);
                    }
                });
                self.sight_source_viewers_seeded = true;
            }
            if !self.sight_admissions_tracked {
                let mut all_present = true;
                for &(id, viewer) in self.sight_admissions.keys() {
                    if !self.sight_sources.set_has_admission(id, viewer, true) {
                        all_present = false;
                    }
                }
                self.sight_admissions_tracked = all_present;
            }
            // Hot path: clear visible flags, preserve revealed.
            for (&viewer, vis) in self.by_owner.iter_mut() {
                if !vis.clear_frame_sight() {
                    frame.untracked.insert(viewer);
                }
            }
        }

        frame
    }
}

/// Caller/projection eligibility: alive, out of limbo and not carried,
/// plus the native entry gates shared by UpdateReveal70AF50/ReReveal70B1D0: under live map authority the stored playfield
/// byte `+0x3D5`, and an owner that is not `MultiplayPassive=`
/// (`0x0070AF66..0x0070AF77`, `0x0070B1DF..0x0070B1F0`). Lifetime filters
/// belong to callers; they are not extra gates inside either native function.
///
/// Native releases sight only at Limbo (`TechnoClass::Limbo`, `0x006F6B06`,
/// `0x006F6B16`), so an infantry corpse keeps its sight until its death
/// sequence UnInits it. The dying mark is VERA's SHP death sequence of a
/// non-Infantry object, which native lacks: its start releases the sight
/// that native's UnInit would.
pub(crate) fn holds_sight(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    config: &VisionConfig,
) -> bool {
    !status.is_dying()
        && !status.in_limbo()
        && (!config.require_playfield_membership || status.in_playfield())
        && !entity.passenger_role().is_inside_transport()
        && !config.passive_owner(entity.owner())
}

/// The footprint `TechnoClass::UpdateReveal @ 0x0070AF50` reveals for
/// `entity`, recorded as a reveal by `revealer`; `None` without a fog plane.
pub(crate) fn entity_sight_admission(
    fog: &FogState,
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    revealer: InternedId,
    config: &VisionConfig,
    height_grid: Option<CellLevels<'_>>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    sight_ability: bool,
    radius_override: Option<i32>,
) -> Option<SightAdmission> {
    if entity.seldom.sight.is_zero() && radius_override.is_none() {
        return None;
    }
    let geometry = entity_sight_geometry(
        entity,
        on_bridge,
        revealer,
        config,
        terrain,
        sight_ability,
        radius_override,
    );
    // A `RevealToAll=` building's reveal, once as it opens: its own buffer.
    sight_admission(fog, geometry, config, height_grid, terrain, Vec::new())
}

/// The sight admission of a source with `geometry`: its footprint under
/// `config` and `height_grid` ([`extend_reveal_cells`]), written into
/// `cells` (emptied first); none on an unallocated map.
pub(crate) fn sight_admission(
    fog: &FogState,
    geometry: SightGeometry,
    config: &VisionConfig,
    height_grid: Option<CellLevels<'_>>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    mut cells: Vec<(u16, u16)>,
) -> Option<SightAdmission> {
    let width = fog.width;
    let height = fog.height;
    if width == 0 || height == 0 {
        return None;
    }
    let (rx, ry, height_leptons) = geometry.origin;
    cells.clear();
    config.extend_area_cells(
        &mut cells,
        (rx, ry),
        config.walk_radius(geometry.radius),
        height_leptons,
        height_grid,
        (width, height),
    );
    // This vector indexes derived real-cell sight counts, not native receiver
    // calls. Map5678E0 still visits every geometry target (including the shared
    // Dummy) through reveal_map_cell. Missing native slots must not fabricate
    // source counts in unrelated rectangular storage; aliases use the actual
    // Cell's coordinates. An isolated lookup preserves the live Dummy here.
    if let Some(terrain) = terrain {
        let query = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
        cells.retain_mut(|cell| {
            let identity = query.lookup((cell.0 as i16, cell.1 as i16));
            match identity {
                crate::map::cell_index::NativeCellIdentity::Real(_) => {
                    let (x, y) = query.coord(identity);
                    *cell = (x as u16, y as u16);
                    true
                }
                crate::map::cell_index::NativeCellIdentity::Dummy => false,
            }
        });
    }
    Some(SightAdmission {
        latched: true,
        owner: geometry.owner,
        origin: geometry.origin,
        radius: geometry.radius,
        cells,
    })
}

/// A sight admission's revealer, origin and radius.
#[derive(Clone, Copy)]
pub(crate) struct SightGeometry {
    pub(crate) owner: InternedId,
    pub(crate) origin: (u16, u16, i32),
    pub(crate) radius: i32,
}

impl From<SightGeometry> for SightSource {
    /// The client cache an admission with this geometry publishes
    /// (`+0x250/+0x254/+0x260`); the footprint is no part of it.
    fn from(geometry: SightGeometry) -> Self {
        Self {
            latched: true,
            owner: geometry.owner,
            origin: geometry.origin,
            radius: geometry.radius,
        }
    }
}

/// [`entity_sight_admission`] without its footprint.
pub(crate) fn entity_sight_geometry(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    revealer: InternedId,
    config: &VisionConfig,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    sight_ability: bool,
    radius_override: Option<i32>,
) -> SightGeometry {
    // `0x0070AF9D..0x0070AFB8` copies the object's Location (`+0x9C..+0xA4`):
    // its world Z, a Hover's lift, a slope, a deck and a flight altitude
    // included ([`ground_pose::object_world_z_leptons`]).
    let height_leptons: i32 = ground_pose::object_world_z_leptons(entity, on_bridge, terrain);

    // Elevation raises sight MULTIPLICATIVELY, off the object's world Z in
    // leptons, not additively off its terrain level:
    //   sight = trunc(Sight * (1 + 0.10 * trunc(Z_leptons / LeptonsPerSightIncrease)))
    let base_range: i32 = entity.seldom.sight.range();
    let elev_steps: i32 = if config.leptons_per_sight_increase > 0 {
        height_leptons / config.leptons_per_sight_increase
    } else {
        0
    };
    //Widen the existing deterministic hundredths scaling before truncation;
    //raw Type Sight no longer silently truncates to WORD/clamps10. An i128
    //intermediate covers every i32 Sight/Z product before division, including
    //LeptonsPerSightIncrease=1; narrowing consumes the existing EAX model.
    //RESIDUAL: x87 threshold rounding outside the consumed sight controls is
    //not certified by this rational form; no x87 emulation is introduced.
    let with_elevation = if elev_steps == 0 {
        base_range
    } else {
        let scale =
            100_i128 + i128::from(ELEVATION_SIGHT_PERCENT_PER_STEP) * i128::from(elev_steps);
        ((i128::from(base_range) * scale) / 100) as i32
    };
    // `TechnoClass::UpdateReveal @ 0x0070AF50`: the elevation-scaled integer
    // is then `ftol(sight * Rules.VeteranSight)` for a `SIGHT` holder, gated
    // on the double not being exactly 0.0 (`0x0070B082..0x0070B0A4`).
    let with_veterancy: i32 = crate::sim::combat::veterancy::veteran_sight_cells(
        with_elevation,
        sight_ability,
        config.veteran_sight,
    );
    //70B0D8 stores the raw effective260. Map5678E0 clamps only its walk,
    //and border567DA0 independently clamps cached260+3 to3..11.
    let effective = radius_override.unwrap_or(with_veterancy);
    SightGeometry {
        owner: revealer,
        origin: (entity.position.rx(), entity.position.ry(), height_leptons),
        radius: effective,
    }
}

/// Every admission key of one source, by its stable id.
fn source_keys(stable_id: u64) -> std::ops::RangeInclusive<(u64, InternedId)> {
    (stable_id, InternedId::default())..=(stable_id, InternedId::from_index(u32::MAX))
}

/// VERA-only: fog bounds for fixture sims built without a map descriptor; the
/// path grid, else the farthest unlimboed entity cell, is the source of truth.
fn resolve_bounds(entities: &EntityStore, path_grid: Option<&PathGrid>) -> (u16, u16) {
    if let Some(grid) = path_grid {
        return (grid.width(), grid.height());
    }

    let mut max_x = 0u16;
    let mut max_y = 0u16;
    let mut found = false;
    for (entity, status) in entities.values_with_status() {
        if status.in_limbo() {
            continue;
        }
        found = true;
        max_x = max_x.max(entity.position.rx());
        max_y = max_y.max(entity.position.ry());
    }
    if found {
        (max_x.saturating_add(1), max_y.saturating_add(1))
    } else {
        (0, 0)
    }
}

/// The local XY after Map5673A0/5678E0's first height translation.
/// Border567DA0 applies this same numeric owner to its own supplied XYZ;
/// the uncached5673A0 tail supplies its already-translated local XYZ.
fn height_shifted_cell_origin(origin: (u16, u16, i32)) -> (i32, i32) {
    let shift = iso_height_shift_cells(origin.2);
    (i32::from(origin.0) - shift, i32::from(origin.1) - shift)
}

/// Map5673A0 validates the lifted Size center5674AC..E4 and zero radius
///5674F0 before its walk. Return admission separately from LOS membership:
/// an admitted walk with every receiver blocked still calls border5678CA.
fn reveal_area_origin(
    origin: (u16, u16, i32),
    radius: u16,
    map_size: Option<(i32, i32)>,
) -> Option<(i32, i32)> {
    if radius == 0 {
        return None;
    }
    let center = height_shifted_cell_origin(origin);
    if map_size.is_some_and(|(width, height)| {
        !crate::map::playfield::size_diamond_contains(
            width,
            height,
            (center.0 as i16, center.1 as i16),
        )
    }) {
        return None;
    }
    Some(center)
}

/// Where a reveal reads the level of each cell it tests its line of sight
/// against (`Cell+0x11B`, read at `0x00567CB5`).
#[derive(Clone, Copy)]
pub(crate) enum CellLevels<'a> {
    /// A plane in cell order (`y * width + x`) at the fog grid's width: the
    /// published path grid's ([`PathGrid::ground_height_grid`]).
    Plane(&'a [u8]),
    /// The terrain's own cells, read one at a time, before the scenario
    /// publishes that plane. An unallocated cell reads `0`, as the plane holds
    /// it.
    Terrain(&'a crate::map::resolved_terrain::ResolvedTerrainGrid),
}

impl CellLevels<'_> {
    /// The raw level byte of cell (`x`, `y`) on a grid `width` cells wide.
    fn level(self, x: u16, y: u16, width: u16) -> u8 {
        match self {
            Self::Plane(plane) => plane[usize::from(y) * usize::from(width) + usize::from(x)],
            Self::Terrain(terrain) => terrain.cell(x, y).map_or(0, |cell| cell.level),
        }
    }
}

/// The cells `MapClass::RevealArea @ 0x005678E0` hands its leaf, in its
/// order; `RevealShroud @ 0x005673A0` walks the same cells.
///
/// The walk takes the engine's reveal spiral, `REVEAL_SPIRAL[0 ..
/// RING_SIZES[range]]` (the offset table `0xABD490` and the count table
/// `0x007ED3D0`), with no special case at any radius: 0 reveals nothing and
/// more than 10 is 10 (`0x00567A3E..0x00567A59`). Every entry, ring 10
/// included, passes through the same height line-of-sight gate.
///
/// ## Elevation Z-shift
/// The spiral is centered on the viewer's *screen* cell, not its raw foot cell.
/// A raised object's sprite renders toward isometric north, so the engine shifts
/// the reveal center by the same whole number of cells to keep the revealed
/// footprint under the sprite. Without this an elevated unit over-reveals toward
/// isometric south, and an aircraft lifts shroud under its shadow instead of
/// under itself. The shift is applied unconditionally (independent of
/// `reveal_by_height`).
///
/// The height-LOS obstruction check is *not* affected by the shift: in the
/// engine the shift cancels out of the obstruction-cell math, leaving it
/// relative to the raw foot cell. We reproduce that by adding `z_shift` back when
/// computing the obstruction cell below.
///
/// `viewer_height_leptons` is the viewer's world Z — terrain elevation plus any
/// flight altitude — because that is the single quantity the engine feeds to
/// both the shift and the LOS viewer level.
///
/// ## Map bounds
/// With a map `Size=` diamond (`MapClass+0xF4/+0xF8`), a lifted centre off
/// it reveals nothing (`0x005679FC..0x00567A38`) and each cell off it is
/// skipped (`0x00567B66..0x00567BA0`); `grid` (the fog grid's width and
/// height) bounds what VERA stores. The walk's `|dx| > range` and truncated
/// distance tests (`0x00567BA6..0x00567C0A`) never reject a spiral cell.
///
/// RESIDUALS, dormant:
/// - In GameMode 3 or 4 with a session object (`0x00A8B23C`) whose vt+4
///   answers false, three fixed cells are skipped (`0x005679C8..0x005679F7`,
///   `0x00567D17..0x00567D5E`); VERA has no session object.
/// - With `RevealByHeight=` off, a caller's outline argument (arg 3, the
///   Techno sight callers') walks only the outer three rings
///   (`0x00567A77..0x00567AA5`); retail rules leave the key on.
///
/// Production walks fill a kept buffer ([`extend_reveal_cells`]); this
/// owned form serves fixtures.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn collect_reveal_cells(
    center_rx: u16,
    center_ry: u16,
    range: u16,
    viewer_height_leptons: i32,
    reveal_by_height: bool,
    height_grid: Option<CellLevels<'_>>,
    (width, height): (u16, u16),
    map_size: Option<(i32, i32)>,
) -> Vec<(u16, u16)> {
    let mut cells = Vec::new();
    extend_reveal_cells(
        &mut cells,
        center_rx,
        center_ry,
        range,
        viewer_height_leptons,
        reveal_by_height,
        height_grid,
        (width, height),
        map_size,
        false,
        false,
    );
    cells
}

/// The walk `collect_reveal_cells` documents, appended to `cells`, for a
/// caller that reuses one buffer across walks.
pub(crate) fn extend_reveal_cells(
    cells: &mut Vec<(u16, u16)>,
    center_rx: u16,
    center_ry: u16,
    range: u16,
    viewer_height_leptons: i32,
    reveal_by_height: bool,
    height_grid: Option<CellLevels<'_>>,
    (width, height): (u16, u16),
    map_size: Option<(i32, i32)>,
    ares: bool,
    only_outline: bool,
) {
    let Some((cx, cy)) = reveal_area_origin(
        (center_rx, center_ry, viewer_height_leptons),
        range,
        map_size,
    ) else {
        return;
    };

    let viewer_level = viewer_height_leptons / LEPTONS_PER_HEIGHT_LEVEL;
    let z_shift = iso_height_shift_cells(viewer_height_leptons);
    let w = i32::from(width);
    let h = i32::from(height);
    let on_map = |x: i32, y: i32| {
        map_size.is_none_or(|(size_w, size_h)| {
            crate::map::playfield::size_diamond_contains(size_w, size_h, (x as i16, y as i16))
        })
    };

    let stock_count = REVEAL_RING_SIZES[usize::from(range.min(MAX_SIGHT_RANGE))];
    if !ares {
        cells.reserve(stock_count);
    }
    let mut visit = |dx: i32, dy: i32, mdx: i32, mdy: i32| {
        let rx = cx + dx;
        let ry = cy + dy;
        if on_map(rx, ry) && rx >= 0 && rx < w && ry >= 0 && ry < h {
            // Height-based LOS: check whether terrain at the obstruction cell
            // blocks sight. The original engine samples the cell at
            // `foot_target + mirror[i] + (2, 2)` — the per-entry mirror steps one
            // cell back toward the viewer, plus a fixed +2 on each axis baked into
            // the original's obstruction math. The obstruction is relative to the
            // raw foot cell, so we add `z_shift` back to undo the spiral's Z-shift
            // (in the original this cancellation is implicit). If that cell's Level
            // exceeds viewer_level + 3, the target is not revealed (LOS blocked).
            if reveal_by_height && let Some(levels) = height_grid {
                let obs_x = rx + mdx + 2 + z_shift;
                let obs_y = ry + mdy + 2 + z_shift;
                if obs_x >= 0 && obs_x < w && obs_y >= 0 && obs_y < h {
                    // Original567CB5 MOVSX reads Cell+11B as a signed byte.
                    let obs_level =
                        i32::from(levels.level(obs_x as u16, obs_y as u16, width) as i8);
                    if viewer_level + 3 < obs_level {
                        return; // terrain blocks LOS
                    }
                }
            }
            cells.push((rx as u16, ry as u16));
        }
    };
    if ares {
        let spread = range.min(crate::sim::cell_rect::MAX_CELL_SPREAD);
        let limit = (i32::from(spread) + 1).pow(2);
        let start = if only_outline {
            spread.saturating_sub(3)
        } else {
            0
        };
        for (x, y) in crate::sim::cell_rect::cell_spread_from_ring(spread.into(), start.into()) {
            let (dx, dy) = (i32::from(x), i32::from(y));
            if dx.abs() <= i32::from(spread) && dx * dx + dy * dy < limit {
                visit(dx, dy, -dx.signum(), -dy.signum());
            }
        }
    } else {
        for i in 0..stock_count {
            let (dx, dy) = REVEAL_SPIRAL[i];
            let (mdx, mdy) = REVEAL_MIRROR[i];
            visit(dx.into(), dy.into(), mdx.into(), mdy.into());
        }
    }
}

/// Original Map567DA0 ground-frame refresh geometry. Unlike RevealArea,
/// height zero takes the whole clamped3..11 disc, without LOS. The selected
/// frontier path uses finalarg0; nonzero skips the traversal. Executed table:
/// original561910, tools' consumed reveal spiral corpus (Steam gamemd).
/// Its independent inner-height argument selects an inner ring; the ordinary
/// Unlimbo caller passes0 even when source XYZ.Z is nonzero.
pub fn sight_border_cells(
    origin: (u16, u16, i32),
    radius: i32,
    inner_height: i32,
) -> Vec<(u16, u16)> {
    let mut cells = Vec::new();
    sight_border_into(origin, radius, inner_height, &mut cells);
    cells
}

/// Bounding box of the stock sight-border disc without materializing the cell
/// list, returning `None` if the disc wraps cell coordinates or is empty.
#[cfg(not(any(test, feature = "test-support", debug_assertions)))]
fn sight_border_bounds(
    origin: (u16, u16, i32),
    radius: i32,
    inner_height: i32,
) -> Option<CellBounds> {
    let center = height_shifted_cell_origin(origin);
    let center = (center.0 as i16, center.1 as i16);
    let last_ring = radius.clamp(3, 11) as usize;
    let first_ring = if inner_height <= 0 {
        0
    } else {
        inner_height.min(8) as usize
    };
    let start = first_ring
        .checked_sub(1)
        .map_or(0, |ring| REVEAL_RING_SIZES[ring]);
    if start >= REVEAL_RING_SIZES[last_ring] {
        return None;
    }
    let (min, max) = REVEAL_RING_EXTENTS[first_ring..=last_ring].iter().fold(
        ((i8::MAX, i8::MAX), (i8::MIN, i8::MIN)),
        |(min, max), &(ring_min, ring_max)| {
            (
                (min.0.min(ring_min.0), min.1.min(ring_min.1)),
                (max.0.max(ring_max.0), max.1.max(ring_max.1)),
            )
        },
    );
    let span = |at: i16, low: i8, high: i8| {
        let (low, high) = (
            i32::from(at) + i32::from(low),
            i32::from(at) + i32::from(high),
        );
        (low >= 0 && high <= i32::from(i16::MAX)).then_some((low as u16, high as u16))
    };
    let x = span(center.0, min.0, max.0)?;
    let y = span(center.1, min.1, max.1)?;
    Some(CellBounds::from_corners((x.0, y.0), (x.1, y.1)))
}

/// [`sight_border_cells`] written over `cells`, and their bounds
/// ([`CellBounds::of`]). The bounds come from the rings' extents
/// ([`REVEAL_RING_EXTENTS`]) when no cell wraps round the coordinates,
/// which keeps each cell at its centre plus its offset.
fn sight_border_into(
    origin: (u16, u16, i32),
    radius: i32,
    inner_height: i32,
    cells: &mut Vec<(u16, u16)>,
) -> Option<CellBounds> {
    let center = height_shifted_cell_origin(origin);
    let center = (center.0 as i16, center.1 as i16);
    let last_ring = radius.clamp(3, 11) as usize;
    let first_ring = if inner_height <= 0 {
        0
    } else {
        inner_height.min(8) as usize
    };
    let start = first_ring
        .checked_sub(1)
        .map_or(0, |ring| REVEAL_RING_SIZES[ring]);
    let entries = &REVEAL_SPIRAL[start..REVEAL_RING_SIZES[last_ring]];
    cells.clear();
    cells.extend(entries.iter().map(|&(x, y)| {
        (
            center.0.wrapping_add(i16::from(x)) as u16,
            center.1.wrapping_add(i16::from(y)) as u16,
        )
    }));
    if entries.is_empty() {
        return None;
    }
    let (min, max) = REVEAL_RING_EXTENTS[first_ring..=last_ring].iter().fold(
        ((i8::MAX, i8::MAX), (i8::MIN, i8::MIN)),
        |(min, max), &(ring_min, ring_max)| {
            (
                (min.0.min(ring_min.0), min.1.min(ring_min.1)),
                (max.0.max(ring_max.0), max.1.max(ring_max.1)),
            )
        },
    );
    let span = |at: i16, low: i8, high: i8| {
        let (low, high) = (
            i32::from(at) + i32::from(low),
            i32::from(at) + i32::from(high),
        );
        (low >= 0 && high <= i32::from(i16::MAX)).then_some((low as u16, high as u16))
    };
    match (span(center.0, min.0, max.0), span(center.1, min.1, max.1)) {
        (Some(x), Some(y)) => Some(CellBounds::from_corners((x.0, y.0), (x.1, y.1))),
        _ => CellBounds::of(cells),
    }
}

/// Ares refreshes the entire spread, including the outermost ring,
/// independently of the height and distance gates for revealing cells.
fn ares_border_into(
    origin: (u16, u16, i32),
    radius: i32,
    inner: i32,
    cells: &mut Vec<(u16, u16)>,
) -> Option<CellBounds> {
    let (x, y) = height_shifted_cell_origin(origin);
    let start = inner.clamp(0, i32::from(crate::sim::cell_rect::MAX_CELL_SPREAD) - 3);
    cells.clear();
    cells.extend(
        crate::sim::cell_rect::cell_spread_from_ring(radius.max(0) as usize, start as usize)
            .map(|(dx, dy)| ((x + i32::from(dx)) as u16, (y + i32::from(dy)) as u16)),
    );
    CellBounds::of(cells)
}

/// One cached border walk, in the selected game's offset order.
#[derive(Debug, Clone, Default)]
struct BorderGeometry {
    inputs: Option<((u16, u16, i32), i32, i32, bool)>,
    cells: Vec<(u16, u16)>,
    /// The bounds of `cells`; `None` when there are none.
    bounds: Option<CellBounds>,
}

/// Reveal spiral table extracted from the original engine.
/// Each (dx, dy) is a cell offset from the revealing unit's position.
/// Entries are ordered in expanding rings by sight radius.
///
/// Recovered whole from the engine's table initialiser, which writes every
/// entry as a literal `(dy << 16) | dx` store or a two-argument coordinate
/// call — the table itself lives in zero-initialised data, so reading the
/// image gives nothing. Ordinary radius0..10 membership follows
/// `max(|dx|,|dy|) + min(|dx|,|dy|)/2 == r` (truncating division).
/// Radius11 is the original border-only tail, including its irregular entries
/// and duplicate. Executed561910 in shroud_frontier.json checks all369 pairs
/// and cumulative counts; the ordinary prefix also has independent metric tests.
#[rustfmt::skip]
const REVEAL_SPIRAL: [(i8, i8); 369] = [
    // Sight 0: 1 entry
    (0, 0),
    // Sight 1: entries 1..9 (8 new)
    (1, -1), (0, -1), (-1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1),
    // Sight 2: entries 9..21 (12 new)
    (-1, -2), (0, -2), (1, -2), (-2, -1), (2, -1), (-2, 0), (2, 0), (-2, 1), (2, 1), (-1, 2),
    (0, 2), (1, 2),
    // Sight 3: entries 21..37 (16 new)
    (-1, -3), (0, -3), (1, -3), (-2, -2), (2, -2), (-3, -1), (3, -1), (-3, 0), (3, 0), (-3, 1),
    (3, 1), (-2, 2), (2, 2), (-1, 3), (0, 3), (1, 3),
    // Sight 4: entries 37..61 (24 new)
    (-1, -4), (0, -4), (1, -4), (-3, -3), (-2, -3), (2, -3), (3, -3), (-3, -2), (3, -2),
    (-4, -1), (4, -1), (-4, 0), (4, 0), (-4, 1), (4, 1), (-3, 2), (3, 2), (-3, 3), (-2, 3),
    (2, 3), (3, 3), (-1, 4), (0, 4), (1, 4),
    // Sight 5: entries 61..89 (28 new)
    (-1, -5), (0, -5), (1, -5), (-3, -4), (-2, -4), (2, -4), (3, -4), (-4, -3), (4, -3),
    (-4, -2), (4, -2), (-5, -1), (5, -1), (-5, 0), (5, 0), (-5, 1), (5, 1), (-4, 2), (4, 2),
    (-4, 3), (4, 3), (-3, 4), (-2, 4), (2, 4), (3, 4), (-1, 5), (0, 5), (1, 5),
    // Sight 6: entries 89..121 (32 new)
    (-1, -6), (0, -6), (1, -6), (-3, -5), (-2, -5), (2, -5), (3, -5), (-4, -4), (4, -4),
    (-5, -3), (5, -3), (-5, -2), (5, -2), (-6, -1), (6, -1), (-6, 0), (6, 0), (-6, 1), (6, 1),
    (-5, 2), (5, 2), (-5, 3), (5, 3), (-4, 4), (4, 4), (-3, 5), (-2, 5), (2, 5), (3, 5),
    (-1, 6), (0, 6), (1, 6),
    // Sight 7: entries 121..161 (40 new)
    (-1, -7), (0, -7), (1, -7), (-3, -6), (-2, -6), (2, -6), (3, -6), (-5, -5), (-4, -5),
    (4, -5), (5, -5), (-5, -4), (5, -4), (-6, -3), (6, -3), (-6, -2), (6, -2), (-7, -1), (7, -1),
    (-7, 0), (7, 0), (-7, 1), (7, 1), (-6, 2), (6, 2), (-6, 3), (6, 3), (-5, 4), (5, 4),
    (-5, 5), (-4, 5), (4, 5), (5, 5), (-3, 6), (-2, 6), (2, 6), (3, 6), (-1, 7), (0, 7), (1, 7),
    // Sight 8: entries 161..205 (44 new)
    (-1, -8), (0, -8), (1, -8), (-3, -7), (-2, -7), (2, -7), (3, -7), (-5, -6), (-4, -6),
    (4, -6), (5, -6), (-6, -5), (6, -5), (-6, -4), (6, -4), (-7, -3), (7, -3), (-7, -2), (7, -2),
    (-8, -1), (8, -1), (-8, 0), (8, 0), (-8, 1), (8, 1), (-7, 2), (7, 2), (-7, 3), (7, 3),
    (-6, 4), (6, 4), (-6, 5), (6, 5), (-5, 6), (-4, 6), (4, 6), (5, 6), (-3, 7), (-2, 7),
    (2, 7), (3, 7), (-1, 8), (0, 8), (1, 8),
    // Sight 9: entries 205..253 (48 new)
    // Native applies two further per-entry filters — `|dx| <= sight` and
    // `ftol(Sqrt_Approx(dx² + dy²)) <= sight` — that VERA omits. Both are
    // **provably inert over this whole table**, not merely unobserved: with ring
    // membership `r = a + floor(b/2)` for `a = max(|dx|,|dy|)`, `b = min(...)`,
    // `|dx| <= a <= r` always; and `a² + b² < (a + floor(b/2) + 1)²` reduces to
    // `3k² + 2k < 2a(k + 1)` with `k = floor(b/2)`, which holds for every entry
    // under truncation, and to `0 < k² + k + 0.25` under round-to-nearest.
    (-1, -9), (0, -9), (1, -9), (-3, -8), (-2, -8), (2, -8), (3, -8), (-5, -7), (-4, -7),
    (4, -7), (5, -7), (-6, -6), (6, -6), (-7, -5), (7, -5), (-7, -4), (7, -4), (-8, -3), (8, -3),
    (-8, -2), (8, -2), (-9, -1), (9, -1), (-9, 0), (9, 0), (-9, 1), (9, 1), (-8, 2), (8, 2),
    (-8, 3), (8, 3), (-7, 4), (7, 4), (-7, 5), (7, 5), (-6, 6), (6, 6), (-5, 7), (-4, 7),
    (4, 7), (5, 7), (-3, 8), (-2, 8), (2, 8), (3, 8), (-1, 9), (0, 9), (1, 9),
    // Sight 10: entries 253..309 (56 new)
    (-1, -10), (0, -10), (1, -10), (-3, -9), (-2, -9), (2, -9), (3, -9), (-5, -8), (-4, -8),
    (4, -8), (5, -8), (-7, -7), (-6, -7), (6, -7), (7, -7), (-7, -6), (7, -6), (-8, -5), (8, -5),
    (-8, -4), (8, -4), (-9, -3), (9, -3), (-9, -2), (9, -2), (-10, -1), (10, -1), (-10, 0),
    (10, 0), (-10, 1), (10, 1), (-9, 2), (9, 2), (-9, 3), (9, 3), (-8, 4), (8, 4), (-8, 5),
    (8, 5), (-7, 6), (7, 6), (-7, 7), (-6, 7), (6, 7), (7, 7), (-5, 8), (-4, 8), (4, 8), (5, 8),
    (-3, 9), (-2, 9), (2, 9), (3, 9), (-1, 10), (0, 10), (1, 10),
    // Border567DA0 radius11, original561910 execution (shared spiral owner).
    (0, 11), (0, -11), (-1, 11), (1, 11), (-1, -11), (1, -11), (-2, 11), (2, 11),
    (-2, -11), (2, -11), (-3, 11), (3, 11), (-3, -11), (-3, 11), (-4, 9), (4, 9),
    (-4, -9), (4, -9), (-5, 9), (5, 9), (-5, -9), (5, -9), (-6, 8), (6, 8),
    (-6, -8), (6, -8), (-7, 8), (7, 8), (-7, -8), (7, -8), (-8, 7), (8, 7),
    (-8, -7), (8, -7), (-8, 6), (8, 6), (-8, -6), (8, -6), (-9, 5), (9, 5),
    (-9, -5), (9, -5), (-9, 4), (9, 4), (-9, -4), (9, -4), (-10, 3), (10, 3),
    (-10, -3), (10, -3), (-10, 2), (10, 2), (-10, -2), (10, -2), (-11, 1), (11, 1),
    (-11, -1), (11, -1), (11, 0), (-11, 0),

];

/// Cumulative entry count for each sight radius 0–11, read from the engine's
/// read-only data. To reveal cells for sight N, iterate
/// `REVEAL_SPIRAL[0..REVEAL_RING_SIZES[N]]`.
///
/// RevealArea clamps at10; the shared Border567DA0 traversal reaches11.
const REVEAL_RING_SIZES: [usize; 12] = [1, 9, 21, 37, 61, 89, 121, 161, 205, 253, 309, 369];

/// Each ring's extent in [`REVEAL_SPIRAL`]: the least and the greatest
/// `(dx, dy)` of its entries, ring 0 being the centre.
const REVEAL_RING_EXTENTS: [((i8, i8), (i8, i8)); 12] = reveal_ring_extents();

const fn reveal_ring_extents() -> [((i8, i8), (i8, i8)); 12] {
    let mut extents = [((0, 0), (0, 0)); 12];
    let (mut ring, mut start) = (0, 0);
    while ring < REVEAL_RING_SIZES.len() {
        let (mut min, mut max) = (REVEAL_SPIRAL[start], REVEAL_SPIRAL[start]);
        let mut entry = start;
        while entry < REVEAL_RING_SIZES[ring] {
            let (x, y) = REVEAL_SPIRAL[entry];
            if x < min.0 {
                min.0 = x;
            }
            if y < min.1 {
                min.1 = y;
            }
            if x > max.0 {
                max.0 = x;
            }
            if y > max.1 {
                max.1 = y;
            }
            entry += 1;
        }
        extents[ring] = (min, max);
        start = REVEAL_RING_SIZES[ring];
        ring += 1;
    }
    extents
}

/// Mirror/direction table for height-based LOS checks (RevealByHeight).
///
/// Each entry corresponds to the same index in `REVEAL_SPIRAL`. The (mdx, mdy)
/// offset is added to the target cell position to find the obstruction cell — the
/// cell one step closer to the viewer along the line of sight. If that cell's
/// terrain Level exceeds `viewer_level + 3`, LOS is blocked.
///
/// Recovered from the engine's mirror-table initialiser the same way as
/// [`REVEAL_SPIRAL`]. That table stops at 309 entries — one per spiral entry
/// the sight clamp can reach — which is why this one does too.
#[rustfmt::skip]
const REVEAL_MIRROR: [(i8, i8); 309] = [
    // Sight 0: 1 entry
    (0, 0),
    // Sight 1: entries 1..9 (8 new)
    (-1, 1), (0, 1), (1, 1), (1, 0), (-1, 0), (1, -1), (0, -1), (-1, -1),
    // Sight 2: entries 9..21 (12 new)
    (1, 1), (0, 1), (-1, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1),
    (0, -1), (-1, -1),
    // Sight 3: entries 21..37 (16 new)
    (0, 1), (0, 1), (0, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, -1), (-1, -1), (0, -1), (0, -1), (0, -1),
    // Sight 4: entries 37..61 (24 new)
    (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1), (-1, 1), (1, 1), (-1, 1), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1), (1, -1), (-1, -1),
    (-1, -1), (0, -1), (0, -1), (0, -1),
    // Sight 5: entries 61..89 (28 new)
    (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1), (-1, 1), (1, 1), (-1, 1), (1, 1),
    (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1),
    (-1, -1), (1, -1), (1, -1), (-1, -1), (-1, -1), (0, -1), (0, -1), (0, -1),
    // Sight 6: entries 89..121 (32 new)
    (0, 1), (0, 1), (0, 1), (1, 1), (0, 1), (0, 1), (-1, 1), (1, 1), (-1, 1), (1, 1),
    (-1, 1), (1, 0), (1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1), (0, -1), (0, -1), (-1, -1), (0, -1),
    (0, -1), (0, -1),
    // Sight 7: entries 121..161 (40 new)
    (0, 1), (0, 1), (0, 1), (1, 1), (0, 1), (0, 1), (-1, 1), (1, 1), (1, 1), (-1, 1),
    (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1),
    (1, -1), (-1, -1), (-1, -1), (1, -1), (0, -1), (0, -1), (-1, -1), (0, -1), (0, -1), (0, -1),
    // Sight 8: entries 161..205 (44 new)
    (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1),
    (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1),
    (-1, -1), (1, -1), (-1, -1), (1, -1), (1, -1), (-1, -1), (-1, -1), (0, -1), (0, -1), (0, -1),
    (0, -1), (0, -1), (0, -1), (0, -1),
    // Sight 9: entries 205..253 (48 new)
    (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1),
    (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1), (1, -1), (-1, -1),
    (-1, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1),
    // Sight 10: entries 253..309 (56 new)
    (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1),
    (-1, 1), (1, 1), (1, 1), (-1, 1), (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 1),
    (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1),
    (-1, -1), (1, -1), (1, -1), (-1, -1), (-1, -1), (1, -1), (1, -1), (-1, -1), (-1, -1),
    (0, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1),
];

/// First flat shroud cell beneath a world point and whether its height lies
/// between two cells (MapClass::IsShrouded, 0x00586368..0x00586441).
fn shroud_lattice_origin(point: crate::sim::components::DriveCoord) -> ((i16, i16), bool) {
    let level = point.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
    let odd_level = level & 1 != 0;
    let shift = (level / 2 + i32::from(odd_level)) as i16;
    let x = ((point.x / 256) as i16).wrapping_sub(shift);
    let y = ((point.y / 256) as i16).wrapping_sub(shift);
    ((x, y), odd_level)
}

/// The lattice `MapClass::IsShrouded @ 0x00586360` and `IsFogged @
/// 0x005864A0` share: `test` holds for the Cell under `point` projected up
/// by half its height level and, for an odd level, also for the next Cell
/// (`0x00481810(3)`), which is looked up only once the first passes.
fn raised_cells_all(
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    point: crate::sim::components::DriveCoord,
    mut test: impl FnMut(crate::map::cell_index::NativeCellIdentity) -> Result<bool, String>,
) -> Result<bool, String> {
    let (origin, odd_level) = shroud_lattice_origin(point);
    let first = cells.lookup(origin);
    if !test(first)? {
        return Ok(false);
    }
    if odd_level {
        let (x, y) = cells.coord(first);
        return test(cells.lookup((x.wrapping_add(1), y.wrapping_add(1))));
    }
    Ok(true)
}

/// `MapClass::IsShrouded @ 0x00586360`: the Cell under `point`, projected up
/// by its height level, is not yet mapped (`open` answers the Cell's
/// ground-open bit, `+0x12C & 0x08`); an odd level also tests the next cell.
pub(crate) fn coordinate_is_shrouded(
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    point: crate::sim::components::DriveCoord,
    open: &impl Fn(crate::map::cell_index::NativeCellIdentity) -> Result<bool, String>,
) -> Result<bool, String> {
    raised_cells_all(cells, point, |cell| open(cell).map(|open| !open))
}

/// The native cells for a read-only view of a map cell's ground centre. At
/// an odd height IsShrouded (0x00586360) also asks the first cell's diagonal
/// neighbour. A missing projected slot uses the fallback cell's knowledge.
/// This lookup leaves the simulation's shared fallback cell untouched.
pub fn cell_shroud_lattice(
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    cell: (u16, u16),
) -> (
    crate::map::cell_index::NativeCellIdentity,
    Option<crate::map::cell_index::NativeCellIdentity>,
) {
    use crate::map::cell_index::NativeCellIdentity::{Dummy, Real};
    let lookup = |(x, y)| terrain.native_fixed_cell_index(x, y).map_or(Dummy, Real);
    let point = match lookup((cell.0 as i16, cell.1 as i16)) {
        Real(index) => crate::sim::cell_rect::CellRef::Real(&terrain.cells()[index]).get_coords(),
        Dummy => {
            let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
            crate::sim::movement::target_cell_coord(cell.0, cell.1, Some(&cells))
        }
    };
    let (origin, odd_level) = shroud_lattice_origin(point);
    let first = lookup(origin);
    let next = odd_level.then(|| {
        let (x, y) = match first {
            Real(_) => terrain.native_cell_coord(first),
            Dummy => origin,
        };
        lookup((x.wrapping_add(1), y.wrapping_add(1)))
    });
    (first, next)
}

/// `0x00487950`: `viewer`'s map shrouds the centre of the Cell at `cell`,
/// raised to its floor (`0x0047B3A0`): [`coordinate_is_shrouded`] there, a
/// Cell being open when `viewer` has mapped its ground, including retained
/// canonical Dummy knowledge after a mapping of an absent allocated slot.
/// A query error counts as unshrouded. Callers that test a Cell's own
/// coordinate (CellClass vt+0x48) against `MapClass::IsShrouded` ask the same.
pub fn cell_is_shrouded(
    fog: &FogState,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    viewer: InternedId,
    cell: (u16, u16),
) -> bool {
    let point = crate::sim::movement::target_cell_coord(cell.0, cell.1, Some(cells));
    point_is_shrouded(fog, cells, viewer, point)
}

/// `viewer`'s map shrouds `point`: [`coordinate_is_shrouded`] with
/// [`cell_ground_mapped`] as its `open`. A query error counts as unshrouded.
pub fn point_is_shrouded(
    fog: &FogState,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    viewer: InternedId,
    point: crate::sim::components::DriveCoord,
) -> bool {
    let terrain = cells.terrain();
    let open = |cell| Ok(cell_ground_mapped(fog, terrain, viewer, cell));
    matches!(coordinate_is_shrouded(cells, point, &open), Ok(true))
}

/// `viewer` has mapped `cell`'s ground, the `Cell+0x12C & 0x08` that
/// `MapClass::IsShrouded @ 0x00586360` tests: [`ShroudKnowledge::open`] as
/// published to [`FogState::is_cell_revealed`]. Every native writer of that
/// bit, including the gap `0x006FB170`/`0x006FB470` (Gap6FB3B8 clears it)
/// and the whole-map stores, moves it together with the ground byte. The
/// canonical Dummy answers its retained record, which only the cell writers
/// touch. [`point_is_shrouded`] and the Foot click queries use it;
/// Display4AE5D0 reads this same bit on its unprojected plane receiver. This
/// read-only decision is public so app consumers use the same authority,
/// rather than the legacy edge-frame ground cache.
pub fn cell_ground_mapped(
    fog: &FogState,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    viewer: InternedId,
    cell: crate::map::cell_index::NativeCellIdentity,
) -> bool {
    match cell {
        crate::map::cell_index::NativeCellIdentity::Real(index) => {
            let cell = &terrain.cells()[index];
            fog.is_cell_revealed(viewer, cell.rx, cell.ry)
        }
        crate::map::cell_index::NativeCellIdentity::Dummy => fog.is_dummy_ground_unshrouded(viewer),
    }
}

/// A flat fire-leaf reveal of `range` cells around a cell, with no height
/// shift, height line of sight or map diamond (fixtures).
#[cfg(any(test, feature = "test-support"))]
pub fn reveal_radius(
    fog: &mut FogState,
    owner: InternedId,
    center_rx: u16,
    center_ry: u16,
    range: u16,
) {
    let cells = collect_reveal_cells(
        center_rx,
        center_ry,
        range,
        0,
        false,
        None,
        (fog.width, fog.height),
        None,
    );
    fire_reveal_cells(fog, owner, cells);
}

/// Test adapter for the fire receiver's radius3 geometry. Production FireAt
/// uses Simulation::reveal_area(Fire) and both shared border calls; this
/// adapter alone does not reproduce the enclosing Map/cache sequence.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn reveal_shroud_on_fire(
    fog: &mut FogState,
    house: InternedId,
    coord: crate::sim::components::DriveCoord,
    config: &VisionConfig,
    height_grid: Option<CellLevels<'_>>,
) {
    if coord.x < 0 || coord.y < 0 {
        return;
    }
    let cells = collect_reveal_cells(
        (coord.x / 256) as u16,
        (coord.y / 256) as u16,
        REVEAL_ON_FIRE_RADIUS,
        coord.z,
        config.reveal_by_height,
        height_grid,
        (fog.width, fog.height),
        config.map_size,
    );
    fire_reveal_cells(fog, house, cells);
}

/// FireAt's literal radius3 for Map5673A0 at6FDF30/6FF71B.
#[cfg(any(test, feature = "test-support"))]
const REVEAL_ON_FIRE_RADIUS: u16 = 3;

/// The fire leaf `0x004876F0` over collected cells: unlike Psychic's
/// reduce/increase pair, it never changes the shroud counter and tests
/// counter > 0 for pending.
#[cfg(any(test, feature = "test-support"))]
fn fire_reveal_cells(fog: &mut FogState, owner: InternedId, cells: Vec<(u16, u16)>) {
    let width = fog.width;
    let height = fog.height;
    if width == 0 || height == 0 {
        return;
    }
    for cell in cells {
        fog.reveal_map_cell(owner, cell, false, None, MapRevealProjection::Fire);
    }
}

/// The house gate of `MapClass::RevealArea @ 0x005678E0`
/// (`0x00567AB0..0x00567B12`) and of Map `0x005673A0`
/// (`0x0056756A..0x005675D0`), asked with `viewer` as the player whose map
/// the leaf writes: a reveal by `owner` maps `owner`'s own cells, and an
/// allied house's when `[AudioVisual] AllyReveal=` is set (`0x00567AEF`).
///
/// RESIDUAL: a house that infiltrated `owner`'s radar (the `+0x54E4` bit
/// of its index, `0x00567AC1..0x00567ADB`, `0x0056757F..0x00567599`) is
/// mapped too, allied or not; VERA keeps no radar-spy bits.
pub(crate) fn reveal_admits(
    alliances: &HouseAlliances,
    owner: InternedId,
    viewer: InternedId,
    config: &VisionConfig,
    interner: &StringInterner,
) -> bool {
    viewer == owner || (config.ally_reveal && alliances.is_allied(interner, owner, viewer))
}

/// [`reveal_admits`]'s allied arm for one `owner`, to ask of many viewers by
/// name: `AllyReveal=` and `owner`'s IsAlliedWith ([`allied_viewers`]).
fn ally_reveal_test<'a>(
    alliances: &'a HouseAllianceMap,
    owner: InternedId,
    config: &'a VisionConfig,
    interner: &'a StringInterner,
) -> impl Fn(&str) -> bool + 'a {
    let allied = crate::map::houses::ally_test(alliances, interner.resolve(owner));
    move |viewer| config.ally_reveal && allied(viewer)
}

/// The maps a reveal by `owner` writes: each client map in `clients` whose
/// RevealArea house gate admits `owner` ([`reveal_admits`]); ascending,
/// without repeats.
///
/// gamemd keeps one map per running client, its PlayerPtr's (`0x00A83D4C`).
/// `TechnoClass::UpdateReveal @ 0x0070AF50` and `ReReveal @ 0x0070B1D0` pass
/// the source's Owner (`+0x21C`) to `MapClass::RevealArea @ 0x005678E0`,
/// whose gate (`0x00567AB0..0x00567B12`) returns at `0x00567D88` before any
/// cell unless that Owner is PlayerPtr or an `AllyReveal=` ally of it. A
/// computer house is never a client's PlayerPtr, so it has no map: only the
/// represented clients (`Simulation::fog_viewers`) are candidates.
pub(crate) fn direct_reveal_viewers(
    alliances: &HouseAllianceMap,
    owner: InternedId,
    config: &VisionConfig,
    interner: &StringInterner,
    clients: &[InternedId],
) -> Vec<InternedId> {
    let allied = ally_reveal_test(alliances, owner, config, interner);
    let mut viewers: Vec<InternedId> = clients
        .iter()
        .copied()
        .filter(|&viewer| viewer == owner || allied(interner.resolve(viewer)))
        .collect();
    viewers.sort_unstable();
    viewers.dedup();
    viewers
}

/// The client maps in `clients` that `owner`'s IsAlliedWith names, whatever
/// `AllyReveal=` says; ascending, without repeats.
/// `HouseClass::IsAlliedWith @ 0x004F9A50` reads `owner`'s own ally bits
/// (`+0x5788`), one-way; a house is its own ally. Its callers ask it of
/// PlayerPtr only (the high-flyer refresh `0x004DA6AF..0x004DA6C2`), so a
/// computer house, never a client's PlayerPtr, is no candidate.
pub(crate) fn allied_viewers(
    alliances: &HouseAllianceMap,
    owner: InternedId,
    interner: &StringInterner,
    clients: &[InternedId],
) -> Vec<InternedId> {
    let allied = crate::map::houses::ally_test(alliances, interner.resolve(owner));
    let mut viewers: Vec<InternedId> = clients
        .iter()
        .copied()
        .filter(|&viewer| allied(interner.resolve(viewer)))
        .collect();
    viewers.sort_unstable();
    viewers.dedup();
    viewers
}

/// Materialize active SpySat house latches by marking every synthetic-grid cell
/// **revealed** for those owners. Production world code routes the same write
/// through the native allocated-cell iterator instead. Call after normal vision.
///
/// gamemd's whole-map reveal sets only the explored bit on every cell. It does
/// not create a "currently in sight" state — with `FogOfWar=no` no such per-cell
/// state exists at all — so the uplink lifts the shroud and nothing more. It
/// must not mark cells *visible* here: that layer is VERA-internal, and the
/// uplink never puts a cell in sight.
///
/// Writing it repeatedly is idempotent. The persisted per-house aggregate latch
/// decides activation and last-provider loss; this helper only materializes the
/// active owners and never infers a transition from an absent list entry.
///
/// Takes the owner names whose persisted SpySat latch is active.
#[cfg(any(test, feature = "test-support"))]
pub fn apply_spy_sat(
    fog: &mut FogState,
    spy_sat_owners: &[InternedId],
    _interner: &StringInterner,
) {
    for &owner_id in spy_sat_owners {
        fog.reveal_all_for_owner(owner_id);
    }
}

/// Materialize selected GapGenerator coverage after ordinary sight.
/// Native6FB170 preserves cells with a sustained reveal contribution; fire-only
/// and Psychic-only mapping does not provide that immunity. Native6FB470 leaves
/// already-concealed knowledge erased unless the House577A SpySatActive gate restores
/// it. Leaving sight under a gap schedules the578100 periodic conceal instead of
/// immediately destroying knowledge. See PHASE3_SHROUD_CURRENT_SIGHT_NATIVE_REPORT.
///
/// Radius/power/owner admission is supplied by the existing production collector;
/// this does not certify its entire Building4555D0 operational policy. Friendly
/// gap fog remains the existing separate projection of native Cell+13C.
#[cfg(any(test, feature = "test-support"))]
pub fn apply_gap_generators(
    fog: &mut FogState,
    alliances: &HouseAlliances,
    gap_generators: &[(InternedId, u16, u16, i32)],
    interner: &StringInterner,
) {
    let sources: Vec<_> = gap_generators
        .iter()
        .enumerate()
        .map(|(index, &(owner, rx, ry, radius))| GapGeneratorSource {
            stable_id: index as u64,
            owner,
            rx,
            ry,
            radius,
        })
        .collect();
    apply_gap_generator_sources(fog, alliances, &sources, interner);
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn apply_gap_generator_sources(
    fog: &mut FogState,
    alliances: &HouseAlliances,
    gap_generators: &[GapGeneratorSource],
    interner: &StringInterner,
) {
    apply_gap_generator_sources_with_spy_sat(
        fog,
        alliances,
        gap_generators,
        interner,
        &std::collections::BTreeSet::new(),
        &std::collections::BTreeSet::new(),
    );
}

/// Synthetic source edges use the same event owner as Building+269. A viewer's
/// defeat alone is not an edge and must not reclassify an existing deposit.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn apply_gap_generator_sources_with_spy_sat(
    fog: &mut FogState,
    alliances: &HouseAlliances,
    gap_generators: &[GapGeneratorSource],
    interner: &StringInterner,
    spy_sat_active_owners: &std::collections::BTreeSet<InternedId>,
    defeated_viewers: &std::collections::BTreeSet<InternedId>,
) {
    let current: std::collections::BTreeSet<_> = gap_generators
        .iter()
        .copied()
        .filter(|source| source.radius > 0)
        .collect();
    let viewers: Vec<_> = fog.by_owner.keys().copied().collect();
    for viewer in viewers {
        let previous = fog
            .gap_source_inputs
            .insert(viewer, current.clone())
            .unwrap_or_default();
        for (&source, active) in previous
            .difference(&current)
            .map(|source| (source, false))
            .chain(current.difference(&previous).map(|source| (source, true)))
        {
            publish_gap_generator_event(
                fog,
                alliances,
                viewer,
                source,
                active,
                defeated_viewers.contains(&viewer),
                interner,
                spy_sat_active_owners,
            );
        }
    }
}

impl GapGeneratorSource {
    pub(crate) fn covers(self, x: i32, y: i32) -> bool {
        let dx = i64::from(x) - i64::from(self.rx as i16);
        let dy = i64::from(y) - i64::from(self.ry as i16);
        let edge = i64::from(self.radius) + 1;
        self.radius > 0 && dx * dx + dy * dy < edge * edge
    }
}

fn gap_footprint(generator: GapGeneratorSource, width: usize, height: usize) -> Vec<usize> {
    let (cx, cy, radius) = (
        i32::from(generator.rx as i16),
        i32::from(generator.ry as i16),
        generator.radius,
    );
    if radius <= 0 {
        return Vec::new();
    }
    let mut cells = Vec::new();
    for y in cy.saturating_sub(radius).max(0)..=cy.saturating_add(radius).min(height as i32 - 1) {
        for x in cx.saturating_sub(radius).max(0)..=cx.saturating_add(radius).min(width as i32 - 1)
        {
            if generator.covers(x, y) {
                cells.push(y as usize * width + x as usize);
            }
        }
    }
    cells
}

/// CreateGap6FB170/DestroyGap6FB470 share geometry, not cell state or gates.
#[derive(Debug, Clone, Default)]
struct GapGeometry {
    inputs: Option<(u16, u16, i32, usize, usize)>,
    cells: Vec<usize>,
}

impl GapGeometry {
    fn cells(&mut self, source: GapGeneratorSource, width: usize, height: usize) -> &[usize] {
        let inputs = (source.rx, source.ry, source.radius, width, height);
        if self.inputs != Some(inputs) {
            self.cells = gap_footprint(source, width, height);
            self.inputs = Some(inputs);
        }
        &self.cells
    }
}

/// One admitted CreateGap6FB170/DestroyGap6FB470 event. Building owns +269;
/// this owner writes hostile +134 receipts or friendly signed Cell+13C counts.
/// The current alliance/defeat gate selects the leaf independently for each
/// event (6FB2CF/6FB2E3 and 6FB6B7/6FB6CC). Source: gamemd.exe instructions.
/// Skirmish self-alliance also represents IsHumanPlayer50B6F0's owner==viewer.
/// Residual: campaign's additional human-control flags and shared dummy cells
/// outside the rectangular map retain the existing bounded mapping.
pub(crate) fn publish_gap_generator_event(
    fog: &mut FogState,
    alliances: &HouseAlliances,
    viewer: InternedId,
    source: GapGeneratorSource,
    active: bool,
    viewer_defeated: bool,
    interner: &StringInterner,
    spy_sat_active_owners: &std::collections::BTreeSet<InternedId>,
) {
    // Both complete6FB170/6FB470 leaves clear local House240 after an
    // admitted269 transition, including friendly events with no hostile cells.
    fog.note_map(viewer);
    fog.whole_map_revealed_owners.remove(&viewer);
    // Both tails issue the full RefreshRadar (6FB44B/6FB728).
    fog.refresh_radar(viewer);
    let width = usize::from(fog.width);
    let height = usize::from(fog.height);
    if let Some(vis) = fog.by_owner.get_mut(&viewer) {
        let receipts = fog.gap_sources.entry(viewer).or_default();
        let friendly = viewer_defeated || alliances.is_allied(interner, source.owner, viewer);
        if friendly {
            for &index in fog.gap_geometry.cells(source, width, height) {
                vis.count_friendly_gap_cell(index, active);
            }
            return;
        }
        if active {
            if receipts.insert(source) {
                for &index in fog.gap_geometry.cells(source, width, height) {
                    vis.add_gap_cell(index);
                }
            }
        } else {
            // Source-prefix lookup avoids scanning every generator on every
            // Building event. Static GAGAP keeps its admitted cell geometry;
            // mobile/warp/owner-transfer callback policy is outside this owner.
            let lower = GapGeneratorSource {
                stable_id: source.stable_id,
                owner: InternedId::default(),
                rx: 0,
                ry: 0,
                radius: i32::MIN,
            };
            let removed: Vec<_> = receipts
                .range(lower..)
                .take_while(|old| old.stable_id == source.stable_id)
                .copied()
                .collect();
            for old in removed {
                receipts.remove(&old);
                for &index in fog.gap_geometry.cells(old, width, height) {
                    vis.remove_gap_cell(index, spy_sat_active_owners.contains(&viewer));
                }
            }
        }
    }
}

#[cfg(all(test, tests_sim_t_z))]
mod tracked_cells_tests;

#[cfg(all(test, tests_sim_t_z))]
mod vision_tests;

#[cfg(all(test, tests_sim_t_z))]
mod reveal_area_tests;

#[cfg(all(test, tests_sim_t_z))]
mod adjust_for_z_tests {
    use super::{height_lift_px, iso_height_shift_cells};

    #[test]
    fn adjust_for_z_reveal_shift_uses_retail_integer_lift() {
        assert_eq!(height_lift_px(104), 15);
        assert_eq!(height_lift_px(256), 37);
        assert_eq!(height_lift_px(727), 104);
        assert_eq!(height_lift_px(728), 105);
        assert_eq!(height_lift_px(1_500), 216);
        assert_eq!(height_lift_px(-400), -56);
        assert_eq!(iso_height_shift_cells(1_500), 7);
        assert_eq!(iso_height_shift_cells(-400), -1);
    }
}
